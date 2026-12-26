//! Keeping a folder tidy as files arrive.
//!
//! The system says when something changed, and a slower check of the folder's own time finds what the
//! system missed, such as on a network drive.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::hash::{sha256, write_atomic};
use crate::ignore::{UNFINISHED, never_touch};
use crate::notices::{News, Notices};
use crate::past::{nanoseconds, same_number};
use crate::plan::Fingerprint;
use crate::platform::{Stat, is_in_use, stat, written_now};
use crate::scan::FoundFile;
use crate::sorta::{Draft, Job, Request, Sorta};
use crate::together::Together;
use crate::{Error, Kind, Mode, Record, Result, Status, is_elsewhere, paths};

/// How long things take. Tests are in a hurry.
#[derive(Debug, Clone)]
struct Pace {
    /// How long a file must stay the same before it is moved, so it is complete.
    settle: Duration,
    /// The same for a file that just got its final name. Browsers note where a file came from after
    /// that, and rules can ask for it.
    settle_whole: Duration,
    /// The same for a file that was seen being written. A download that writes under its final name can stall.
    settle_grown: Duration,
    /// How often to look when nothing arrived, for files that became old enough for a rule.
    look_again: Duration,
    /// How often to check the folder's own time while the system says what changes, and while it doesn't.
    check: (Duration, Duration),
    /// The least time between two looks, however much happens.
    gap: Duration,
    /// The same as a multiple of how long a look takes, so slow folders get more rest.
    gap_times: u32,
    /// Some disks only note the time of a change to within this long.
    coarse: Duration,
    /// How long files that are complete wait for others that are still arriving, so that a thousand files that
    /// are copied into the folder become one change and not a hundred.
    batch: Duration,
    /// Whether to ask the system at all.
    listen: bool,
}

/// From how many files on that is worth the wait.
const BATCH: usize = 20;

const PACE: Pace = Pace {
    settle: Duration::from_secs(5),
    settle_whole: Duration::from_secs(1),
    settle_grown: Duration::from_secs(30),
    look_again: Duration::from_secs(10 * 60),
    check: (Duration::from_secs(15), Duration::from_secs(3)),
    gap: Duration::from_secs(1),
    gap_times: 20,
    coarse: Duration::from_secs(3),
    batch: Duration::from_secs(30),
    listen: true,
};

/// A folder whose new files are sorted. Files that were there first are left for the user.
///
/// Call [`Sorta::sort_arrivals`], park the thread for [`Watch::rest`], and repeat. News from the system
/// unparks the thread that made the first of those calls.
pub struct Watch {
    root: PathBuf,
    saved: PathBuf,
    pace: Pace,
    /// Names of files to leave alone. Not their identity, because many apps save a file as a new one,
    /// and some disks give every file a new identity each time they are connected.
    known: BTreeSet<String>,
    /// Device numbers can change on remount. The creation time helps recognize a replacement at the same path.
    created: i64,
    /// Whether `known` differs from what is saved.
    unsaved: bool,
    /// The known files as they were last seen, by number: their name, size and time. A new name for one of them
    /// isn't a new file.
    seen: HashMap<u64, (String, u64, i64)>,
    /// A known file with a new name counts as new, and is sorted.
    renamed_are_new: bool,
    /// Known files that are missing, and since when. An app that saves a file may take it away for a moment.
    gone: HashMap<String, Instant>,
    waiting: HashMap<String, Arrival>,
    /// Which folder this is, by device and inode.
    folder: Option<(u64, u64)>,
    /// The folder in which files were last seen.
    held: Option<(u64, u64)>,
    folder_time: Option<i64>,
    notices: Option<Notices>,
    /// When it last asked the system to say what changes.
    asked: Option<Instant>,
    /// Whether the system says what changes. It may keep quiet about a network drive.
    hears: bool,
    checked: Instant,
    looked: Option<Instant>,
    /// How long looking took.
    took: Duration,
    /// When to look even if nothing changes.
    due: Instant,
    /// Why files that wait couldn't be sorted.
    failed: Option<Error>,
}

/// A new file that isn't sorted yet.
#[derive(Debug, Clone)]
struct Arrival {
    stat: Stat,
    /// The file it goes with, or its own name. They wait for each other.
    set: String,
    /// When it was last seen to change.
    since: Instant,
    /// It has just got its final name.
    whole: bool,
    unfinished: bool,
    /// It was written to while it was watched.
    grew: bool,
    /// When Sorta last tried to sort it.
    tried: Option<Instant>,
    /// How often that failed. After 0 times, no rule wanted it.
    failures: u32,
    /// When it will be old enough for a rule that didn't want it yet.
    old_enough: Option<Instant>,
}

/// New files that belong together, or a single one.
#[derive(Default)]
struct Set {
    files: Vec<FoundFile>,
    /// One of them isn't complete or due.
    is_held: bool,
    failures: u32,
    tried: Option<Instant>,
}

impl Arrival {
    /// When to deal with it.
    fn next(&self, now: Instant, pace: &Pace) -> Instant {
        if self.unfinished {
            // The longer nothing happens, the less likely it still will.
            return now + (now - self.since).clamp(pace.settle, pace.look_again.max(pace.settle));
        }
        match self.tried {
            None if self.whole => self.since + pace.settle_whole,
            None if self.grew => self.since + pace.settle_grown.max(pace.settle),
            None => self.since + pace.settle,
            Some(tried) if self.failures == 0 => {
                let again = tried + pace.look_again;
                self.old_enough.filter(|due| *due > tried).map_or(again, |due| due.min(again))
            }
            Some(tried) => {
                let longer = pace.settle.saturating_mul(1 << (self.failures - 1).min(16));
                tried + longer.min(pace.look_again)
            }
        }
    }
}

/// Whether this is what programs call a file that isn't complete, or one that is hidden or left alone anyway.
pub(crate) fn is_partial(name: &str) -> bool {
    name.starts_with('.') || never_touch(name).is_some()
}

/// A file that a browser or another program is still writing.
fn is_unfinished(path: &Path, name: &str, size: u64) -> bool {
    let beside = |end: &&str| path.with_file_name(format!("{name}{end}")).symlink_metadata().is_ok();
    size == 0 || is_partial(name) || UNFINISHED.iter().any(beside) || waits_to_be_merged(path, name)
}

/// Whether this is one half of a video that yt-dlp still has to put together, such as `film.f137.mp4` while
/// `film.f251.webm.part` downloads. Moving it would leave the video without picture or sound.
fn waits_to_be_merged(path: &Path, name: &str) -> bool {
    let (stem, _) = paths::split_extension(name);
    let is_format = |id: &str| {
        id.starts_with(|c: char| c.is_ascii_digit()) || ["hls-", "dash-", "http-"].iter().any(|way| id.starts_with(way))
    };
    // The halves are `.f137` and the like, and the video that they are put into is `.temp`.
    let video =
        stem.strip_suffix(".temp").or_else(|| stem.rsplit_once(".f").filter(|(_, id)| is_format(id)).map(|(v, _)| v));
    let Some((video, folder)) = video.zip(path.parent()) else { return false };
    let (half, merged) = (format!("{video}.f"), format!("{video}.temp."));
    std::fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| {
        entry.file_name().to_str().is_some_and(|other| {
            let downloading = other.starts_with(&half) && (other.ends_with(".part") || other.ends_with(".ytdl"));
            downloading || other != name && other.starts_with(&merged)
        })
    })
}

impl Sorta {
    pub(crate) fn is_watched(&self, root: &Path) -> bool {
        self.watch_path(root).is_file()
    }

    fn watch_path(&self, root: &Path) -> PathBuf {
        self.data_dir().join("watched").join(format!("{}.json", &sha256(root.to_string_lossy().as_ref())[..16]))
    }

