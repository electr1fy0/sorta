//! Files that were dropped on Sorta: on its icon in the menu bar, the window of today's files or its own window.
//! The rules sort them at once, because dropping them there asks for that. A folder only opens, because nobody
//! can see how much is in it.

use sorta_core::{t, tn};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use sorta_core::{Job, Record, Result, Sorta, count_files};

use crate::finished::Finished;
use crate::rows::file_name;
use crate::state::{App, Work, reporter, sentence};
use crate::tray;

/// What was dropped and isn't sorted yet.
#[derive(Default)]
pub struct Drops {
    /// Each drop, and whether it was on Sorta's own window.
    waiting: VecDeque<(Vec<PathBuf>, bool)>,
    pub work: Option<Work>,
    /// What stayed of the last ones, and why.
    pub note: Option<String>,
    /// The last one was on Sorta's own window, so that says how it went.
    pub here: bool,
    /// What that window says about it, with the way back. One for each folder that the files were in.
    pub done: Vec<Finished>,
}

/// Where dropped files go: the folders in the list, and the one for files from anywhere else.
struct Places {
    folders: Vec<PathBuf>,
    inbox: Option<PathBuf>,
}

#[derive(Default)]
struct Outcome {
    records: Vec<Record>,
    /// Names of files that stayed, by the reason.
    stayed: BTreeMap<String, Vec<String>>,
    /// Files that no rule fits.
    unmatched: Vec<String>,
    problems: Vec<String>,
    /// A folder to look through.
    open: Option<PathBuf>,
}

impl App {
    /// Sorts just these files, wherever they are, and opens a folder to look through it first.
    pub fn drop_files(&mut self, paths: Vec<PathBuf>) {
        self.queue_drop(paths, false);
    }

    /// The same for Sorta's own window. Folders alone open there, also one that needs a word first.
    pub fn drop_on_window(&mut self, paths: Vec<PathBuf>) {
        match paths.first() {
            Some(folder) if paths.iter().all(|path| path.is_dir()) => self.open_folder(folder.clone()),
            _ => self.queue_drop(paths, true),
        }
    }

    fn queue_drop(&mut self, paths: Vec<PathBuf>, here: bool) {
        if paths.is_empty() {
            return;
        }
        self.drops.waiting.push_back((paths, here));
        self.sort_dropped();
    }

    /// Stops sorting what was dropped. Every file goes back.
    pub fn stop_dropped(&mut self) {
        self.drops.waiting.clear();
        if let Some(work) = &mut self.drops.work {
            work.cancel();
        }
    }

    /// One drop after the other, so that each can be undone by itself.
    pub fn sort_dropped(&mut self) {
        // While someone practices, the folders in the list are made-up ones. Real files wait.
        if self.drops.work.is_some() || self.lesson.is_some() {
            return;
        }
        let Some((paths, here)) = self.drops.waiting.pop_front() else { return };
        let (work, cancel) = Work::new(t!("Sorting {files}…", files = count_files(paths.len())));
        self.drops.work = Some(work);
        self.drops.note = None;
        self.drops.here = here;
        self.drops.done.clear();
        let places = Places {
            folders: self.settings.folders.iter().map(|folder| folder.path.clone()).collect(),
            inbox: self.settings.inbox(),
        };
        self.run(move |sorta, link| {
            let progress = reporter(link.clone(), |app| app.drops.work.as_mut());
            let job = Job { cancelled: Some(&cancel), progress: Some(&progress) };
            let outcome = sort(sorta, &paths, &places, &job);
            link.send(move |app| app.dropped(outcome));
        });
    }

    fn dropped(&mut self, outcome: Outcome) {
        self.drops.work = None;
        self.drops.note = outcome.note();
        for record in outcome.records {
            let said = self.drops.here.then(|| Finished::arrival(&record));
            let id = record.id.clone();
            self.arrived(record);
            // The window says it once, on whatever page it is.
            if let Some(said) = said {
                self.folder.finished.take_if(|done| done.undo.as_ref() == Some(&id));
                self.drops.done.push(said);
            }
        }
        if let Some(folder) = outcome.open {
            self.open_folder(folder);
            tray::show();
        }
        self.sort_dropped();
    }
}

