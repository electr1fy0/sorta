//! What became of the files that Sorta moved. People move, rename, edit and delete them, and Sorta only
//! finds out by looking.

use crate::t;
use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(any(windows, target_os = "macos"))]
use crate::platform::by_inode;
#[cfg(all(unix, not(target_os = "macos")))]
use crate::platform::numbers_below;
use crate::platform::{Stat, stat};
use crate::scan::FoundFile;
use crate::sorta::{Draft, Job, Request, Sorta};
use crate::transactions::find_in;
use crate::{Error, Fingerprint, Kind, Mode, Operation, Plan, Progress, Record, Result, Status, paths};

/// How many files to look through for the ones that were moved. The search runs whenever the list of past
/// changes is shown.
const SEARCH: usize = 20_000;

/// A past change, and where its files are now.
#[derive(Debug, Clone)]
pub struct Past {
    pub record: Record,
    /// By operation.
    pub files: Vec<FileNow>,
    /// Sorta looked at every file, and not only until it knew whether to offer Undo.
    pub is_complete: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FileNow {
    pub place: Place,
    /// Where the file is, if Sorta found it.
    pub path: Option<PathBuf>,
    /// The rules would move it, so [`Sorta::sort_again`] works.
    pub can_sort: bool,
    /// A later change has the same file, and says more about it.
    pub is_old_news: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Place {
    /// Nobody looked, or the disk isn't there, or the system keeps Sorta out of its Trash.
    #[default]
    Unknown,
    /// Where Sorta put it.
    Here,
    /// Sorta put it back.
    PutBack,
    /// Someone moved, renamed or deleted it.
    Moved,
    /// Sorta moved it again later.
    MovedOn,
}

impl Past {
    fn unknown(record: Record) -> Self {
        let files = vec![FileNow::default(); record.operations.len()];
        Past { record, files, is_complete: false }
    }

    /// Whether undoing it would put back a file, as far as Sorta knows.
    pub fn can_undo(&self) -> bool {
        self.record.can_undo() && self.files.iter().any(FileNow::can_undo)
    }

    pub fn can_sort(&self) -> bool {
        self.files.iter().any(FileNow::can_sort_here)
    }
}

impl FileNow {
    pub fn can_undo(&self) -> bool {
        matches!(self.place, Place::Unknown | Place::Here)
    }

    fn can_sort_here(&self) -> bool {
        self.can_sort && !self.is_old_news
    }

    /// Whether Sorta knows that it isn't where it put it.
    fn is_away(&self) -> bool {
        matches!(self.place, Place::PutBack | Place::Moved)
    }
}

pub(crate) fn nanoseconds(record: &Record) -> i64 {
    i64::try_from(record.created_at.as_nanosecond()).unwrap_or(i64::MAX)
}

/// The same size and time, as after a disk numbered its files again.
fn same_stamp(a: &Fingerprint, b: &Fingerprint) -> bool {
    a.mod_time != 0 && a.mod_time == b.mod_time && a.size == b.size
}

/// The same file, whatever was written into it. A system may give the number of a deleted file to a new one,
/// which is younger. `moved` is when Sorta moved the file.
pub(crate) fn same_number(before: &Fingerprint, moved: i64, now: &Fingerprint) -> bool {
    let youngest = if before.created == 0 { moved } else { before.created };
    before.inode != 0 && before.inode == now.inode && now.created <= youngest
}

/// What is below a folder, by number, and whether that is all of it.
#[cfg(all(unix, not(target_os = "macos")))]
type Below = (HashMap<u64, PathBuf>, bool);

/// Says whether files are still the ones that changes moved. It keeps what it had to look for on the disk and in
/// the history, so that asking about thousands of files doesn't look thousands of times. Use it for one look only:
/// it doesn't see what changes afterwards.
pub(crate) struct Checks<'a> {
    pub records: &'a [Record],
    /// The files of all changes but undos, by number.
    numbers: OnceCell<HashMap<u64, Vec<At>>>,
    #[cfg(all(unix, not(target_os = "macos")))]
    below: RefCell<HashMap<PathBuf, Below>>,
    /// The names in a folder, in order.
    names: RefCell<HashMap<PathBuf, Vec<String>>>,
}

impl<'a> Checks<'a> {
    pub(crate) fn new(records: &'a [Record]) -> Self {
        Checks {
            records,
            numbers: OnceCell::new(),
            #[cfg(all(unix, not(target_os = "macos")))]
            below: RefCell::default(),
            names: RefCell::default(),
        }
    }