    /// Starts watching a folder, or carries on from last time.
    pub fn watch(&self, root: &Path) -> Result<Watch> {
        let root = self.open_root(root)?.path;
        let saved = self.watch_path(&root);
        let created = stat(&root).map_err(|e| Error::io(&root, &e))?.created;
        let saved_files = std::fs::read(&saved).ok().and_then(|data| read_known(&data));
        let known = saved_files.filter(|(before, _)| !replaced(*before, created));
        let now = Instant::now();
        let mut watch = Watch {
            created,
            unsaved: known.as_ref().is_none_or(|(before, _)| *before != created),
            known: match known {
                Some((_, known)) => known,
                None => {
                    // Fails if Sorta shouldn't move files here at all.
                    Draft::new(
                        self,
                        &Request { root: root.clone(), ..Default::default() },
                        Mode::Sort,
                        &Job::default(),
                    )?;
                    files_here(&root)?
                }
            },
            root,
            saved,
            pace: PACE,
            gone: HashMap::new(),
            seen: HashMap::new(),
            renamed_are_new: false,
            waiting: HashMap::new(),
            folder: None,
            held: None,
            folder_time: None,
            notices: None,
            asked: None,
            hears: false,
            checked: now,
            looked: None,
            took: Duration::ZERO,
            due: now,
            failed: None,
        };
        watch.save()?;
        Ok(watch)
    }

    /// Forgets which files were there, so watching again starts fresh.
    pub fn stop_watching(&self, root: &Path) {
        let root = crate::platform::canonical(root).unwrap_or_else(|_| root.to_owned());
        std::fs::remove_file(self.watch_path(&root)).ok();
    }

    /// Sorts files that arrived and are complete, and files it sorted before that became old enough for
    /// another rule. It costs little when nothing changed.
    ///
    /// An error means that new files aren't sorted now. Calling it again tries again.
    pub fn sort_arrivals(&self, watch: &mut Watch, job: &Job) -> Result<Option<Record>> {
        if !watch.should_look(self.data_dir())? {
            return watch.failed.clone().map_or(Ok(None), Err);
        }
        let result = self.look(watch, job);
        let now = Instant::now();
        watch.took = watch.looked.map_or(Duration::ZERO, |looked| now - looked);
        watch.plan_next(now);
        match result {
            // Something else is moving files, which ends by itself.
            Err(e) if e.code == "busy" => {
                watch.failed = None;
                Ok(None)
            }
            Err(e) => {
                if e.code != "cancelled" {
                    watch.failed = Some(e.clone());
                    watch.due = watch.due.min(now + watch.pace.check.0);
                }
                Err(e)
            }
            Ok(record) => {
                if watch.waiting.values().all(|arrival| arrival.failures == 0) {
                    watch.failed = None;
                }
                Ok(record)
            }
        }
    }

    fn look(&self, watch: &mut Watch, job: &Job) -> Result<Option<Record>> {
        let news = watch.notices.as_ref().map(Notices::take).unwrap_or_default();
        if news.broken {
            watch.notices = None;
        }
        let request = Request { root: watch.root.clone(), ..Default::default() };
        let mut draft = Draft::new(self, &request, Mode::Sort, job)?;
        let files = std::mem::take(&mut draft.scan.files);
        draft.bring_folders_in();
        let sorted = draft.sorted_files(request.max_depth, job)?;
        watch.follow_renamed(&files);
        watch.forget_missing(files.iter().chain(&sorted).map(|file| file.rel.as_str()).collect());

        // The rules decide for a whole set by its leader. If that one was here before, the others stay with it.
        let wanted = |file: &FoundFile| {
            let leader = draft.together.leader(&file.rel).unwrap_or(&file.rel);
            let known = watch.known.contains(&file.rel) || watch.known.contains(leader);
            !known && draft.config.fits(leader).next().is_some()
        };
        let new: Vec<_> = files.into_iter().filter(wanted).collect();
        let (settled, trying_again) = watch.settled(new, &news, &draft.together);
        let batch: Vec<String> = settled.iter().map(|file| file.rel.clone()).collect();

        // Of the files in the folders that rules fill, only those that Sorta put there are its business.
        let mut sorted: Vec<_> = sorted.into_iter().filter(|file| !watch.known.contains(&file.rel)).collect();
        if trying_again {
            sorted.clear();
        }
        if settled.is_empty() && sorted.is_empty() {
            watch.save_changes(job)?;
            return Ok(None);
        }
        let records = self.records(Some(&watch.root))?;
        let history = || records.iter().flat_map(|record| record.operations.iter().map(move |op| (record, op)));
        // Some of them came from other folders.
        let placed: BTreeSet<(&str, u64)> = history()
            .filter(|(_, op)| op.kind == Kind::Move)
            .filter_map(|(record, op)| Some((record.inside(&op.destination)?, op.fingerprint.inode)))
            .collect();
        sorted.retain(|file| placed.contains(&(file.rel.as_str(), file.fingerprint.inode)));
        // Those that are too new for a rule are looked at again when they are old enough.
        let due = draft.due(&settled, self);
        for (name, after) in due {
            if let Some(arrival) = watch.waiting.get_mut(&name) {
                arrival.old_enough = Instant::now().checked_add(after);
            }
        }
        let mut ready = draft.sort_candidates(settled, sorted, &Request::default(), self, job)?;

        // A file that Sorta moved before and that is back was put back by the user. A change that didn't finish says
        // nothing about that: a crash leaves files where they were, and so does recovering from it. One that was
        // given up with `dismiss` keeps its warnings.
        let happened = |record: &Record| {
            record.status == Status::Done || record.status == Status::RolledBack && !record.warnings.is_empty()
        };
        let mut moved: HashMap<(&str, u64), Vec<(&Record, &Fingerprint)>> = HashMap::new();
        for (record, op) in history().filter(|(record, op)| {
            happened(record) && matches!(op.kind, Kind::Move | Kind::Rename | Kind::Trash | Kind::Tag)
        }) {
            if let Some(source) = record.inside(&op.source) {
                // Of a picture that was converted, the first one can come back too, out of the Trash.
                for before in [Some(&op.fingerprint), op.original.as_ref()].into_iter().flatten() {
                    moved.entry((source, before.inode)).or_default().push((record, before));
                }
            }
        }
        let was_moved = |rel: &str, print: &Fingerprint| {
            let before = moved.get(&(rel, print.inode)).into_iter().flatten();
            before.into_iter().any(|(record, before)| same_number(before, nanoseconds(record), print))
        };
        // On another disk a file gets a new number, so one that comes back from there is known by its stamp.
        let came_back: BTreeSet<(&str, u64, i64)> = history()
            .filter(|(record, op)| happened(record) && op.kind == Kind::Move && op.goes_elsewhere())
            .filter_map(|(record, op)| Some((record.inside(&op.source)?, op.fingerprint.size, op.fingerprint.mod_time)))
            .collect();
        // Two watched folders must not send a file back and forth.
        let leaves = ready.iter().any(|item| {
            let rel = &item.file.rel;
            let others = [draft.copies.get(rel), draft.zips.get(rel)];
            is_elsewhere(&item.destination) || others.into_iter().flatten().any(|path| is_elsewhere(path))
        });
        let everywhere = match leaves {
            true => self.records(None)?,
            false => Vec::new(),
        };
        ready.retain(|item| {
            let print = &item.file.fingerprint;
            let rel = &item.file.rel;
            // Sorta may have made or put this file here itself, for another folder or for one of these.
            let origins = came_from(&everywhere, &item.file);
            let is_origin = |path: PathBuf| path.parent().is_some_and(|folder| origins.iter().any(|at| at == folder));
            let goes_back = is_origin(paths::on_disk(&watch.root, &item.destination))
                || draft.zips.get(rel).is_some_and(|zip| is_origin(paths::on_disk(&watch.root, zip)));
            // Only the copy would go back, so the file is sorted without it.
            let copy = draft.copies.get(rel);
            if copy.is_some_and(|folder| is_origin(paths::on_disk(&watch.root, folder).join("copy"))) {
                draft.copies.remove(rel);
            }
            let returned = was_moved(&item.file.rel, print)
                || came_back.contains(&(item.file.rel.as_str(), print.size, print.mod_time))
                || goes_back
                || is_elsewhere(&item.destination) && was_in(&everywhere, &item.file, &item.destination);
            if returned {
                watch.waiting.remove(&item.file.rel);
                watch.unsaved |= watch.known.insert(item.file.rel.clone());
                // So that it also stays when it gets another name before anything else happens here.
                let stamp = (item.file.rel.clone(), print.size, print.mod_time);
                watch.seen.insert(print.inode, stamp);
            }
            !returned
        });
        watch.save_changes(job)?;

        // Rules looked at these and don't want them.
        let taken: BTreeSet<&str> = ready.iter().map(|item| item.file.rel.as_str()).collect();
        let is_taken = |name: &String| taken.contains(draft.together.leader(name).unwrap_or(name).as_str());
        for name in batch.iter().filter(|name| !is_taken(name)) {
            if let Some(arrival) = watch.waiting.get_mut(name) {
                arrival.failures = 0;
            }
        }
        if ready.is_empty() {
            return Ok(None);
        }
        draft.name_candidates(&mut ready, &BTreeMap::new(), &self.details, job)?;
        draft.add(ready, job)?;
        let plan = draft.finish(self)?;
        if plan.operations.is_empty() {
            return Ok(None);
        }
        let record = self.apply_arrivals(&plan, job)?;
        for op in &record.operations {
            watch.waiting.remove(&op.source);
        }
        self.forget(&record);
        Ok((!record.operations.is_empty()).then_some(record))
    }
}

