//! A folder as it was before earlier changes, to look at and to go back to.
//!
//! Going back is undoing those changes, newest first. [`Sorta::rewind`] works all of that out without
//! moving anything: each undo is planned on a [`Disk`] on which the later ones have happened already, with
//! the same checks. So looking at another moment is only reading the answer.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::past::Checks;
use crate::sorta::{Job, Sorta};
use crate::transactions::note_undo;
use crate::{Error, Kind, Mode, Operation, Plan, Progress, Record, Result, paths, t};

/// Loose files to list at most.
const LOOSE: usize = 20_000;

/// Where things are once some moves have been made that haven't been.
#[derive(Debug, Default)]
pub(crate) struct Disk {
    /// What is at a path: the file or folder that is at another one now, or nothing.
    /// In the order of their parts, so what is in a folder comes right after it.
    moved: BTreeMap<PathBuf, Option<PathBuf>>,
}

impl Disk {
    /// Where on the real disk the thing is that would be at `path`, if anything.
    pub(crate) fn real(&self, path: &Path) -> Option<PathBuf> {
        if self.moved.is_empty() {
            return Some(path.to_owned());
        }
        for folder in path.ancestors() {
            if let Some(real) = self.moved.get(folder) {
                let rest = path.strip_prefix(folder).unwrap_or(path);
                return real
                    .as_ref()
                    .map(|real| if rest.as_os_str().is_empty() { real.clone() } else { real.join(rest) });
            }
        }
        Some(path.to_owned())
    }

    /// Moves all of these at once, as `(where it is read, from, to)`.
    fn apply(&mut self, moves: Vec<(Option<PathBuf>, Option<PathBuf>, PathBuf)>) {
        let found: Vec<_> = moves
            .iter()
            .map(|(trashed, from, _)| trashed.clone().or_else(|| from.as_ref().and_then(|from| self.real(from))))
            .collect();
        // What was moved inside a folder before goes along with it.
        let mut carried = Vec::new();
        for (_, from, to) in &moves {
            let Some(from) = from else { continue };
            let inside = self.moved.range(from.clone()..).take_while(|(path, _)| path.starts_with(from));
            for (path, real) in inside.filter(|(path, _)| *path != from) {
                let rest = path.strip_prefix(from).unwrap_or(path);
                carried.push((path.clone(), to.join(rest), real.clone()));
            }
        }
        for (path, ..) in &carried {
            self.moved.remove(path);
        }
        for (_, from, _) in &moves {
            if let Some(from) = from {
                self.moved.insert(from.clone(), None);
            }
        }
        for ((_, _, to), real) in moves.into_iter().zip(found) {
            self.moved.insert(to, real);
        }
        self.moved.extend(carried.into_iter().map(|(_, path, real)| (path, real)));
    }
}

/// A folder's past.
#[derive(Debug, Clone, Default)]
pub struct Rewind {
    /// The moments to go back to, oldest first. Going back to one means undoing it and all that came after.
    pub stops: Vec<Stop>,
    /// The files that those changes moved.
    pub files: Vec<Trace>,
    /// The files at the top of the folder that are there now and that none of this moves, by name.
    pub loose: Vec<Loose>,
}

/// A change to go back to before, or a day's worth of files that watching sorted one after another.
#[derive(Debug, Clone)]
pub struct Stop {
    /// When the first of it happened.
    pub at: Timestamp,
    /// Its changes, newest first.
    pub ids: Vec<String>,
    /// How many files it moved.
    pub moved: usize,
    pub mode: Mode,
    pub arrivals: bool,
}

#[derive(Debug, Clone)]
pub struct Loose {
    pub name: String,
    /// When it got there, as far as the system says.
    pub since: i64,
}

/// One file, or folder, and where going back takes it. Paths are from the folder, unless they are outside it.
#[derive(Debug, Clone)]
pub struct Trace {
    /// Where the last change that moved it put it. Empty for the Trash.
    pub put: String,
    pub folder: bool,
    /// Newest change first.
    steps: Vec<Step>,
}

#[derive(Debug, Clone)]
struct Step {
    stop: usize,
    to: String,
    /// Why it stays, if it does.
    stays: Option<String>,
}

/// Where a file is after going back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then<'a> {
    /// None of the undone changes moved it.
    Untouched,
    /// It goes back here.
    Back(&'a str),
    /// It was here, but Sorta can't put it back.
    Stays { was: &'a str, why: &'a str },
}