    /// Whether the file at `path`, where a change put one, is still that file.
    ///
    /// Many apps save a file by putting a new one in its place. That is still the file, unless there are signs
    /// that someone put another one there.
    pub(crate) fn is_still(&self, record: &Record, op: &Operation, path: &Path, found: &Stat) -> bool {
        let (before, now, moved) = (&op.fingerprint, Fingerprint::from(found), nanoseconds(record));
        // What is in a folder changes all the time, so only its number and age say which one it is.
        if op.folder {
            return same_number(before, moved, &now);
        }
        // v0.7.0 noted next to nothing.
        let unknown = before.inode == 0 && before.mod_time == 0;
        if unknown || same_number(before, moved, &now) {
            return true;
        }
        // Nobody edits a file in the Trash.
        if op.kind == Kind::Trash {
            return same_stamp(before, &now);
        }
        let numbers = self.numbers.get_or_init(|| {
            let mut numbers: HashMap<u64, Vec<At>> = HashMap::new();
            for (r, other) in self.records.iter().enumerate().filter(|(_, other)| other.mode != Mode::Undo) {
                for (o, op) in other.operations.iter().enumerate() {
                    numbers.entry(op.fingerprint.inode).or_default().push((r, o));
                }
            }
            numbers
        });
        let is_other = |&(r, o): &At| {
            let (other, op) = (&self.records[r], &self.records[r].operations[o]);
            other.id != record.id
                && same_number(&op.fingerprint, nanoseconds(other), &now)
                && other.folder() == record.folder()
        };
        if numbers.get(&now.inode).is_some_and(|all| all.iter().any(is_other)) {
            return false;
        }
        let root = Path::new(&record.root);
        let elsewhere = || {
            // An incomplete search cannot rule out a replacement.
            let Ok(found) = self.find_number(root, before.inode) else { return true };
            found.is_some_and(|other| {
                let other = Fingerprint::from(&other);
                let known = before.created == 0 || before.created == other.created || same_stamp(before, &other);
                known && same_number(before, moved, &other)
            })
        };
        if !self.is_backed_up(path, before.inode) && elsewhere() {
            return false;
        }
        // A Mac and Windows keep the first date when an app saves a file. This comes last, because Windows also gives
        // it to any new file that takes the name of one that left within seconds.
        // Matching timestamps can survive a copy. Only trust them after looking for the original.
        same_stamp(before, &now) || before.created != 0 && before.created == now.created || now.mod_time >= moved
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn find_number(&self, root: &Path, inode: u64) -> io::Result<Option<Stat>> {
        by_inode(root, inode)
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn find_number(&self, root: &Path, inode: u64) -> io::Result<Option<Stat>> {
        let mut below = self.below.borrow_mut();
        let (found, all) = below.entry(root.to_owned()).or_insert_with(|| numbers_below(root));
        match found.get(&inode) {
            Some(path) => stat(path).map(Some),
            None if *all => Ok(None),
            None => Err(io::ErrorKind::TimedOut.into()),
        }
    }

    /// Whether the old file is next to the new one as `name~` or `name.bak`, which is how some editors save.
    fn is_backed_up(&self, path: &Path, inode: u64) -> bool {
        let (Some(folder), Some(name)) = (path.parent(), path.file_name().and_then(|name| name.to_str())) else {
            return false;
        };
        let mut names = self.names.borrow_mut();
        let names = names.entry(folder.to_owned()).or_insert_with(|| {
            let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
            let mut names: Vec<String> = entries.filter_map(|entry| entry.file_name().into_string().ok()).collect();
            names.sort_unstable();
            names
        });
        let after = names.partition_point(|other| other.as_str() <= name);
        let mut longer = names[after..].iter().take_while(|other| other.starts_with(name));
        longer.any(|other| stat(&folder.join(other)).is_ok_and(|found| found.inode == inode))
    }
}

/// A file of a past change: which record, and which of its operations.
type At = (usize, usize);

/// Every file of past changes, to find the later ones with the same file.
struct Index<'a> {
    records: &'a [Record],
    checks: Checks<'a>,
    numbers: HashMap<(Cow<'a, str>, u64), Vec<At>>,
    /// Also by name, as a folder can be full of files with one size and time.
    stamps: HashMap<(Cow<'a, str>, u64, i64, String), Vec<At>>,
}

impl<'a> Index<'a> {
    fn new(records: &'a [Record]) -> Self {
        let mut index =
            Index { records, checks: Checks::new(records), numbers: HashMap::new(), stamps: HashMap::new() };
        for (r, record) in records.iter().enumerate() {
            if record.status != Status::Done || record.undo_of.is_some() {
                continue;
            }
            for (o, op) in record.operations.iter().enumerate() {
                let (root, print) = (record.folder(), &op.fingerprint);
                index.numbers.entry((root.clone(), print.inode)).or_default().push((r, o));
                let name = paths::name(&op.source).to_owned();
                index.stamps.entry((root, print.size, print.mod_time, name)).or_default().push((r, o));
            }
        }
        index
    }

    /// The later changes to the file of this operation. `r` counts from the newest record.
    fn later(&self, r: usize, op: &Operation) -> impl Iterator<Item = (&'a Record, &'a Operation)> {
        let (record, before) = (&self.records[r], &op.fingerprint);
        let root = record.folder();
        let numbers = self.numbers.get(&(root.clone(), before.inode)).into_iter().flatten();
        let mut names = vec![paths::name(&op.source).to_owned(), paths::name(&op.destination).to_owned()];
        names.dedup();
        // Copies often have the same time, but not the same name.
        let stamps: Vec<&Vec<At>> = names
            .into_iter()
            .filter(|_| before.mod_time != 0)
            .filter_map(|name| self.stamps.get(&(root.clone(), before.size, before.mod_time, name)))
            .collect();
        let stamps = stamps.into_iter().flatten();
        let all = numbers.map(|at| (at, false)).chain(stamps.map(|at| (at, true)));
        let (before, moved) = (before.clone(), nanoseconds(record));
        all.filter(move |((other, _), _)| *other < r)
            .map(|((r, o), by_stamp)| (&self.records[*r], &self.records[*r].operations[*o], by_stamp))
            .filter(move |(_, other, by_stamp)| *by_stamp || same_number(&before, moved, &other.fingerprint))
            .map(|(record, op, _)| (record, op))
    }

    fn look(&self, r: usize, op: &Operation) -> FileNow {
        let record = &self.records[r];
        let is_old_news = self.later(r, op).next().is_some();
        let file = |place, path| FileNow { place, path, can_sort: false, is_old_news };
        if record.is_put_back(&op.destination) {
            return file(Place::PutBack, None);
        }
        if self.later(r, op).any(|(later, op)| !later.is_put_back(&op.destination)) {
            return file(Place::MovedOn, None);
        }
        let trashed = op.kind == Kind::Trash;
        if trashed && op.trashed.is_empty() {
            return file(Place::Unknown, None);
        }
        let path =
            if trashed { PathBuf::from(&op.trashed) } else { paths::on_disk(Path::new(&record.root), &op.destination) };
        match stat(&path) {
            Ok(found)
                if (found.is_file() || op.folder && found.is_dir())
                    && self.checks.is_still(record, op, &path, &found) =>
            {
                file(Place::Here, Some(path))
            }
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => file(Place::Unknown, None),
            // Its disk may not be connected.
            Err(_) if op.goes_elsewhere() && !path.parent().is_some_and(Path::is_dir) => file(Place::Unknown, None),
            _ => file(Place::Moved, None),
        }
    }
}

/// A file that isn't where Sorta put it, and the change that moved it.
#[derive(Clone, Copy)]
struct Away<'a> {
    record: &'a Record,
    op: &'a Operation,
}

/// Finds these files among the ones in their folder. The answers are in the same order.
fn find_again(records: &[Record], away: &[Away], files: &[FoundFile]) -> Vec<Option<usize>> {
    let checks = Checks::new(records);
    let mut numbers = HashMap::new();
    let mut stamps = HashMap::new();
    let mut names = HashMap::new();
    for (i, file) in files.iter().enumerate() {
        let print = &file.fingerprint;
        numbers.insert(print.inode, i);
        stamps.insert((paths::name(&file.rel), print.size, print.mod_time), i);
        names.insert(file.rel.as_str(), i);
    }
    let find = |away: &Away| {
        let (op, before) = (away.op, &away.op.fingerprint);
        let same = |i: &usize| same_number(before, nanoseconds(away.record), &files[*i].fingerprint);
        let by_stamp = |rel: &str| {
            let found = stamps.get(&(paths::name(rel), before.size, before.mod_time)).copied();
            found.filter(|_| before.mod_time != 0)
        };
        // An app may have saved it as a new file after it was put back.
        let put_back = || {
            let i = *names.get(op.source.as_str()).filter(|_| away.record.is_put_back(&op.destination))?;
            let found = stat(&files[i].path).ok()?;
            checks.is_still(away.record, op, &files[i].path, &found).then_some(i)
        };
        let by_number = numbers.get(&before.inode).copied().filter(same);
        by_number.or_else(|| by_stamp(&op.destination)).or_else(|| by_stamp(&op.source)).or_else(put_back)
    };
    away.iter().map(find).collect()
}

impl Sorta {
    /// The newest changes, and what became of their files. Looking at every file can take a while, so that
    /// is only done for arrivals and for the changes with these ids.
    pub fn look_back(&self, count: usize, opened: &HashSet<String>) -> Result<Vec<Past>> {
        let records = self.records(None)?;
        let index = Index::new(&records);
        let mut roots: HashMap<&str, bool> = HashMap::new();
        let mut past: Vec<Past> = records.iter().take(count).cloned().map(Past::unknown).collect();
        let mut away: HashMap<&str, Vec<At>> = HashMap::new();
        for (r, (record, past)) in records.iter().zip(&mut past).enumerate() {
            let every = record.arrivals || record.dropped || opened.contains(&record.id);
            past.is_complete = every;
            let is_there = roots.entry(&record.root).or_insert_with(|| Path::new(&record.root).is_dir());
            if !*is_there || record.status != Status::Done || record.undo_of.is_some() {
                continue;
            }
            for (o, op) in record.operations.iter().enumerate() {
                past.files[o] = index.look(r, op);
                // One is enough to offer Undo.
                if !every && past.files[o].place == Place::Here {
                    break;
                }
            }
            // Files from elsewhere may have gone back there, and nobody wants every folder searched.
            if record.mode == Mode::Sort && record.into.is_empty() && (every || !past.can_undo()) {
                let lost = past.files.iter().enumerate().filter(|(_, file)| file.is_away() && !file.is_old_news);
                away.entry(&record.root).or_default().extend(lost.map(|(o, _)| (r, o)));
            }
        }
        for (root, places) in away.into_iter().filter(|(_, places)| !places.is_empty()) {
            let files: Vec<_> =
                places.iter().map(|(r, o)| Away { record: &records[*r], op: &records[*r].operations[*o] }).collect();
            // A folder that can't be read has none of them.
            let Ok((found, plan)) = self.search(root, &records, &files) else { continue };
            let moves: HashSet<&str> = plan.operations.iter().map(|op| op.source.as_str()).collect();
            for ((r, o), rel) in places.into_iter().zip(found) {
                let Some(rel) = rel else { continue };
                let file = &mut past[r].files[o];
                file.can_sort = moves.contains(rel.as_str());
                file.path = Some(paths::on_disk(Path::new(root), &rel));
            }
        }
        Ok(past)
    }

    /// Looks through a folder, or only its top if it is very large.
    fn search(&self, root: &str, records: &[Record], away: &[Away]) -> Result<(Vec<Option<String>>, Plan)> {
        let enough = AtomicBool::new(false);
        let count = |progress: Progress| {
            if progress.stage == "discovery" && progress.completed > SEARCH {
                enough.store(true, Ordering::Relaxed);
            }
        };
        let job = Job { cancelled: Some(&enough), progress: Some(&count) };
        match self.plan_again(root, records, away, usize::MAX, &job) {
            Err(e) if e.code == "cancelled" => self.plan_again(root, records, away, 0, &Job::default()),
            result => result,
        }
    }

    /// Finds files, and proposes moving them by the rules with whatever belongs to them.
    fn plan_again(
        &self,
        root: &str,
        records: &[Record],
        away: &[Away],
        max_depth: usize,
        job: &Job,
    ) -> Result<(Vec<Option<String>>, Plan)> {
        let request = Request { root: root.into(), max_depth, ..Request::default() };
        let mut draft = Draft::new(self, &request, Mode::Sort, job)?;
        let files = std::mem::take(&mut draft.scan.files);
        draft.skipped.clear();
        let found: Vec<Option<String>> =
            find_again(records, away, &files).into_iter().map(|i| Some(files[i?].rel.clone())).collect();
        let set = |rel: &String| draft.together.leader(rel).unwrap_or(rel).clone();
        let sets: HashSet<String> = found.iter().flatten().map(set).collect();
        let files = files.into_iter().filter(|file| sets.contains(&set(&file.rel))).collect();
        let mut candidates = draft.sort_candidates(files, Vec::new(), &Request::default(), self, job)?;
        draft.name_candidates(&mut candidates, &BTreeMap::new(), &self.details, job)?;
        draft.add(candidates, job)?;
        Ok((found, draft.finish(self)?))
    }

    /// Hands files back to the rules that were put back, or that someone moved elsewhere in the folder: all
    /// of a change, or the one that it had moved to `file` and what belongs to that.
    pub fn sort_again(&self, id: &str, file: Option<&str>, job: &Job) -> Result<Record> {
        let records = self.records(None)?;
        let record = find_in(&records, id)?;
        let r = records.iter().position(|other| other.id == record.id).unwrap_or_default();
        let index = Index::new(&records);
        let set = file.map(|file| record.operations.iter().find(|op| op.destination == file).map(|op| op.set(false)));
        let wanted = record.operations.iter().filter(|op| set.is_none_or(|set| set == Some(op.set(false))));
        let away: Vec<_> = wanted.filter(|op| index.look(r, op).is_away()).map(|op| Away { record, op }).collect();
        let nothing = |why: &str| Error::new("nothing_to_sort", why.to_owned());
        if away.is_empty() {
            return Err(nothing(t!("it is where Sorta put it")));
        }
        if !record.into.is_empty() {
            return Err(nothing(t!("it came from another folder. Drop it on Sorta again")));
        }
        let (found, mut plan) = self.plan_again(&record.root, &records, &away, usize::MAX, job)?;
        if plan.operations.is_empty() {
            return Err(match plan.skipped.first() {
                Some(skipped) => {
                    nothing(&t!("{file} stays: {reason}", file = paths::name(&skipped.path), reason = skipped.reason))
                }
                None if found.iter().all(Option::is_none) => nothing(t!("it is no longer in this folder")),
                None => nothing(t!("your rules leave it where it is")),
            });
        }
        plan.dropped = record.dropped;
        let again = if record.arrivals { self.apply_arrivals(&plan, job)? } else { self.apply(&plan, None, job)? };
        self.forget(&again);
        match again.skipped.first() {
            Some(skipped) if again.operations.is_empty() => {
                Err(nothing(&t!("{file} stays: {reason}", file = paths::name(&skipped.path), reason = skipped.reason)))
            }
            _ => Ok(again),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    struct Setup {
        _dir: tempfile::TempDir,
        root: PathBuf,
        sorta: Sorta,
    }

    /// A folder whose files have just been sorted, as if they had arrived.
    fn sorted(names: &[&str]) -> (Setup, String) {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("inbox");
        fs::create_dir(&root).unwrap();
        for name in names {
            fs::write(root.join(name), name).unwrap();
        }
        let t = Setup { sorta: Sorta::new(dir.path().join("data")), _dir: dir, root };
        t.sorta.save_config(&t.sorta.global_config_path(), crate::config::DEFAULT).unwrap();
        let request = Request { root: t.root.clone(), ..Request::default() };
        let plan = t.sorta.plan_sort(&request, &Job::default()).unwrap();
        let id = t.sorta.apply_arrivals(&plan, &Job::default()).unwrap().id;
        // Clocks of disks only count in steps of some milliseconds.
        std::thread::sleep(std::time::Duration::from_millis(30));
        (t, id)
    }

    impl Setup {
        fn mv(&self, from: &str, to: &str) {
            fs::create_dir_all(self.root.join(to).parent().unwrap()).unwrap();
            fs::rename(self.root.join(from), self.root.join(to)).unwrap();
        }

        fn write(&self, rel: &str, text: &str) {
            fs::write(self.root.join(rel), text).unwrap();
        }

        /// As many apps save: a new file takes the place of the old one.
        fn save(&self, rel: &str, text: &str) {
            self.write("saving.tmp", text);
            self.mv("saving.tmp", rel);
        }

        fn read(&self, rel: &str) -> Option<String> {
            fs::read_to_string(self.root.join(rel)).ok()
        }

        fn undo(&self, id: &str) -> Vec<String> {
            let plan = self.sorta.undo_plan(id).unwrap();
            if !plan.operations.is_empty() {
                self.sorta.apply(&plan, None, &Job::default()).unwrap();
            }
            plan.skipped.into_iter().map(|skipped| skipped.reason).collect()
        }

        /// The only file of a change.
        fn file(&self, id: &str) -> FileNow {
            let past = self.sorta.look_back(99, &HashSet::new()).unwrap();
            past.into_iter().find(|past| past.record.id == id).unwrap().files.remove(0)
        }

        fn again(&self, id: &str, file: Option<&str>) -> Result<Record> {
            self.sorta.sort_again(id, file, &Job::default())
        }
    }

    #[test]
    fn undo_leaves_another_file_with_that_name_alone() {
        let (t, id) = sorted(&["bill.pdf"]);
        t.mv("Documents/bill.pdf", "Taxes/bill.pdf");
        t.write("Documents/bill.pdf", "another bill");
        assert_eq!(t.undo(&id), ["another file is there now"]);
        assert_eq!(t.read("Documents/bill.pdf").unwrap(), "another bill");
        assert_eq!(t.file(&id).place, Place::Moved);

        // An old file is no edit, wherever the first one went.
        let (t, id) = sorted(&["bill.pdf"]);
        t.mv("Documents/bill.pdf", "../bill.pdf");
        t.write("Documents/bill.pdf", "another bill");
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(9999);
        fs::File::options().write(true).open(t.root.join("Documents/bill.pdf")).unwrap().set_modified(old).unwrap();
        assert_eq!(t.undo(&id), ["another file is there now"]);

        // Sorta put the other one there.
        let (t, id) = sorted(&["bill.pdf"]);
        t.mv("Documents/bill.pdf", "../bill.pdf");
        t.write("bill.pdf", "another bill");
        let request = Request { root: t.root.clone(), ..Request::default() };
        let plan = t.sorta.plan_sort(&request, &Job::default()).unwrap();
        let newer = t.sorta.apply(&plan, None, &Job::default()).unwrap().id;
        assert_eq!(t.undo(&id), ["another file is there now"]);
        assert_eq!(t.undo(&newer), [""; 0]);
        assert_eq!(t.read("bill.pdf").unwrap(), "another bill");
    }

    #[test]
    fn undo_puts_back_a_file_however_it_was_edited() {
        for how in 0..3 {
            let (t, id) = sorted(&["bill.pdf"]);
            match how {
                0 => t.write("Documents/bill.pdf", "edited"),
                1 => t.save("Documents/bill.pdf", "edited"),
                _ => {
                    t.mv("Documents/bill.pdf", "Documents/bill.pdf~");
                    t.write("Documents/bill.pdf", "edited");
                }
            }
            assert_eq!(t.file(&id).place, Place::Here, "{how}");
            assert!(t.undo(&id).is_empty(), "{how}");
            assert_eq!(t.read("bill.pdf").unwrap(), "edited");
        }
    }

    #[test]
    fn a_file_that_was_away_can_still_be_undone_when_it_is_back() {
        let (t, id) = sorted(&["a.pdf", "b.pdf"]);
        t.mv("Documents/b.pdf", "Taxes/b.pdf");
        assert_eq!(t.undo(&id), ["it is no longer there"]);
        assert!(t.read("a.pdf").is_some() && t.sorta.find(&id).unwrap().can_undo());
        t.mv("Taxes/b.pdf", "Documents/b.pdf");
        assert!(t.undo(&id).is_empty());
        assert!(t.read("b.pdf").is_some() && !t.sorta.find(&id).unwrap().can_undo());
    }

    #[test]
    fn the_last_undo_is_one_that_works() {
        let (t, first) = sorted(&["a.pdf"]);
        t.write("b.pdf", "b");
        let request = Request { root: t.root.clone(), ..Request::default() };
        let plan = t.sorta.plan_sort(&request, &Job::default()).unwrap();
        let second = t.sorta.apply(&plan, None, &Job::default()).unwrap().id;
        let last = || t.sorta.last_to_undo(&t.root).unwrap().unwrap().id;
        assert_eq!(last(), second);
        fs::remove_file(t.root.join("Documents/b.pdf")).unwrap();
        assert_eq!(last(), first);
        fs::remove_file(t.root.join("Documents/a.pdf")).unwrap();
        assert_eq!(last(), second, "it says why");
    }

    #[test]
    fn a_file_is_sorted_again_wherever_it_went_in_the_folder() {
        for to in ["bill.pdf", "Taxes/2026/bill.pdf", "Documents/paid.pdf"] {
            let (t, id) = sorted(&["bill.pdf"]);
            assert_eq!(t.again(&id, None).unwrap_err().code, "nothing_to_sort", "it didn't move");
            t.mv("Documents/bill.pdf", to);
            let file = t.file(&id);
            assert_eq!((file.place, file.path), (Place::Moved, Some(t.root.join(to))));
            // The rules only care about the folder.
            assert_eq!(file.can_sort, to != "Documents/paid.pdf", "{to}");
            let again = t.again(&id, Some("Documents/bill.pdf"));
            if !file.can_sort {
                assert_eq!(again.unwrap_err().code, "nothing_to_sort");
                continue;
            }
            let again = again.unwrap();
            assert!(again.arrivals && t.read("Documents/bill.pdf").is_some());
            let old = t.file(&id);
            assert!(old.place == Place::MovedOn && old.is_old_news && !old.can_sort);
            assert_eq!(t.file(&again.id).place, Place::Here);
            assert!(t.undo(&again.id).is_empty());
            assert!(t.read(to).is_some());
        }
    }

    #[test]
    fn a_file_that_was_put_back_is_sorted_again_with_what_belongs_to_it() {
        let (t, id) = sorted(&["IMG_2041.HEIC", "IMG_2041.MOV", "bill.pdf"]);
        t.undo(&id);
        let past = t.sorta.look_back(9, &HashSet::new()).unwrap().pop().unwrap();
        assert!(past.can_sort() && !past.can_undo());
        assert!(past.files.iter().all(|file| file.place == Place::PutBack && file.can_sort));
        assert_eq!(t.again(&id, Some("Images/IMG_2041.MOV")).unwrap().operations.len(), 2);
        assert!(t.read("Images/IMG_2041.HEIC").is_some() && t.read("bill.pdf").is_some());

        // The rest, which an app has saved in the meantime.
        t.save("bill.pdf", "edited");
        assert_eq!(t.again(&id, None).unwrap().operations.len(), 1);
        assert_eq!(t.read("Documents/bill.pdf").unwrap(), "edited");
    }

    #[test]
    fn sorting_again_is_only_offered_where_it_works() {
        // It left the folder.
        let (t, id) = sorted(&["bill.pdf"]);
        t.mv("Documents/bill.pdf", "../bill.pdf");
        let file = t.file(&id);
        assert!(file.place == Place::Moved && file.path.is_none() && !file.can_sort);
        assert_eq!(t.again(&id, None).unwrap_err().message, "it is no longer in this folder");

        // Something else has the name there.
        let (t, id) = sorted(&["bill.pdf"]);
        t.undo(&id);
        fs::create_dir_all(t.root.join("Documents")).unwrap();
        t.write("Documents/bill.pdf", "another");
        assert!(t.file(&id).can_sort);
        t.again(&id, None).unwrap();
        assert!(t.root.join("Documents/bill 2.pdf").exists());

        // No rule wants it now.
        let (t, id) = sorted(&["bill.pdf"]);
        t.undo(&id);
        assert!(t.file(&id).can_sort);
        let rules = "rules: [{folder: Images, keywords: [.png]}]";
        t.sorta.save_config(&t.sorta.global_config_path(), rules).unwrap();
        assert!(!t.file(&id).can_sort);
        assert_eq!(t.again(&id, None).unwrap_err().message, "your rules leave it where it is");
    }

    #[test]
    fn every_file_of_an_opened_change_is_looked_at() {
        let (t, _) = sorted(&["old.pdf"]);
        for name in ["a.pdf", "b.pdf", "c.pdf", "d.pdf"] {
            t.write(name, name);
        }
        let request = Request { root: t.root.clone(), ..Request::default() };
        let plan = t.sorta.plan_sort(&request, &Job::default()).unwrap();
        let id = t.sorta.apply(&plan, None, &Job::default()).unwrap().id;
        t.mv("Documents/b.pdf", "Taxes/b.pdf");
        fs::remove_file(t.root.join("Documents/c.pdf")).unwrap();
        let look = |opened: &[&String]| {
            let opened = opened.iter().map(|id| (*id).clone()).collect();
            t.sorta.look_back(9, &opened).unwrap().into_iter().find(|past| past.record.id == id).unwrap()
        };
        let closed = look(&[]);
        assert!(!closed.is_complete && closed.can_undo() && closed.files[1].place == Place::Unknown);

        let past = look(&[&id]);
        assert!(past.is_complete && past.can_undo());
        let places: Vec<_> = past.files.iter().map(|file| (file.place, file.can_sort)).collect();
        assert_eq!(places, [(Place::Here, false), (Place::Moved, true), (Place::Moved, false), (Place::Here, false)]);
        assert_eq!(past.files[1].path, Some(t.root.join("Taxes/b.pdf")));
    }

    #[test]
    fn a_missing_folder_says_nothing_about_its_files() {
        let (t, id) = sorted(&["bill.pdf"]);
        fs::rename(&t.root, t.root.with_file_name("away")).unwrap();
        let file = t.file(&id);
        assert!(file.place == Place::Unknown && file.can_undo());
    }
}