/// The folders that this file came from, if Sorta made it or put it where it is: by moving, copying, converting
/// or compressing another one, and so on back.
fn came_from(records: &[Record], file: &FoundFile) -> Vec<PathBuf> {
    let mut at = file.path.clone();
    let mut stamp = (file.fingerprint.size, file.fingerprint.mod_time);
    let mut folders = Vec::new();
    // Newest first, so each step back is in an older change.
    for record in records.iter().filter(|record| record.status == Status::Done && record.undo_of.is_none()) {
        let root = Path::new(&record.root);
        let is_here = |rel: &str| !rel.is_empty() && paths::on_disk(root, rel) == at;
        let made = record.operations.iter().filter(|op| !record.is_put_back(&op.destination)).find(|op| {
            let same = (op.fingerprint.size, op.fingerprint.mod_time) == stamp;
            // A zip changes with every file that goes into it.
            is_here(&op.zip)
                || same
                    && (is_here(&op.copy) || matches!(op.kind, Kind::Move | Kind::Rename) && is_here(&op.destination))
        });
        if let Some(op) = made {
            at = paths::on_disk(root, &op.source);
            let before = op.original.as_ref().unwrap_or(&op.fingerprint);
            stamp = (before.size, before.mod_time);
            folders.extend(at.parent().map(Path::to_path_buf));
        }
    }
    folders
}

/// Whether Sorta once moved this file out of the folder that it would go to now.
fn was_in(records: &[Record], file: &FoundFile, destination: &str) -> bool {
    let folder = Path::new(destination).parent();
    let name = paths::name(&file.rel);
    let print = &file.fingerprint;
    records.iter().filter(|record| record.status == Status::Done && record.undo_of.is_none()).any(|record| {
        record.operations.iter().filter(|op| op.kind == Kind::Move && !record.is_put_back(&op.destination)).any(|op| {
            let same = op.fingerprint.device == print.device
                && same_number(&op.fingerprint, nanoseconds(record), print)
                || paths::name(&op.destination) == name
                    && (op.fingerprint.size, op.fingerprint.mod_time) == (print.size, print.mod_time);
            same && paths::on_disk(Path::new(&record.root), &op.source).parent() == folder
        })
    })
}

impl Watch {
    /// How long to wait before calling [`Sorta::sort_arrivals`] again, if the system says nothing.
    pub fn rest(&self) -> Duration {
        let now = Instant::now();
        let every = if self.notices.is_some() && self.hears { self.pace.check.0 } else { self.pace.check.1 };
        let due = if self.has_news() { now } else { self.due };
        let due = self.looked.map_or(due, |looked| due.max(looked + self.gap()));
        due.min(self.checked + every).saturating_duration_since(now)
    }

    /// Makes the next [`Sorta::sort_arrivals`] look, and try again what failed.
    pub fn look_now(&mut self) {
        self.due = Instant::now();
        self.looked = None;
        self.waiting.values_mut().filter(|arrival| arrival.failures > 0).for_each(|arrival| arrival.tried = None);
    }

    fn has_news(&self) -> bool {
        self.notices.as_ref().is_some_and(Notices::has_news)
    }

    fn gap(&self) -> Duration {
        self.pace.gap.max(self.took * self.pace.gap_times).min(PACE.check.0)
    }