impl Trace {
    /// After undoing the stop with this number and all that came after it.
    pub fn at(&self, stop: usize) -> Then<'_> {
        match self.steps.iter().take_while(|step| step.stop >= stop).last() {
            None => Then::Untouched,
            Some(Step { to, stays: Some(why), .. }) => Then::Stays { was: to, why },
            Some(Step { to, .. }) => Then::Back(to),
        }
    }
}

impl Rewind {
    /// The changes to undo to get to before this stop, in the order to undo them.
    pub fn changes_since(&self, stop: usize) -> Vec<String> {
        self.stops.iter().skip(stop).rev().flat_map(|stop| stop.ids.iter().cloned()).collect()
    }

    /// How many files go back and how many can't.
    pub fn counts(&self, stop: usize) -> (usize, usize) {
        let mut counts = (0, 0);
        for file in &self.files {
            match file.at(stop) {
                Then::Back(_) => counts.0 += 1,
                Then::Stays { .. } => counts.1 += 1,
                Then::Untouched => {}
            }
        }
        counts
    }
}

impl Sorta {
    /// Undoes these changes, in this order. Returns them as one record, and the ids of the undos, which
    /// [`Sorta::go_forward`] takes back.
    pub fn go_back(&self, ids: &[String], job: &Job) -> Result<(Record, Vec<String>)> {
        self.one_after_another(ids, job, |records, id| self.undo_plan_from(records, id))
    }

    /// Takes back what [`Sorta::go_back`] did, the last first.
    pub fn go_forward(&self, undos: &[String], job: &Job) -> Result<Record> {
        let newest_first: Vec<String> = undos.iter().rev().cloned().collect();
        let (mut record, _) =
            self.one_after_another(&newest_first, job, |records, id| self.redo_plan_from(records, id))?;
        // Those files were moved, not put back.
        record.mode = Mode::Custom;
        Ok(record)
    }

    /// There can be thousands of changes, so the records are read only once.
    fn one_after_another(
        &self,
        ids: &[String],
        job: &Job,
        plan: impl Fn(&[Record], &str) -> Result<Plan>,
    ) -> Result<(Record, Vec<String>)> {
        let mut records = self.records(None)?;
        let mut done: Option<Record> = None;
        let mut made = Vec::new();
        let mut stayed = Vec::new();
        for (n, id) in ids.iter().enumerate() {
            if job.check().is_err() {
                break;
            }
            job.report(Progress { stage: "going_back", completed: n, total: ids.len() });
            let plan = plan(&records, id)?;
            stayed.extend(plan.skipped.iter().cloned());
            if plan.operations.is_empty() {
                continue;
            }
            let inner = Job { cancelled: job.cancelled, progress: None };
            let record = match self.apply_with(&plan, None, false, None, &inner, &|_| Ok(()), Some(&records)) {
                Ok(record) => record,
                // The ones before stay done.
                Err(e) if e.code == "cancelled" && done.is_some() => break,
                Err(e) => return Err(e),
            };
            stayed.extend(record.skipped.iter().cloned());
            made.push(record.id.clone());
            note_undo(&mut records, &record);
            match &mut done {
                Some(done) => done.operations.extend(record.operations.iter().cloned()),
                None => done = Some(record.clone()),
            }
            records.insert(0, record);
        }
        let Some(mut done) = done else {
            job.check()?;
            return Err(Error::new("nothing_to_undo", t!("None of these files are where Sorta left them")));
        };
        done.skipped = stayed;
        Ok((done, made))
    }