fn sort(sorta: &Sorta, paths: &[PathBuf], places: &Places, job: &Job) -> Outcome {
    let mut outcome = Outcome::default();
    let (folders, files): (Vec<_>, Vec<_>) =
        paths.iter().partition(|path| path.symlink_metadata().is_ok_and(|found| found.is_dir()));
    for folder in &folders {
        match sorta.check_folder(folder) {
            Err(e) => outcome.problems.push(sentence(&e)),
            Ok(()) if outcome.open.is_none() => outcome.open = Some(folder.to_path_buf()),
            Ok(()) => {}
        }
    }
    let others = folders.len() - outcome.problems.len();
    if others > 1 {
        outcome.problems.push(t!("Sorta opens one folder at a time. Drop the others again.").into());
    }

    // The files of a folder in the list stay in it, and the closest one counts.
    let real = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let known: Vec<(PathBuf, &PathBuf)> = places.folders.iter().map(|folder| (real(folder), folder)).collect();
    let mut from: BTreeMap<&Path, Option<&PathBuf>> = BTreeMap::new();
    let mut groups: BTreeMap<(Option<&PathBuf>, bool), Vec<PathBuf>> = BTreeMap::new();
    for file in files {
        let folder = file.parent().unwrap_or(file);
        let near = *from.entry(folder).or_insert_with(|| {
            let folder = real(folder);
            let around = known.iter().filter(|(path, _)| folder.starts_with(path));
            around.max_by_key(|(path, _)| path.components().count()).map(|(_, listed)| *listed)
        });
        groups.entry((near.or(places.inbox.as_ref()), near.is_some())).or_default().push(file.clone());
    }
    for ((into, _), files) in groups {
        let Some(into) = into else {
            outcome.problems.push(t!("Add a folder to Sorta first, so it knows where to put these files.").into());
            continue;
        };
        if let Err(e) = outcome.sort(sorta, &files, into, job) {
            if e.code == "cancelled" {
                outcome.problems.push(t!("Stopped. The files are back where they were.").into());
                break;
            }
            outcome.problems.push(sentence(&e));
        }
    }
    outcome
}

impl Outcome {
    fn sort(&mut self, sorta: &Sorta, files: &[PathBuf], into: &Path, job: &Job) -> Result<()> {
        let name = |path: &str| file_name(path).to_owned();
        let (plan, record) = loop {
            let plan = sorta.plan_files(files, into, job)?;
            if plan.operations.is_empty() {
                break (plan, None);
            }
            match sorta.apply(&plan, None, job) {
                // Something else is moving files. It took a while to find out, and files may be elsewhere now.
                Err(e) if e.code == "busy" => {}
                result => break (plan, Some(result?)),
            }
        };
        self.unmatched.extend(plan.unmatched.iter().map(|path| name(path)));
        for skipped in plan.skipped.iter().chain(record.iter().flat_map(|record| &record.skipped)) {
            self.stayed.entry(skipped.reason.clone()).or_default().push(name(&skipped.path));
        }
        self.records.extend(record.filter(|record| !record.operations.is_empty()));
        Ok(())
    }

    /// What someone should know. Files that moved are in the list.
    fn note(&self) -> Option<String> {
        let some = |names: &[String]| match names {
            [one] => one.clone(),
            [one, other] => t!("{first} and {second}", first = one, second = other),
            [first, others @ ..] => tn!(others.len(), "{first} and {n} other", "{first} and {n} others", first = first),
            [] => String::new(),
        };
        let mut parts = self.problems.clone();
        if !self.unmatched.is_empty() {
            let names = some(&self.unmatched);
            parts.push(tn!(
                self.unmatched.len(),
                "No rule fits {names}, so it stayed.",
                "No rule fits {names}, so they stayed.",
                names = names
            ));
        }
        // The most important reasons are the most common ones, and there is no room for more.
        let mut reasons: Vec<_> = self.stayed.iter().collect();
        reasons.sort_by_key(|(_, names)| std::cmp::Reverse(names.len()));
        parts.extend(
            reasons
                .iter()
                .take(2)
                .map(|(reason, names)| t!("{names} stayed: {reason}.", names = some(names), reason = reason)),
        );
        let more: usize = reasons.iter().skip(2).map(|(_, names)| names.len()).sum();
        if more > 0 {
            parts.push(t!("{files} more stayed for other reasons.", files = count_files(more)));
        }
        (!parts.is_empty()).then(|| parts.join(" "))
    }
}

impl Drops {
    pub fn is_busy(&self) -> bool {
        self.work.is_some()
    }

    /// How far a long drop is, from 0 to 1.
    pub fn progress(&self) -> Option<f32> {
        let work = self.work.as_ref().filter(|work| work.is_slow() && work.total > 0)?;
        Some(work.completed as f32 / work.total as f32)
    }
}

impl Work {
    fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.label = t!("Stopping…").into();
    }
}