    /// Makes sure the folder is there and can be read, and says whether to look at its files.
    fn should_look(&mut self, data_dir: &Path) -> Result<bool> {
        let now = Instant::now();
        self.checked = now;
        // Reading its time is always allowed, so also open it.
        let found = std::fs::read_dir(&self.root).and_then(|_| stat(&self.root)).map_err(|e| {
            (self.notices, self.asked, self.folder) = (None, None, None);
            Error::io(&self.root, &e)
        })?;
        if replaced(self.created, found.created) {
            // A different disk or folder took this path. Its existing files are not arrivals.
            self.known = files_here(&self.root)?;
            self.created = found.created;
            self.unsaved = true;
            self.waiting.clear();
            self.seen.clear();
            self.gone.clear();
            self.folder = None;
            self.save()?;
        }
        let folder = Some((found.device, found.inode));
        if self.folder != folder {
            // It is another folder now, or the first time.
            (self.notices, self.asked, self.folder, self.due) = (None, None, folder, now);
        }
        let ask = self.asked.is_none_or(|asked| now - asked >= self.pace.look_again);
        if self.pace.listen && self.notices.is_none() && ask {
            self.asked = Some(now);
            self.notices = Notices::open(&self.root, data_dir);
            // Whatever happened before this is only found by looking.
            self.due = now;
        }
        let (news, changed) = (self.has_news(), self.folder_time != Some(found.mod_time));
        if self.notices.as_ref().is_some_and(Notices::heard) {
            self.hears = true;
        } else if changed {
            self.hears = false;
        }
        if !news && !changed && now < self.due {
            return Ok(false);
        }
        if let Some(looked) = self.looked
            && now < looked + self.gap()
        {
            self.due = self.due.min(looked + self.gap());
            return Ok(false);
        }
        self.looked = Some(now);
        let age = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |now| now.as_nanos() as i128);
        let recent = (0..self.pace.coarse.as_nanos() as i128).contains(&(age - i128::from(found.mod_time)));
        // Another change so soon might not show.
        self.folder_time = (self.hears || !recent).then_some(found.mod_time);
        Ok(true)
    }

    /// Known files that got another name stay known.
    fn follow_renamed(&mut self, files: &[FoundFile]) {
        let present: BTreeSet<&str> = files.iter().map(|file| file.rel.as_str()).collect();
        let new: Vec<&FoundFile> = files.iter().filter(|file| !self.known.contains(&file.rel)).collect();
        for file in new {
            let print = &file.fingerprint;
            let renamed = self.seen.get(&print.inode).is_some_and(|(name, size, mod_time)| {
                (*size, *mod_time) == (print.size, print.mod_time) && !present.contains(name.as_str())
            });
            if renamed && !self.renamed_are_new {
                self.unsaved |= self.known.insert(file.rel.clone());
            }
        }
        let known = files.iter().filter(|file| self.known.contains(&file.rel));
        let seen = known
            .map(|file| (file.fingerprint.inode, (file.rel.clone(), file.fingerprint.size, file.fingerprint.mod_time)));
        self.seen = seen.collect();
    }

    /// Whether a file that someone renames is sorted again. Without this it stays where it is.
    pub fn sort_renamed(&mut self, on: bool) {
        self.renamed_are_new = on;
    }

    /// Lets go of known files that were removed, so a new one with that name counts as new.
    fn forget_missing(&mut self, present: BTreeSet<&str>) {
        if !present.is_empty() {
            self.held = self.folder;
        } else if self.held != self.folder {
            // The disk may not be connected, which can look like an empty folder. That is another folder than the
            // one with the files in it.
            return;
        }
        let now = Instant::now();
        let (root, gone, settle) = (&self.root, &mut self.gone, self.pace.settle);
        let before = self.known.len();
        self.known.retain(|name| {
            // The rules may say to ignore it now, or it may be in the cloud.
            let here = present.contains(name.as_str()) || stat(&paths::on_disk(root, name)).is_ok();
            // A delayed scan after an editor swapped in a replacement cannot prove
            // the name stayed absent. Require another observation of absence.
            let long = !here && gone.get(name).is_some_and(|since| now - *since >= settle);
            if long || here {
                gone.remove(name);
            } else {
                gone.entry(name.clone()).or_insert(now);
            }
            !long
        });
        self.unsaved |= self.known.len() != before;
    }

    /// The files that are complete and due, and whether that is one that failed before. Those are
    /// tried one at a time, so that one bad file doesn't keep back the rest. Files that belong together
    /// count as one, which is complete when all of them are.
    fn settled(&mut self, files: Vec<FoundFile>, news: &News, together: &Together) -> (Vec<FoundFile>, bool) {
        let now = Instant::now();
        let mut before = std::mem::take(&mut self.waiting);
        let mut sets: BTreeMap<String, Set> = BTreeMap::new();
        for file in files {
            let set = together.leader(&file.rel).unwrap_or(&file.rel).clone();
            let Ok(stat) = stat(&file.path) else { continue };
            let unfinished = is_unfinished(&file.path, &file.rel, stat.size);
            let named = news.whole.contains(&file.rel);
            let old = before.remove(&file.rel);
            let same = old.as_ref().is_some_and(|old| old.stat == stat && old.unfinished == unfinished);
            let arrival = match old {
                Some(old) if same => Arrival { whole: old.whole || named, set: set.clone(), ..old },
                old => {
                    // Some programs reserve the whole size first, so only the time moves on.
                    let grew = old
                        .as_ref()
                        .is_some_and(|old| old.grew || old.stat.size != stat.size || old.stat.mod_time < stat.mod_time);
                    // Notes about a file, such as where it came from, leave its content alone.
                    let noted = old.is_some_and(|old| {
                        old.whole
                            && (old.stat.inode, old.stat.size, old.stat.mod_time)
                                == (stat.inode, stat.size, stat.mod_time)
                    });
                    Arrival {
                        stat,
                        set: set.clone(),
                        since: now,
                        whole: named || noted,
                        unfinished,
                        grew,
                        tried: None,
                        failures: 0,
                        old_enough: None,
                    }
                }
            };
            let set = sets.entry(set).or_default();
            set.is_held |= !same || unfinished || now < arrival.next(now, &self.pace);
            set.failures = set.failures.max(arrival.failures);
            set.tried = set.tried.max(arrival.tried);
            self.waiting.insert(file.rel.clone(), arrival);
            set.files.push(file);
        }

        let mut ready: Vec<Set> = sets.into_values().filter(|set| !set.is_held).collect();
        let trying_again = !ready.is_empty() && ready.iter().all(|set| set.failures > 0);
        if trying_again {
            ready.sort_by_key(|set| set.tried);
            ready.truncate(1);
        } else {
            ready.retain(|set| set.failures == 0);
            if self.more_to_come(now, &ready) {
                ready.clear();
            }
        }
        let written = written_now(ready.iter().flat_map(|set| &set.files).map(|file| file.path.as_path()));
        let busy = |set: &Set| set.files.iter().any(|file| is_in_use(&file.path) || written.contains(&file.path));
        // Counted before trying, so that a crash counts too. A set that is still open isn't tried, so that isn't a
        // failure, though others that wait to be tried again get their turn first.
        for set in &ready {
            let open = busy(set);
            for file in &set.files {
                if let Some(arrival) = self.waiting.get_mut(&file.rel) {
                    // One that never failed stays untried, so that it goes as soon as it is closed.
                    if !open || arrival.failures > 0 {
                        arrival.tried = Some(now);
                    }
                    arrival.failures += u32::from(!open);
                }
            }
        }
        ready.retain(|set| !busy(set));
        (ready.into_iter().flat_map(|set| set.files).collect(), trying_again)
    }

    /// Whether these files are part of many that are arriving together, and not all of those are complete.
    fn more_to_come(&self, now: Instant, ready: &[Set]) -> bool {
        let new = || self.waiting.values().filter(|arrival| arrival.tried.is_none() && !arrival.unfinished);
        let files = ready.iter().flat_map(|set| &set.files);
        let mut since = files.filter_map(|file| Some(self.waiting.get(&file.rel)?.since));
        new().count() >= BATCH
            && new().any(|arrival| now < arrival.next(now, &self.pace))
            && since.all(|since| now - since < self.pace.batch)
    }

    fn plan_next(&mut self, now: Instant) {
        // A set is due when the last of its files is.
        let mut sets: HashMap<&str, Instant> = HashMap::new();
        for arrival in self.waiting.values() {
            let next = arrival.next(now, &self.pace);
            sets.entry(&arrival.set).and_modify(|due| *due = next.max(*due)).or_insert(next);
        }
        let arrivals = sets.into_values();
        let gone = self.gone.values().map(|since| *since + self.pace.settle);
        self.due = arrivals.chain(gone).fold(now + self.pace.look_again, Instant::min);
    }

    /// Unless watching has just been turned off, which forgets what is saved.
    fn save_changes(&mut self, job: &Job) -> Result<()> {
        job.check()?;
        self.save()
    }

    fn save(&mut self) -> Result<()> {
        if self.unsaved {
            let data = serde_json::to_vec(&(self.created, &self.known))
                .map_err(|e| Error::new("save_failed", e.to_string()))?;
            write_atomic(&self.saved, &data).map_err(|e| Error::io(&self.saved, &e))?;
            self.unsaved = false;
        }
        Ok(())
    }
}

fn replaced(before: i64, now: i64) -> bool {
    before != 0 && now != 0 && before != now
}

/// Older versions saved just the names, or each name with a file number.
fn read_known(data: &[u8]) -> Option<(i64, BTreeSet<String>)> {
    if let Ok(saved) = serde_json::from_slice(data) {
        return Some(saved);
    }
    let names = serde_json::from_slice(data).ok().or_else(|| {
        let numbered: Vec<(String, u64)> = serde_json::from_slice(data).ok()?;
        Some(numbered.into_iter().map(|(name, _)| name).collect())
    })?;
    Some((0, names))
}