    /// What going back would do to a folder, for every moment there is to go back to.
    pub fn rewind(&self, root: &Path) -> Result<Rewind> {
        // Newest first. This also follows a folder that was renamed.
        let (all, folder) = self.records_for(root)?;
        let mine: Vec<&Record> = all.iter().filter(|record| record.folder() == folder && record.can_undo()).collect();
        let folder = mine.first().map(|record| record.folder().into_owned());
        let folder = match folder {
            Some(folder) => PathBuf::from(folder),
            None => root.to_owned(),
        };
        let shown = |path: &Path| match path.strip_prefix(&folder) {
            Ok(rest) => rest.to_string_lossy().replace('\\', "/"),
            Err(_) => path.to_string_lossy().into_owned(),
        };

        // Which stop each change belongs to, counted from the oldest.
        let mut stops: Vec<Stop> = Vec::new();
        let mut stop_of = vec![0; mine.len()];
        let day = |at: Timestamp| at.to_zoned(TimeZone::system()).date();
        for (i, record) in mine.iter().enumerate().rev() {
            match stops.last_mut() {
                Some(stop) if stop.arrivals && record.arrivals && day(stop.at) == day(record.created_at) => {
                    stop.ids.insert(0, record.id.clone());
                }
                _ => stops.push(Stop {
                    at: record.created_at,
                    ids: vec![record.id.clone()],
                    moved: 0,
                    mode: record.mode,
                    arrivals: record.arrivals,
                }),
            }
            stop_of[i] = stops.len() - 1;
        }

        let mut disk = Disk::default();
        let checks = Checks::new(&all);
        let mut files: Vec<Trace> = Vec::new();
        // Which file the next older change means by a path.
        let mut known: HashMap<PathBuf, usize> = HashMap::new();
        for (record, &stop) in mine.iter().zip(&stop_of) {
            // A change whose disk or folder is gone can't be looked at. Its files stay.
            let plan = self.plan_back(&checks, record, &disk);
            let base = Path::new(&record.root);
            let on_disk = |rel: &str| paths::on_disk(base, rel);
            let (mut goes, mut why): (HashSet<&str>, HashMap<&str, &str>) = Default::default();
            if let Ok(plan) = &plan {
                goes.extend(plan.operations.iter().map(|op| op.source.as_str()));
                why.extend(plan.skipped.iter().map(|skipped| (skipped.path.as_str(), skipped.reason.as_str())));
            }
            let ops: Vec<&Operation> = record
                .operations
                .iter()
                .filter(|op| op.kind != Kind::Tag && !record.is_put_back(&op.destination))
                .collect();
            let found: Vec<Option<usize>> = ops
                .iter()
                .map(|op| (op.kind != Kind::Trash).then(|| known.remove(&on_disk(&op.destination))).flatten())
                .collect();
            for (op, found) in ops.iter().zip(found) {
                let file = found.unwrap_or_else(|| {
                    let put = if op.kind == Kind::Trash { String::new() } else { shown(&on_disk(&op.destination)) };
                    files.push(Trace { put, folder: op.folder, steps: Vec::new() });
                    files.len() - 1
                });
                let goes = goes.contains(op.destination.as_str());
                let stays = (!goes).then(|| {
                    let why = why.get(op.destination.as_str()).map(|why| (*why).to_owned());
                    why.or_else(|| plan.as_ref().err().map(ToString::to_string)).unwrap_or_default()
                });
                files[file].steps.push(Step { stop, to: shown(&on_disk(&op.source)), stays });
                known.insert(on_disk(&op.source), file);
                stops[stop].moved += 1;
            }
            if let Ok(plan) = &plan {
                let moves = plan.operations.iter().map(|op| {
                    let to = on_disk(&op.destination);
                    match op.kind {
                        // With a converted picture, the new one goes as the first one comes back.
                        Kind::Trash => {
                            let made = op.converted.is_some().then(|| on_disk(&op.source));
                            (Some(PathBuf::from(&op.trashed)), made, to)
                        }
                        _ => (None, Some(on_disk(&op.source)), to),
                    }
                });
                disk.apply(moves.collect());
            }
        }

        let taken: HashSet<&str> = files.iter().map(|file| file.put.as_str()).collect();
        let mut loose = Vec::new();
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten().take(LOOSE) {
            let Ok(meta) = entry.metadata() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            if !meta.is_file() || name.starts_with('.') || taken.contains(name.as_str()) {
                continue;
            }
            // A file that was copied here can keep an old date, and one that was edited a new one.
            let time = [meta.created(), meta.modified()].into_iter().flatten().min();
            let since = time.and_then(|time| Timestamp::try_from(time).ok()).map_or(0, |time| time.as_second());
            loose.push(Loose { name, since });
        }
        loose.sort_by_cached_key(|file| file.name.to_lowercase());
        Ok(Rewind { stops, files, loose })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::Request;

    struct Setup {
        dir: tempfile::TempDir,
        root: PathBuf,
        sorta: Sorta,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("inbox");
        fs::create_dir(&root).unwrap();
        let sorta = Sorta::new(dir.path().join("data"));
        sorta.save_config(&sorta.global_config_path(), crate::config::DEFAULT).unwrap();
        Setup { dir, root, sorta }
    }

    impl Setup {
        fn write(&self, rel: &str, text: &str) {
            let path = self.root.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn sort(&self, names: &[&str]) -> Record {
            for name in names {
                self.write(name, name);
            }
            let request = Request { root: self.root.clone(), ..Request::default() };
            let plan = self.sorta.plan_sort(&request, &Job::default()).unwrap();
            let record = self.sorta.apply(&plan, None, &Job::default()).unwrap();
            // Clocks of disks only count in steps of some milliseconds.
            std::thread::sleep(std::time::Duration::from_millis(30));
            record
        }

        /// Moves chosen by hand, which can move a file that was sorted again.
        fn rename(&self, moves: &[(&str, &str)]) {
            let moves = moves.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect();
            let request = Request { root: self.root.clone(), ..Request::default() };
            let plan = self.sorta.plan_moves(&request, &moves, &Job::default()).unwrap();
            self.sorta.apply(&plan, None, &Job::default()).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(30));
        }

        fn has(&self, rel: &str) -> bool {
            self.root.join(rel).exists()
        }

        fn look(&self) -> Rewind {
            self.sorta.rewind(&self.root).unwrap()
        }

        /// Goes back, and returns the undos in the order they happened.
        fn back(&self, stop: usize) -> Vec<String> {
            self.sorta.go_back(&self.look().changes_since(stop), &Job::default()).unwrap().1
        }

        fn forward(&self, undos: &[String]) {
            self.sorta.go_forward(undos, &Job::default()).unwrap();
        }
    }

    fn then(rewind: &Rewind, stop: usize) -> Vec<(String, String)> {
        let mut all: Vec<_> = rewind
            .files
            .iter()
            .filter_map(|file| match file.at(stop) {
                Then::Untouched => None,
                Then::Back(to) => Some((file.put.clone(), to.to_owned())),
                Then::Stays { was, why } => Some((file.put.clone(), format!("{was}: {why}"))),
            })
            .collect();
        all.sort();
        all
    }

    fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect()
    }