/// Everything in a folder but unfinished downloads, also what Sorta can't move now, such as a file that
/// is in the cloud.
fn files_here(root: &Path) -> Result<BTreeSet<String>> {
    let failed = |e| Error::io(root, &e);
    let mut names = BTreeSet::new();
    for entry in std::fs::read_dir(root).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        let unfinished =
            stat(&entry.path()).is_ok_and(|found| found.is_file() && is_unfinished(&entry.path(), &name, found.size));
        if !name.starts_with('.') && !unfinished {
            names.insert(name);
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use jiff::{ToSpan, Zoned};

    use super::*;

    struct Setup {
        _dir: tempfile::TempDir,
        root: PathBuf,
        sorta: Sorta,
        watch: Watch,
    }

    /// No waiting, and no surprises from the system.
    const HURRY: Pace = Pace {
        settle: Duration::ZERO,
        settle_whole: Duration::ZERO,
        settle_grown: Duration::ZERO,
        gap: Duration::ZERO,
        gap_times: 0,
        coarse: Duration::ZERO,
        listen: false,
        ..PACE
    };

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("inbox");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("old.pdf"), "old").unwrap();
        let sorta = Sorta::new(dir.path().join("data"));
        sorta.save_config(&sorta.global_config_path(), crate::config::DEFAULT).unwrap();
        let mut watch = sorta.watch(&root).unwrap();
        watch.pace = HURRY;
        Setup { _dir: dir, root, sorta, watch }
    }

    impl Setup {
        fn look(&mut self) -> usize {
            let record = self.sorta.sort_arrivals(&mut self.watch, &Job::default()).unwrap();
            record.map_or(0, |record| record.operations.len())
        }
    }

    #[test]
    fn a_new_file_moves_once_it_stops_changing_and_old_files_stay() {
        let mut t = setup();
        assert_eq!(t.look(), 0);
        fs::write(t.root.join("new.pdf"), "ne").unwrap();
        assert_eq!(t.look(), 0, "it was only seen once");
        fs::write(t.root.join("new.pdf"), "new, longer").unwrap();
        t.watch.pace.settle = Duration::from_millis(30);
        assert_eq!(t.look(), 0, "it changed");
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(t.look(), 1);
        assert!(t.root.join("Documents/new.pdf").exists());
        assert!(t.root.join("old.pdf").exists());
    }

    #[test]
    fn a_file_written_in_place_waits_as_long_as_one_that_grows() {
        let mut t = setup();
        t.watch.pace.settle_grown = Duration::from_secs(3600);
        let file = fs::File::create(t.root.join("new.pdf")).unwrap();
        file.set_len(1000).unwrap();
        let time = SystemTime::now() - Duration::from_secs(60);
        file.set_modified(time).unwrap();
        assert_eq!(t.look(), 0);
        file.set_modified(time + Duration::from_secs(1)).unwrap();
        assert_eq!(t.look(), 0);
        assert_eq!(t.look(), 0, "its size is the same, but it is being written");
        assert!(t.watch.waiting["new.pdf"].grew);
    }

    #[test]
    fn the_halves_of_a_video_wait_until_they_are_put_together() {
        let mut t = setup();
        fs::write(t.root.join("film.f137.pdf"), "picture").unwrap();
        fs::write(t.root.join("film.f251.webm.part"), "sou").unwrap();
        assert_eq!(t.look() + t.look(), 0, "the sound is still downloading");
        fs::rename(t.root.join("film.f251.webm.part"), t.root.join("film.f251.pdf")).unwrap();
        fs::write(t.root.join("film.temp.pdf"), "bo").unwrap();
        assert_eq!(t.look(), 0);
        fs::remove_file(t.root.join("film.f137.pdf")).unwrap();
        fs::remove_file(t.root.join("film.f251.pdf")).unwrap();
        fs::rename(t.root.join("film.temp.pdf"), t.root.join("film.pdf")).unwrap();
        assert_eq!(t.look() + t.look(), 1);
        assert!(t.root.join("Documents/film.pdf").exists());
    }

    #[test]
    fn two_folders_do_not_send_a_file_back_and_forth() {
        let mut t = setup();
        let other = t.root.with_file_name("other");
        fs::create_dir(&other).unwrap();
        let slashed = |path: &Path| dunce::canonicalize(path).unwrap().to_str().unwrap().replace('\\', "/");
        let rules = |from: &Path, to: &Path| {
            let text = format!("rules:\n  - {{folder: {}, keywords: [.pdf]}}", serde_json::json!(slashed(to)));
            fs::create_dir_all(from.join(".sorta")).unwrap();
            fs::write(from.join(".sorta/config"), text).unwrap();
        };
        rules(&t.root, &other);
        rules(&other, &t.root);
        let mut back = t.sorta.watch(&other).unwrap();
        back.pace = HURRY;
        assert_eq!(t.look(), 0);
        fs::write(t.root.join("new.pdf"), "new").unwrap();
        t.look();
        assert_eq!(t.look(), 1);
        assert!(other.join("new.pdf").exists());
        for _ in 0..4 {
            assert!(t.sorta.sort_arrivals(&mut back, &Job::default()).unwrap().is_none());
            assert_eq!(t.look(), 0);
        }
        assert!(other.join("new.pdf").exists() && !t.root.join("new.pdf").exists());
    }

    #[test]
    fn two_folders_do_not_keep_copying_or_zipping_for_each_other() {
        let slashed = |path: &Path| dunce::canonicalize(path).unwrap().to_str().unwrap().replace('\\', "/");
        let quoted = |path: String| serde_json::json!(path).to_string();
        let copy = |to: String| format!("{{folder: Docs, keywords: [.pdf], copy_to: {}}}", quoted(to));
        let rename =
            |to: String| format!("{{folder: Docs, keywords: [.pdf], rename: '{{name}} b', copy_to: {}}}", quoted(to));
        let zip = |to: String| format!("{{folder: {}, keywords: [.pdf, .zip], compress: true}}", quoted(to + "/Z"));
        for (there, back) in [(&copy as &dyn Fn(String) -> String, &rename as &dyn Fn(String) -> String), (&zip, &zip)]
        {
            let mut t = setup();
            let other = t.root.with_file_name("other");
            fs::create_dir(&other).unwrap();
            for (from, rule, to) in [(&t.root, there, &other), (&other, back, &t.root)] {
                fs::create_dir_all(from.join(".sorta")).unwrap();
                fs::write(from.join(".sorta/config"), format!("rules:\n  - {}", rule(slashed(to)))).unwrap();
            }
            let mut second = t.sorta.watch(&other).unwrap();
            second.pace = HURRY;
            fs::write(t.root.join("new.pdf"), "new").unwrap();
            let mut moved = 0;
            for _ in 0..8 {
                moved += t.look();
                let record = t.sorta.sort_arrivals(&mut second, &Job::default()).unwrap();
                moved += record.map_or(0, |record| record.operations.len());
            }
            assert!((1..=2).contains(&moved), "{moved} changes");
            assert!(!t.root.join("Z.zip").exists());
        }
    }

    #[test]
    fn a_new_file_stays_until_it_is_unused_for_long_enough() {
        let mut t = setup();
        let rules = "rules:\n  - {folder: Papers, keywords: [.pdf], older_than: unused(2 hours)}";
        fs::create_dir(t.root.join(".sorta")).unwrap();
        fs::write(t.root.join(".sorta/config"), rules).unwrap();
        fs::write(t.root.join("new.pdf"), "new").unwrap();
        assert_eq!(t.look() + t.look(), 0, "it is complete, but was just used");
        let due = t.watch.waiting["new.pdf"].old_enough.expect("it knows when to look");
        assert!(due > Instant::now() + Duration::from_secs(3600));

        t.sorta.clock = || Zoned::now().checked_add(3.hours()).unwrap();
        t.watch.waiting.get_mut("new.pdf").unwrap().old_enough = Some(Instant::now());
        t.watch.waiting.get_mut("new.pdf").unwrap().tried = Instant::now().checked_sub(Duration::from_secs(1));
        t.watch.due = Instant::now();
        assert_eq!(t.look(), 1);
        assert!(t.root.join("Papers/new.pdf").exists());
    }

    #[test]
    fn a_time_still_to_come_does_not_keep_a_file_new_for_ever() {
        let mut t = setup();
        let rules = "rules:\n  - {folder: Papers, keywords: [.pdf], older_than: 1 hour}";
        fs::create_dir(t.root.join(".sorta")).unwrap();
        fs::write(t.root.join(".sorta/config"), rules).unwrap();
        let file = fs::File::create(t.root.join("new.pdf")).unwrap();
        std::io::Write::write_all(&mut &file, b"new").unwrap();
        file.set_modified(SystemTime::now() + Duration::from_secs(10 * 365 * 24 * 3600)).unwrap();
        drop(file);
        assert_eq!(t.look() + t.look(), 0, "it just arrived");
        let due = t.watch.waiting["new.pdf"].old_enough.expect("it knows when to look");
        assert!(due < Instant::now() + Duration::from_secs(3700));
    }

    #[test]
    fn a_watched_folder_leaves_what_went_back_in_time() {
        let mut t = setup();
        fs::write(t.root.join("new.pdf"), "new").unwrap();
        assert_eq!(t.look() + t.look(), 1);
        let mut undos = Vec::new();
        for id in t.sorta.rewind(&t.root).unwrap().changes_since(0) {
            let plan = t.sorta.undo_plan(&id).unwrap();
            undos.push(t.sorta.apply(&plan, None, &Job::default()).unwrap().id);
        }
        assert_eq!(t.look() + t.look() + t.look(), 0, "it was put back");
        assert!(t.root.join("new.pdf").exists());

        let plan = t.sorta.redo_plan(&undos[0]).unwrap();
        t.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert_eq!(t.look() + t.look() + t.look(), 0);
        assert!(!t.root.join("new.pdf").exists());
    }

    #[test]
    fn many_files_that_arrive_together_are_one_change() {
        let mut t = setup();
        t.watch.pace.settle = Duration::from_millis(400);
        let write = |t: &Setup, from: usize| {
            (from..from + 15).for_each(|i| fs::write(t.root.join(format!("{i}.pdf")), "a").unwrap());
        };
        write(&t, 0);
        assert_eq!(t.look(), 0);
        std::thread::sleep(Duration::from_millis(250));
        write(&t, 100);
        assert_eq!(t.look(), 0);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(t.look(), 0, "the first ones wait for the others");
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(t.look(), 30);

        write(&t, 200);
        assert_eq!(t.look(), 0);
        std::thread::sleep(Duration::from_millis(410));
        write(&t, 300);
        t.watch.pace.batch = Duration::ZERO;
        assert_eq!(t.look(), 15, "but not for ever");
    }

    #[test]
    fn an_old_file_that_is_renamed_stays() {
        let mut t = setup();
        assert_eq!(t.look(), 0);
        fs::rename(t.root.join("old.pdf"), t.root.join("still old.pdf")).unwrap();
        assert_eq!(t.look() + t.look() + t.look(), 0);
        assert!(t.root.join("still old.pdf").exists());
    }

    #[test]
    fn a_renamed_file_is_sorted_again_if_someone_wants_that() {
        let mut t = setup();
        t.watch.sort_renamed(true);
        assert_eq!(t.look(), 0);
        fs::rename(t.root.join("old.pdf"), t.root.join("still old.pdf")).unwrap();
        assert_eq!(t.look() + t.look(), 1);
    }

    #[test]
    fn a_file_that_was_seen_to_grow_waits_longer() {
        let mut t = setup();
        t.watch.pace.settle_grown = Duration::from_secs(60);
        fs::write(t.root.join("new.pdf"), "half").unwrap();
        assert_eq!(t.look(), 0);
        fs::write(t.root.join("new.pdf"), "half, and more").unwrap();
        assert_eq!(t.look() + t.look(), 0);
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_file_that_is_open_to_write_waits() {
        let mut t = setup();
        let mut file = fs::File::create(t.root.join("new.pdf")).unwrap();
        std::io::Write::write_all(&mut file, b"half").unwrap();
        assert_eq!(t.look() + t.look(), 0);
        drop(file);
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(t.look() + t.look(), 1);
    }

    #[test]
    fn files_that_belong_together_wait_for_each_other() {
        let mut t = setup();
        fs::write(t.root.join("IMG_2041.HEIC"), "photo").unwrap();
        // It is still arriving.
        fs::write(t.root.join("IMG_2041.MOV"), "").unwrap();
        fs::write(t.root.join("other.pdf"), "nothing to do with it").unwrap();
        assert_eq!(t.look() + t.look(), 1);
        assert_eq!(t.look(), 0, "the photo waits");
        fs::write(t.root.join("IMG_2041.MOV"), "video").unwrap();
        fs::write(t.root.join("IMG_2041.AAE"), "edits").unwrap();
        assert_eq!(t.look() + t.look(), 3);
        for name in ["IMG_2041.HEIC", "IMG_2041.MOV", "IMG_2041.AAE"] {
            assert!(t.root.join("Images").join(name).exists(), "{name}");
        }
        let record = t.sorta.records(None).unwrap().remove(0);
        t.sorta.apply(&t.sorta.undo_plan(&record.id).unwrap(), None, &Job::default()).unwrap();
        assert_eq!(t.look() + t.look() + t.look(), 0, "they were put back");
        assert!(t.root.join("IMG_2041.HEIC").exists() && t.root.join("IMG_2041.MOV").exists());

        // What goes with an old file stays with it.
        t.watch.known.insert("IMG_1111.HEIC".into());
        fs::write(t.root.join("IMG_1111.HEIC"), "old photo").unwrap();
        fs::write(t.root.join("IMG_1111.MOV"), "its video").unwrap();
        assert_eq!(t.look() + t.look(), 0);
    }

    #[test]
    fn a_new_file_gets_the_name_its_rule_wants() {
        let mut t = setup();
        let rules = "rules:\n  - {folder: Bills, keywords: [.pdf], clean: true, rename: 'Bill {number}'}";
        t.sorta.save_config(&t.sorta.global_config_path(), rules).unwrap();
        for (i, name) in ["acme (1).pdf", "zed.pdf"].iter().enumerate() {
            fs::write(t.root.join(name), name).unwrap();
            assert_eq!(t.look() + t.look(), 1);
            let new = t.root.join(format!("Bills/Bill 00{}.pdf", i + 1));
            assert_eq!(fs::read_to_string(new).unwrap(), *name);
        }
        let record = t.sorta.records(None).unwrap().remove(0);
        t.sorta.apply(&t.sorta.undo_plan(&record.id).unwrap(), None, &Job::default()).unwrap();
        assert_eq!(t.look() + t.look(), 0, "it was put back");
        assert!(t.root.join("zed.pdf").exists());
    }

    #[test]
    fn a_file_moves_on_when_it_is_old_enough() {
        let mut t = setup();
        let rules = "rules:
  - {folder: Installers, keywords: [.dmg]}
  - {trash: true, keywords: [.dmg], older_than: 30 days}
  - {folder: 'Old/{year}', keywords: [.psd], older_than: 30 days}";
        t.sorta.save_config(&t.sorta.global_config_path(), rules).unwrap();
        fs::create_dir(t.root.join("Installers")).unwrap();
        fs::write(t.root.join("Installers/mine.dmg"), "put here by hand").unwrap();
        fs::write(t.root.join("app.dmg"), "app").unwrap();
        fs::write(t.root.join("2024-05-06 draft.psd"), "draft").unwrap();
        assert_eq!(t.look() + t.look(), 1);
        assert!(t.root.join("Installers/app.dmg").exists());
        assert_eq!(t.look() + t.look(), 0);

        t.sorta.clock = || Zoned::now().checked_add(40.days()).unwrap();
        assert_eq!(t.look(), 0, "it isn't time to look again");
        t.watch.pace.look_again = Duration::ZERO;
        t.watch.due = Instant::now();
        assert_eq!(t.look() + t.look(), 2);
        assert!(!t.root.join("Installers/app.dmg").exists());
        assert!(t.root.join("Installers/mine.dmg").exists());
        assert!(t.root.join("Old/2024/2024-05-06 draft.psd").exists());

        // What comes back out of the Trash stays.
        for record in t.sorta.records(None).unwrap() {
            if record.operations.iter().any(|op| op.kind == Kind::Trash) {
                t.sorta.apply(&t.sorta.undo_plan(&record.id).unwrap(), None, &Job::default()).unwrap();
            }
        }
        assert!(t.root.join("Installers/app.dmg").exists());
        assert_eq!(t.look() + t.look() + t.look(), 0);
    }

    #[test]
    fn a_safari_download_moves_only_after_it_leaves_its_package() {
        let mut t = setup();
        let package = t.root.join("paper.pdf.download");
        fs::create_dir(&package).unwrap();
        fs::write(package.join("Info.plist"), "metadata").unwrap();
        fs::write(package.join("paper.pdf"), "half").unwrap();
        assert_eq!(t.look() + t.look(), 0);
        fs::write(package.join("paper.pdf"), "complete").unwrap();
        fs::rename(package.join("paper.pdf"), t.root.join("paper.pdf")).unwrap();
        fs::remove_dir_all(package).unwrap();
        assert_eq!(t.look() + t.look(), 1);
        assert_eq!(fs::read(t.root.join("Documents/paper.pdf")).unwrap(), b"complete");
    }

    #[test]
    fn arrivals_while_the_watched_folder_is_away_are_found_when_it_returns() {
        let mut t = setup();
        let away = t.root.with_file_name("Ünïcode Inbox");
        fs::rename(&t.root, &away).unwrap();
        assert!(t.sorta.sort_arrivals(&mut t.watch, &Job::default()).is_err());
        let file = fs::File::create(away.join("copy.pdf")).unwrap();
        std::io::Write::write_all(&mut &file, b"copy").unwrap();
        // A copy can keep its original modification time.
        file.set_modified(SystemTime::now() - Duration::from_secs(3 * 365 * 24 * 3600)).unwrap();
        drop(file);
        fs::rename(away, &t.root).unwrap();
        assert_eq!(t.look() + t.look(), 1);
        assert_eq!(fs::read(t.root.join("Documents/copy.pdf")).unwrap(), b"copy");
        assert!(t.root.join("old.pdf").exists());
        fs::write(t.root.join("after.pdf"), "after").unwrap();
        assert_eq!(t.look() + t.look(), 1);
        assert!(t.root.join("Documents/after.pdf").exists());
    }

    #[test]
    fn unfinished_downloads_wait() {
        let mut t = setup();
        // Firefox reserves the final name with an empty file.
        fs::write(t.root.join("film.mp4"), "").unwrap();
        fs::write(t.root.join("film.mp4.part"), "half").unwrap();
        fs::write(t.root.join("song.mp3"), "").unwrap();
        for _ in 0..3 {
            assert_eq!(t.look(), 0);
        }
        fs::rename(t.root.join("film.mp4.part"), t.root.join("film.mp4")).unwrap();
        assert_eq!(t.look() + t.look(), 1);
        assert!(t.root.join("Videos/film.mp4").exists());
        assert!(t.root.join("song.mp3").exists());
    }

    #[test]
    fn a_file_that_was_put_back_stays_when_renamed() {
        let mut t = setup();
        fs::write(t.root.join("a.pdf"), "a").unwrap();
        assert_eq!(t.look() + t.look(), 1);
        fs::rename(t.root.join("Documents/a.pdf"), t.root.join("a.pdf")).unwrap();
        assert_eq!(t.look() + t.look(), 0);
        fs::rename(t.root.join("a.pdf"), t.root.join("mine.pdf")).unwrap();
        for _ in 0..3 {
            assert_eq!(t.look(), 0);
        }
        assert!(t.root.join("mine.pdf").exists());
    }

    #[test]
    fn a_file_the_user_puts_back_stays_put() {
        let mut t = setup();
        fs::write(t.root.join("a.pdf"), "a").unwrap();
        fs::write(t.root.join("b.pdf"), "b").unwrap();
        assert_eq!(t.look() + t.look(), 2);
        let record = t.sorta.records(None).unwrap().remove(0);
        assert!(record.arrivals);
        fs::rename(t.root.join("Documents/b.pdf"), t.root.join("b.pdf")).unwrap();
        let undo = t.sorta.undo_plan(&record.id).unwrap();
        t.sorta.apply(&undo, None, &Job::default()).unwrap();
        assert!(t.root.join("a.pdf").exists());
        for _ in 0..3 {
            assert_eq!(t.look(), 0);
        }
        assert!(t.root.join("a.pdf").exists() && t.root.join("b.pdf").exists());
    }

    /// Linux soon gives the number of a deleted file to a new one.
    #[test]
    fn a_file_that_is_downloaded_again_is_sorted_again() {
        let mut t = setup();
        for n in 0..5 {
            fs::write(t.root.join("a.pdf"), "a").unwrap();
            assert_eq!(t.look() + t.look(), 1, "time {n}");
            fs::remove_file(t.root.join("Documents/a.pdf")).unwrap();
        }
    }

    #[test]
    fn a_crash_and_recovery_is_not_the_user_putting_files_back() {
        let mut t = setup();
        fs::write(t.root.join("a.pdf"), "a").unwrap();
        fs::write(t.root.join("b.pdf"), "bb").unwrap();
        let plan = t.sorta.plan_sort(&Request { root: t.root.clone(), ..Default::default() }, &Job::default()).unwrap();
        let picked = plan.operations.iter().filter(|op| op.source != "old.pdf").map(|op| op.id.clone()).collect();
        let moves = std::cell::Cell::new(0);
        let crash = |step: &str| match step == "after move" && moves.replace(moves.get() + 1) == 0 {
            true => Err(Error::new("crash", "simulated")),
            false => Ok(()),
        };
        t.sorta.apply_with(&plan, Some(&picked), true, None, &Job::default(), &crash, None).unwrap_err();

        // Watching starts again before anyone recovers. One file is still where it arrived.
        assert!(t.sorta.sort_arrivals(&mut t.watch, &Job::default()).is_ok());
        assert_eq!(t.sorta.sort_arrivals(&mut t.watch, &Job::default()).unwrap_err().code, "recovery_required");
        let id = t.sorta.interrupted().unwrap()[0].id.clone();
        t.sorta.recover(&id, &Job::default()).unwrap();
        t.watch.look_now();
        assert_eq!(t.look() + t.look(), 2);
        assert!(t.root.join("Documents/a.pdf").exists() && t.root.join("Documents/b.pdf").exists());
    }

    #[test]
    fn files_that_arrive_while_nothing_runs_are_found_later() {
        let mut t = setup();
        fs::write(t.root.join("late.pdf"), "late").unwrap();
        t.watch = t.sorta.watch(&t.root).unwrap();
        t.watch.pace = HURRY;
        assert_eq!(t.look() + t.look(), 1);
        assert!(t.root.join("old.pdf").exists());

        t.sorta.stop_watching(&t.root);
        fs::write(t.root.join("later.pdf"), "later").unwrap();
        t.watch = t.sorta.watch(&t.root).unwrap();
        t.watch.pace = HURRY;
        assert_eq!(t.look() + t.look(), 0, "watching started again after it arrived");
    }

    fn sleep(milliseconds: u64) {
        std::thread::sleep(Duration::from_millis(milliseconds));
    }

    #[test]
    fn a_failed_move_is_tried_again() {
        let mut t = setup();
        t.watch.pace.settle = Duration::from_millis(30);
        // Another change to this folder was interrupted, so nothing may move.
        let request = Request { root: t.root.clone(), ..Default::default() };
        let plan = t.sorta.plan_sort(&request, &Job::default()).unwrap();
        let mut record = t.sorta.apply(&plan, None, &Job::default()).unwrap();
        record.status = crate::Status::NeedsAttention;
        let path = t.sorta.data_dir().join(format!("transactions/{}.json", record.id));
        fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
        fs::write(t.root.join("a.pdf"), "a").unwrap();
        assert_eq!(t.look(), 0);
        sleep(40);
        let mut try_it = || t.sorta.sort_arrivals(&mut t.watch, &Job::default());
        assert_eq!(try_it().unwrap_err().code, "recovery_required");
        assert_eq!(try_it().unwrap_err().code, "recovery_required", "it says so for as long as it lasts");
        record.status = crate::Status::Done;
        fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
        t.watch.look_now();
        assert_eq!(t.look(), 1);
        assert_eq!(t.look(), 0);
        assert!(t.watch.failed.is_none());
    }

    #[test]
    fn one_bad_file_does_not_keep_back_the_rest() {
        let mut t = setup();
        fs::write(t.root.join("bad.pdf"), "bad").unwrap();
        assert_eq!(t.look(), 0);
        // As if Sorta crashed while it read this one.
        t.watch.waiting.get_mut("bad.pdf").unwrap().failures = 3;
        t.watch.waiting.get_mut("bad.pdf").unwrap().tried = Some(Instant::now());
        t.watch.pace.settle = Duration::from_millis(50);
        fs::write(t.root.join("good.pdf"), "good").unwrap();
        assert_eq!(t.look(), 0);
        sleep(60);
        assert_eq!(t.look(), 1);
        assert!(t.root.join("Documents/good.pdf").exists() && t.root.join("bad.pdf").exists());
        sleep(150);
        assert_eq!(t.look(), 1);
        assert!(t.root.join("Documents/bad.pdf").exists());
    }

    #[test]
    fn a_file_that_cannot_move_leaves_no_trail() {
        let mut t = setup();
        // A file where the folder should be.
        t.watch.known.insert("Documents".into());
        fs::write(t.root.join("Documents"), "mine").unwrap();
        fs::write(t.root.join("a.pdf"), "new").unwrap();
        assert_eq!(t.look() + t.look() + t.look(), 0);
        assert!(t.sorta.records(None).unwrap().is_empty());
        fs::remove_file(t.root.join("Documents")).unwrap();
        assert_eq!(t.look(), 1);
    }

    #[test]
    fn an_abandoned_download_is_looked_at_less_and_less() {
        let mut t = setup();
        t.watch.pace.settle = PACE.settle;
        fs::write(t.root.join("film.mp4.crdownload"), "half").unwrap();
        fs::write(t.root.join("empty.pdf"), "").unwrap();
        assert_eq!(t.look(), 0);
        let now = Instant::now();
        let hour = now + Duration::from_secs(60 * 60);
        let arrival = &t.watch.waiting["empty.pdf"];
        assert!(arrival.unfinished);
        assert_eq!(arrival.next(hour, &PACE) - hour, PACE.look_again);
        let looked = t.watch.looked;
        assert_eq!(t.look(), 0);
        assert_eq!(t.watch.looked, looked, "nothing changed, so it didn't look");
    }

    #[test]
    fn an_old_file_stays_after_an_app_saves_it_again() {
        let mut t = setup();
        t.watch.pace.settle = Duration::from_millis(50);
        t.look();
        // Many apps write a new file and then swap it in. Some take the old one away first.
        fs::remove_file(t.root.join("old.pdf")).unwrap();
        fs::write(t.root.join("no rule wants.this"), "other").unwrap();
        t.watch.look_now();
        t.look();
        fs::write(t.root.join("old.pdf"), "old, but edited").unwrap();
        // Simulate a delayed next scan without slowing down the save itself.
        *t.watch.gone.get_mut("old.pdf").unwrap() -= Duration::from_secs(1);
        t.watch.look_now();
        assert_eq!(t.look(), 0);
        assert!(t.watch.known.contains("old.pdf"));
        assert!(t.root.join("old.pdf").exists());

        // Once it is really gone, a file with its name is a new one.
        fs::remove_file(t.root.join("old.pdf")).unwrap();
        t.watch.look_now();
        t.look();
        *t.watch.gone.get_mut("old.pdf").unwrap() -= Duration::from_secs(1);
        t.watch.look_now();
        t.look();
        assert!(!t.watch.known.contains("old.pdf"));
        t.watch.pace = HURRY;
        fs::write(t.root.join("old.pdf"), "new").unwrap();
        t.watch.look_now();
        assert_eq!(t.look() + t.look(), 1);
    }

    #[test]
    fn a_name_is_new_again_once_the_last_file_is_deleted() {
        let mut t = setup();
        t.sorta.stop_watching(&t.root);
        // It was there before watching started, and nothing else is.
        for entry in fs::read_dir(&t.root).unwrap().flatten() {
            if entry.file_type().unwrap().is_file() {
                fs::remove_file(entry.path()).unwrap();
            }
        }
        fs::write(t.root.join("old.pdf"), "old").unwrap();
        t.watch = t.sorta.watch(&t.root).unwrap();
        t.watch.pace = HURRY;
        t.look();
        fs::remove_file(t.root.join("old.pdf")).unwrap();
        t.look();
        sleep(60);
        t.look();
        fs::write(t.root.join("old.pdf"), "new").unwrap();
        t.look();
        sleep(60);
        assert_eq!(t.look(), 1);
    }

    #[test]
    fn another_folder_at_the_same_path_keeps_its_existing_files() {
        for restart in [false, true] {
            let mut t = setup();
            t.look();
            let other = t.root.with_file_name("archive");
            sleep(20);
            fs::create_dir(&other).unwrap();
            if !replaced(t.watch.created, stat(&other).unwrap().created) {
                continue; // This disk doesn't distinguish their creation times.
            }
            fs::write(other.join("archive.pdf"), "archive").unwrap();
            fs::rename(&t.root, t.root.with_file_name("away")).unwrap();
            fs::rename(other, &t.root).unwrap();
            if restart {
                t.watch = t.sorta.watch(&t.root).unwrap();
                t.watch.pace = HURRY;
            }
            assert_eq!(t.look() + t.look(), 0);
            fs::write(t.root.join("new.pdf"), "new").unwrap();
            assert_eq!(t.look() + t.look(), 1);
            assert!(t.root.join("archive.pdf").exists() && t.root.join("Documents/new.pdf").exists());
        }
    }

    #[test]
    fn old_files_stay_when_a_disk_comes_back() {
        let mut t = setup();
        fs::write(t.root.join("older.pdf"), "older").unwrap();
        t.sorta.stop_watching(&t.root);
        t.watch = t.sorta.watch(&t.root).unwrap();
        t.watch.pace = HURRY;
        t.look();
        let away = t.root.with_file_name("away");
        fs::rename(&t.root, &away).unwrap();
        assert!(t.sorta.sort_arrivals(&mut t.watch, &Job::default()).is_err(), "it says that the folder is gone");
        // An empty folder where the disk was.
        fs::create_dir(&t.root).unwrap();
        t.look();
        t.look();
        fs::remove_dir(&t.root).unwrap();
        // The files are the same, but some disks give them other numbers.
        fs::create_dir(&t.root).unwrap();
        for name in ["old.pdf", "older.pdf"] {
            fs::copy(away.join(name), t.root.join(name)).unwrap();
        }
        assert_eq!(t.look() + t.look() + t.look(), 0);
        t.watch = t.sorta.watch(&t.root).unwrap();
        t.watch.pace = HURRY;
        assert_eq!(t.look() + t.look(), 0);
    }

    #[test]
    fn files_from_an_older_version_are_still_known() {
        assert_eq!(read_known(br#"[["a.pdf",12],["b.pdf",3]]"#), read_known(br#"["a.pdf","b.pdf"]"#));
        assert_eq!(read_known(b"nonsense"), None);
    }

    /// Waits for as long as the watch wants, and says how long the first file took.
    fn wait_for_one(t: &mut Setup, limit: Duration) -> Option<Duration> {
        let start = Instant::now();
        while start.elapsed() < limit {
            if t.look() > 0 {
                return Some(start.elapsed());
            }
            std::thread::park_timeout(t.watch.rest());
        }
        None
    }

    #[test]
    fn a_download_moves_soon_after_it_is_complete() {
        let mut t = setup();
        // Only the system's news can be this quick.
        t.watch.pace = Pace { check: (PACE.look_again, PACE.look_again), ..PACE };
        fs::write(t.root.join("film.mp4.crdownload"), "half").unwrap();
        assert_eq!(t.look(), 0);
        if t.watch.notices.is_none() {
            // Windows only tells about the drive with Sorta's data.
            #[cfg(not(windows))]
            panic!("the system doesn't say what changes");
            #[cfg(windows)]
            return;
        }
        let (partial, film) = (t.root.join("film.mp4.crdownload"), t.root.join("film.mp4"));
        let browser = std::thread::spawn(move || {
            sleep(1500);
            fs::write(&partial, "all of it").unwrap();
            fs::rename(partial, film).unwrap();
        });
        let took = wait_for_one(&mut t, Duration::from_secs(30)).expect("it never moved");
        browser.join().unwrap();
        assert!(took >= Duration::from_millis(2500), "it needs a moment for notes about the file: {took:?}");
        assert!(took < Duration::from_millis(5500), "that isn't quick: {took:?}");
        assert!(t.root.join("Videos/film.mp4").exists());
    }

    #[test]
    fn a_file_that_is_still_written_waits() {
        let mut t = setup();
        let second = Duration::from_millis(1000);
        t.watch.pace = Pace { settle: second, settle_grown: second, ..PACE };
        let path = t.root.join("film.mp4");
        let writer = std::thread::spawn(move || {
            use std::io::Write;
            let mut file = fs::File::create(path).unwrap();
            for _ in 0..10 {
                file.write_all(b"more").unwrap();
                file.flush().unwrap();
                sleep(300);
            }
        });
        wait_for_one(&mut t, Duration::from_secs(30)).expect("it never moved");
        assert!(writer.is_finished(), "it moved too early");
        assert_eq!(fs::read(t.root.join("Videos/film.mp4")).unwrap().len(), 40);
        writer.join().unwrap();
    }

    #[test]
    fn a_name_that_was_put_back_is_not_changed_again() {
        let mut t = setup();
        fs::create_dir(t.root.join(".sorta")).unwrap();
        let rules = "rules:\n  - {stay: true, rename: \"x {name}\", keywords: [.pdf]}";
        fs::write(t.root.join(".sorta/config"), rules).unwrap();
        fs::write(t.root.join("new.pdf"), "new").unwrap();
        assert_eq!(t.look() + t.look(), 1);
        assert!(t.root.join("x new.pdf").exists());
        let last = t.sorta.last_to_undo(&t.root).unwrap().unwrap();
        let plan = t.sorta.undo_plan(&last.id).unwrap();
        t.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert_eq!(t.look() + t.look() + t.look(), 0, "it was put back");
        assert!(t.root.join("new.pdf").exists());
    }
}