    #[test]
    fn a_file_that_moved_twice_goes_back_one_step_at_a_time() {
        let t = setup();
        t.sort(&["bill.pdf"]);
        t.rename(&[("Documents/bill.pdf", "Documents/paid.pdf")]);
        t.sort(&["photo.jpg"]);
        let past = t.look();
        assert_eq!(past.stops.len(), 3);
        assert!(then(&past, 3).is_empty());
        assert_eq!(then(&past, 2), pairs(&[("Images/photo.jpg", "photo.jpg")]));
        let one = [("Documents/paid.pdf", "Documents/bill.pdf"), ("Images/photo.jpg", "photo.jpg")];
        assert_eq!(then(&past, 1), pairs(&one));
        let both = [("Documents/paid.pdf", "bill.pdf"), ("Images/photo.jpg", "photo.jpg")];
        assert_eq!(then(&past, 0), pairs(&both));
        // Looking moves nothing.
        assert!(t.has("Documents/paid.pdf") && t.has("Images/photo.jpg"));

        let undos = t.back(0);
        assert!(t.has("bill.pdf") && t.has("photo.jpg"));
        assert!(t.look().stops.is_empty());
        t.forward(&undos);
        assert!(t.has("Documents/paid.pdf") && t.has("Images/photo.jpg"));
        assert_eq!(then(&t.look(), 0), pairs(&both));
        // And back once more.
        t.back(1);
        assert!(t.has("Documents/bill.pdf") && t.has("photo.jpg"));
        assert_eq!(t.look().stops.len(), 1);
    }

    #[test]
    fn what_cannot_go_back_says_why_before_anything_moves() {
        let t = setup();
        t.sort(&["a.pdf", "b.pdf", "c.pdf", "d.pdf"]);
        t.rename(&[("Documents/a.pdf", "Documents/a2.pdf"), ("Documents/b.pdf", "Documents/b2.pdf")]);
        // Deleted, moved away by hand, and its old name taken.
        fs::remove_file(t.root.join("Documents/a2.pdf")).unwrap();
        fs::rename(t.root.join("Documents/c.pdf"), t.dir.path().join("c.pdf")).unwrap();
        t.write("d.pdf", "another");
        t.write("new.txt", "new");
        let past = t.look();
        let seen = then(&past, 0);
        let gone = "it is no longer there";
        assert_eq!(
            seen,
            pairs(&[
                ("Documents/a2.pdf", &format!("a.pdf: {gone}")),
                ("Documents/b2.pdf", "b.pdf"),
                ("Documents/c.pdf", &format!("c.pdf: {gone}")),
                ("Documents/d.pdf", "d.pdf: another file now has its old name"),
            ])
        );
        assert_eq!(past.counts(0), (1, 3));
        assert_eq!(past.loose.iter().map(|file| &file.name[..]).collect::<Vec<_>>(), ["d.pdf", "new.txt"]);
        t.back(0);
        assert!(t.has("b.pdf") && t.has("Documents/d.pdf") && !t.has("a.pdf") && !t.has("c.pdf"));
        assert_eq!(fs::read_to_string(t.root.join("d.pdf")).unwrap(), "another");
    }

    #[test]
    fn a_name_that_was_used_again_is_followed_in_the_right_order() {
        let t = setup();
        t.sort(&["bill.pdf"]);
        t.rename(&[("Documents/bill.pdf", "Documents/old.pdf")]);
        t.sort(&["bill.pdf"]);
        let past = t.look();
        // The newer one has the name until it is back at the top, and then the older one can't be there.
        assert_eq!(past.counts(1), (2, 0));
        let at_start = then(&past, 0);
        assert_eq!(past.counts(0), (1, 1), "{at_start:?}");
        t.back(0);
        assert!(t.has("bill.pdf") && t.has("Documents/bill.pdf"));
    }

    #[test]
    fn folders_tags_and_new_folders_go_back_as_undo_does_it() {
        let t = setup();
        t.sort(&["a.pdf"]);
        // The folder it went into gets another name by hand.
        fs::rename(t.root.join("Documents"), t.root.join("Papers")).unwrap();
        let past = t.look();
        // As undo does, this says that it isn't there, and leaves it.
        assert_eq!(past.counts(0), (0, 1));
        fs::rename(t.root.join("Papers"), t.root.join("Documents")).unwrap();
        assert_eq!(t.look().counts(0), (1, 0));
    }

    #[test]
    #[ignore = "takes a while, to see how long looking takes"]
    fn looking_back_over_many_files_is_quick() {
        let t = setup();
        let names: Vec<String> = (0..10_000).map(|i| format!("file {i}.pdf")).collect();
        t.sort(&names.iter().map(String::as_str).collect::<Vec<_>>());
        for i in 0..1000 {
            t.sort(&[&format!("later {i}.jpg")]);
        }
        let start = std::time::Instant::now();
        let past = t.look();
        println!("{:?} for {} files and {} stops", start.elapsed(), past.files.len(), past.stops.len());
        let start = std::time::Instant::now();
        assert_eq!(past.counts(0), (11_000, 0));
        println!("{:?} to count", start.elapsed());
    }

    #[test]
    fn files_that_watching_sorted_in_a_row_are_one_stop() {
        let t = setup();
        for name in ["a.pdf", "b.pdf", "c.pdf"] {
            t.write(name, name);
            let request = Request { root: t.root.clone(), ..Request::default() };
            let plan = t.sorta.plan_sort(&request, &Job::default()).unwrap();
            t.sorta.apply_arrivals(&plan, &Job::default()).unwrap();
        }
        let past = t.look();
        assert_eq!((past.stops.len(), past.stops[0].moved, past.stops[0].ids.len()), (1, 3, 3));
    }

    #[test]
    fn a_new_folder_under_the_name_of_a_moved_one_stays() {
        let t = setup();
        let rules = "rules:\n  - {folder: Old, fit: folders, keywords: [trip]}";
        t.sorta.save_config(&t.sorta.global_config_path(), rules).unwrap();
        t.write("trip/a.txt", "a");
        let request = Request { root: t.root.clone(), ..Request::default() };
        let plan = t.sorta.plan_sort(&request, &Job::default()).unwrap();
        let record = t.sorta.apply(&plan, None, &Job::default()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        fs::remove_dir_all(t.root.join("Old/trip")).unwrap();
        t.write("Old/trip/other.txt", "someone else's");
        let undo = t.sorta.undo_plan(&record.id).unwrap();
        assert!(undo.operations.is_empty(), "{:?}", undo.operations);
    }

    #[test]
    fn what_moved_inside_a_folder_goes_along_with_it() {
        let mut disk = Disk::default();
        let path = |text: &str| Some(PathBuf::from(text));
        disk.apply(vec![(None, path("/r/a/new"), PathBuf::from("/r/a/old"))]);
        disk.apply(vec![(None, path("/r/a"), PathBuf::from("/r/b"))]);
        assert_eq!(disk.real(Path::new("/r/b/old")), path("/r/a/new"));
        assert_eq!(disk.real(Path::new("/r/b/new")), None);
        assert_eq!(disk.real(Path::new("/r/a/old")), None);
    }
}
