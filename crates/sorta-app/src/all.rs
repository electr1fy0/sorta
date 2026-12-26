//! The page with all folders: what is waiting in each, moved with one press.
//!
//! Every folder keeps its own plan and goes by its own rules. A file of one is never in the plan of another, also
//! when folders are inside each other.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use sorta_core::{Job, Plan, Request, Result, Rules, Sorta, full_path, own, t};

use crate::finished::{Finished, Stayed};
use sorta_words::roots;

use crate::rows::{file_name, items, rows};
use crate::state::{App, Folder, Page, next_request, plan_in_steps, sentence};

/// One folder of the page.
pub struct Part {
    pub path: PathBuf,
    /// The same with links followed, as plans have it.
    root: String,
    /// What is ticked and what is open, as on the folder's own page.
    pub list: Folder,
    pub found: Found,
    /// The list is from before the folder is read again, so nothing is moved by it.
    stale: bool,
    /// Its lines are hidden.
    pub closed_up: bool,
}

impl Part {
    /// Whether the list is what the folder and its rules say now.
    fn is_current(&self) -> bool {
        self.found == Found::Ready && !self.stale
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Reading,
    Ready,
    /// No one has said yet how it should be sorted.
    Asks,
    /// Sorta won't or can't look at it, and why.
    Not(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AllRow {
    Head(usize),
    Line(usize, usize),
}

#[derive(Default)]
pub struct All {
    pub parts: Vec<Part>,
    // Restore the individual plans' names before resolving a new selection.
    original_names: HashMap<String, String>,
    pub rows: Vec<AllRow>,
    /// Changes whenever the list has to be drawn again.
    pub version: u64,
    /// The key of the line that has the keyboard's attention, and the file of it.
    pub current: Option<String>,
    pub current_path: Option<String>,
}

pub(crate) fn resolved(plans: &mut [Plan]) -> HashMap<String, String> {
    if plans.len() < 2 {
        return HashMap::new();
    }
    sorta_core::apart(plans);
    plans
        .iter()
        .flat_map(|plan| &plan.operations)
        .filter(|op| op.kind == sorta_core::Kind::Move)
        .map(|op| (op.id.clone(), op.destination.clone()))
        .collect()
}

impl All {
    /// The key of a line.
    pub fn key(&self, row: AllRow) -> String {
        match row {
            AllRow::Head(at) => format!("all-head:{}", self.parts[at].path.display()),
            AllRow::Line(at, i) => {
                let part = &self.parts[at];
                let key = part.list.plan.as_ref().zip(part.list.rows.get(i)).map(|(plan, row)| row.key(plan));
                format!("all:{}:{}", part.path.display(), key.unwrap_or_default())
            }
        }
    }

    /// The full path of the file that a line is about.
    pub fn file_of(&self, key: &str) -> Option<String> {
        let row = *self.rows.iter().find(|row| self.key(**row) == key)?;
        let AllRow::Line(at, i) = row else { return None };
        let part = &self.parts[at];
        let file = part.list.rows.get(i)?.file(part.list.plan.as_ref()?)?;
        Some(full_path(&part.root, file))
    }

    /// `line` has the keyboard's attention now, or lost it.
    pub fn focus(&mut self, line: &str, focused: bool) {
        if focused {
            self.current_path = self.file_of(line);
            self.current = Some(line.to_owned());
        } else if self.current.as_deref() == Some(line) {
            (self.current, self.current_path) = (None, None);
        }
        self.version += 1;
    }

    fn resolve_names(&mut self) {
        for part in &mut self.parts {
            for op in part.list.plan.iter_mut().flat_map(|plan| &mut plan.operations) {
                if let Some(name) = self.original_names.remove(&op.id) {
                    op.destination = name;
                }
            }
        }
        self.original_names.clear();
        let mut plans: Vec<_> = self
            .picked()
            .into_iter()
            .map(|(mut plan, ids)| {
                plan.operations.retain(|op| ids.contains(&op.id));
                plan
            })
            .collect();
        let mut names = resolved(&mut plans);
        for part in &mut self.parts {
            for op in part.list.plan.iter_mut().flat_map(|plan| &mut plan.operations) {
                if let Some(name) = names.remove(&op.id)
                    && name != op.destination
                {
                    self.original_names.insert(op.id.clone(), std::mem::replace(&mut op.destination, name));
                }
            }
        }
    }

    pub fn redraw(&mut self) {
        self.rows.clear();
        for (at, part) in self.parts.iter_mut().enumerate() {
            self.rows.push(AllRow::Head(at));
            let list = &mut part.list;
            list.rows = list.plan.as_ref().map(|plan| rows(plan, &list.toggled)).unwrap_or_default();
            if !part.closed_up && part.found == Found::Ready {
                self.rows.extend((0..list.rows.len()).map(|i| AllRow::Line(at, i)));
            }
        }
        self.version += 1;
    }

    /// The changes that would be made now, as a plan and what is picked of it for each folder.
    fn picked(&self) -> Vec<(Plan, HashSet<String>)> {
        let ready = self.parts.iter().filter(|part| part.is_current());
        let picked = ready.filter_map(|part| {
            let plan = part.list.plan.as_ref()?;
            let ids = plan.operations.iter().map(|op| op.id.clone()).filter(|id| !part.list.unchecked.contains(id));
            let ids: HashSet<String> = ids.collect();
            (!ids.is_empty()).then(|| (plan.clone(), ids))
        });
        picked.collect()
    }

    pub fn selected(&self) -> usize {
        let count =
            |part: &Part| part.list.plan.as_ref().map_or(0, |plan| plan.operations.len() - part.list.unchecked.len());
        self.parts.iter().filter(|part| part.is_current()).map(count).sum()
    }

    /// What the main button says.
    pub fn action(&self) -> String {
        let ticked = self.parts.iter().filter(|part| part.is_current()).flat_map(|part| {
            let operations = part.list.plan.iter().flat_map(|plan| &plan.operations);
            operations.filter(|op| !part.list.unchecked.contains(&op.id))
        });
        t!("Move {files}", files = items(ticked))
    }

    /// Whether every folder was looked at and nothing is waiting or to say about any.
    pub fn is_all_sorted(&self) -> bool {
        self.parts.iter().all(|part| part.found == Found::Ready && part.list.rows.is_empty() && !part.list.ruleless)
    }

    pub fn warnings(&self) -> Vec<String> {
        let plans = self.parts.iter().filter_map(|part| part.list.plan.as_ref());
        let mut warnings: Vec<String> = plans.flat_map(|plan| plan.warnings.clone()).collect();
        warnings.sort();
        warnings.dedup();
        warnings
    }
}

/// What became of changes to several folders.
#[derive(Default)]
pub struct Outcome {
    pub records: Vec<sorta_core::Record>,
    /// The folders that stayed as they were, and why.
    pub stayed: Vec<(String, String)>,
    pub cancelled: bool,
}

impl Outcome {
    /// Keeps what worked and notes what didn't, for one folder.
    pub fn add(&mut self, folder: &str, result: Result<sorta_core::Record>) {
        match result {
            Ok(record) => self.records.push(record),
            Err(e) if e.code == "cancelled" => self.cancelled = true,
            Err(e) => self.stayed.push((folder.to_owned(), e.to_string())),
        }
    }
}

/// Plans one folder, and reports what is there as it is read.
fn read(sorta: &Sorta, root: &Path, job: &Job, so_far: impl Fn(Plan) + Sync) -> (Found, Option<Plan>) {
    let asks = !sorta.has_own_rules(root);
    let request = Request { root: root.to_owned(), rules: Rules::Automatic, quick: true, ..Request::default() };
    let planned = plan_in_steps(sorta, request, job, |plan| {
        if !asks {
            so_far(plan);
        }
    });
    match planned {
        Ok(_) if asks => (Found::Asks, None),
        Ok(plan) => (Found::Ready, Some(plan)),
        Err(e) => {
            let why = match root.try_exists() {
                Ok(false) => t!("It was moved, renamed or deleted, or its disk isn't connected.").into(),
                _ => sentence(&e),
            };
            (Found::Not(why), None)
        }
    }
}

impl App {
    /// Whether there is a page with all folders.
    pub fn has_all(&self) -> bool {
        self.settings.folders.len() > 1 && self.lesson.is_none()
    }

    pub fn open_all(&mut self) {
        if self.is_applying() {
            return;
        }
        let was_here = self.page == Page::All;
        self.page = Page::All;
        if !was_here || self.all.parts.is_empty() {
            self.stop();
            // Nothing of the folder that was on screen is meant any more.
            self.folder = Folder { request: self.folder.request, ..Default::default() };
            self.read_all();
        }
    }

    /// Reads every folder again. What someone unticked or opened stays that way.
    pub fn read_all(&mut self) {
        if self.is_applying() {
            return;
        }
        let folders = roots(self.settings.folders.iter().map(|folder| folder.path.clone()));
        let mut old = std::mem::take(&mut self.all.parts);
        self.all.parts = folders
            .iter()
            .map(|(path, root)| {
                let mut part = match old.iter().position(|part| part.path == *path) {
                    Some(at) => old.swap_remove(at),
                    None => Part {
                        path: path.clone(),
                        root: String::new(),
                        list: Folder { path: path.clone(), ..Default::default() },
                        found: Found::Reading,
                        stale: false,
                        closed_up: false,
                    },
                };
                part.root.clone_from(root);
                part.stale = true;
                part
            })
            .collect();
        self.all.redraw();
        let request = next_request();
        self.folder.request = request;
        let cancel = self.start(t!("Looking through your folders…").to_owned());
        self.run(move |sorta, link| {
            let names: Vec<String> = folders.iter().map(|(_, root)| root.clone()).collect();
            let job = Job { cancelled: Some(&cancel), progress: None };
            for (at, (path, _)) in folders.iter().enumerate() {
                if job.cancelled.is_some_and(|cancelled| cancelled.load(std::sync::atomic::Ordering::Relaxed)) {
                    break;
                }
                let ruleless = sorta.has_no_rules(path);
                let show = |found: Found, plan: Option<Plan>| {
                    let mut plan = plan;
                    if let Some(plan) = &mut plan {
                        own(&names, at, plan);
                    }
                    let path = path.clone();
                    link.send(move |app| app.show_part(request, &path, found, plan, ruleless));
                };
                let (found, plan) = read(sorta, path, &job, |plan| show(Found::Ready, Some(plan)));
                show(found, plan);
            }
            link.send(move |app| {
                if app.folder.request == request {
                    app.folder.work = None;
                    // Cancelled ones have nothing to say.
                    for part in &mut app.all.parts {
                        if part.found == Found::Reading || part.stale {
                            part.found = Found::Not(t!("Not read yet").into());
                        }
                    }
                    app.all.redraw();
                }
            });
        });
    }

    fn show_part(&mut self, request: u64, path: &Path, found: Found, plan: Option<Plan>, ruleless: bool) {
        if self.folder.request != request {
            return;
        }
        let Some(part) = self.all.parts.iter_mut().find(|part| part.path == path) else { return };
        let list = &mut part.list;
        let left_out = plan.iter().flat_map(|plan| &plan.operations).filter(|op| list.left_out.contains(&op.source));
        list.unchecked = left_out.map(|op| op.id.clone()).collect();
        list.plan = plan;
        list.ruleless = ruleless;
        (part.found, part.stale) = (found, false);
        self.all.resolve_names();
        self.pictures.look_again();
        self.all.redraw();
    }

    /// Ticks or unticks some changes of one folder, as on its own page.
    pub fn check_part(&mut self, at: usize, operations: &[usize]) {
        let Some(part) = self.all.parts.get_mut(at) else { return };
        part.list.check(operations);
        self.all.resolve_names();
        self.all.redraw();
    }

    pub fn toggle_part(&mut self, at: usize) {
        if let Some(part) = self.all.parts.get_mut(at) {
            part.closed_up = !part.closed_up;
            self.all.redraw();
        }
    }

    pub fn toggle_part_group(&mut self, at: usize, key: &str) {
        let Some(part) = self.all.parts.get_mut(at) else { return };
        if !part.list.toggled.remove(key) {
            part.list.toggled.insert(key.to_owned());
        }
        self.all.redraw();
    }

    pub fn is_all_ready(&self) -> bool {
        // As on a folder's page, files that are settled don't wait for the rest.
        self.page == Page::All && !self.is_applying() && self.all.selected() > 0
    }

    pub fn apply_all(&mut self) {
        if self.is_all_ready() {
            self.apply_many(self.all.picked());
        }
    }

    /// Makes changes in several folders with one press, which one Undo takes back.
    pub fn apply_many(&mut self, plans: Vec<(Plan, HashSet<String>)>) {
        if self.is_applying() || plans.is_empty() {
            return;
        }
        let batch = format!("{}-{}", jiff::Timestamp::now().as_nanosecond(), std::process::id());
        self.change_many(t!("Moving…"), move |sorta, job| {
            let mut outcome = Outcome::default();
            // Apply exactly the destinations displayed for this selection.
            for (plan, ids) in &plans {
                let result = sorta.apply_in_batch(plan, ids, &batch, job);
                outcome.add(file_name(&plan.root), result);
                if outcome.cancelled {
                    break;
                }
            }
            outcome
        });
    }

    /// Says what became of changes to several folders.
    pub(crate) fn changed_many(&mut self, outcome: Outcome) {
        self.folder.work = None;
        self.folder.request = 0;
        let stayed = outcome.stayed.first().map(|(folder, why)| {
            Stayed::new(folder.clone(), outcome.stayed.len() - 1, why.trim_end_matches('.').to_owned())
        });
        let done = if outcome.records.is_empty() {
            None
        } else {
            let mut done = Finished::several(&outcome.records);
            done.stayed = stayed.or(done.stayed);
            Some(done)
        };
        let note = match (&done, outcome.stayed.first()) {
            (Some(done), Some(_)) => done.stayed.as_ref().map(Stayed::sentence),
            (None, Some((folder, why))) => {
                Some(t!("{names} stayed: {reason}.", names = folder, reason = why.trim_end_matches('.')))
            }
            (None, None) if outcome.cancelled => Some(t!("Stopped. Every file is back where it was.").to_owned()),
            _ => None,
        };
        self.history_note = note;
        let failed = done.is_none().then(|| self.history_note.clone()).flatten();
        let note = self.history_note.clone();
        self.jump_finished(done.as_ref(), note.as_deref());
        let on_list = matches!(self.page, Page::Folder | Page::All);
        // What was typed in the bar is said on whatever page that was.
        let typed = std::mem::take(&mut self.typed_sort);
        if typed && !on_list {
            self.drops.here = true;
            self.drops.done.extend(done);
            self.folder.finished = None;
        } else {
            let here = typed || self.page == Page::All || on_list && outcome.records.iter().any(|r| self.shows(r));
            self.folder.finished = done.filter(|_| here);
        }
        self.refresh();
        match self.page {
            // Nothing is read there that could clear it.
            Page::Folder | Page::All => self.folder.error = failed,
            // History has the note itself.
            Page::Rules | Page::Settings if typed => self.notice = failed,
            _ => {}
        }
        self.load_history();
    }

    /// Reads again what the page shows.
    pub fn refresh(&mut self) {
        if self.page != Page::All {
            self.preview();
        } else if self.has_all() {
            self.read_all();
        } else {
            self.page = Page::Welcome;
        }
    }
}

// Searching all folders

/// The changes of several folders as one list, with full paths, so that each says where it is.
pub fn merged(parts: &[Plan]) -> Option<Plan> {
    let mut all = parts.first()?.clone();
    (all.operations, all.skipped, all.duplicate_groups) = (Vec::new(), Vec::new(), Vec::new());
    for (at, plan) in parts.iter().enumerate() {
        let full = |rel: &str| match rel.is_empty() || sorta_core::is_elsewhere(rel) {
            true => rel.to_owned(),
            false => full_path(&plan.root, rel),
        };
        all.operations.extend(plan.operations.iter().map(|op| {
            let mut op = op.clone();
            op.id = format!("{at}:{}", op.id);
            (op.source, op.destination, op.with) = (full(&op.source), full(&op.destination), full(&op.with));
            op
        }));
        all.skipped.extend(plan.skipped.iter().map(|skipped| {
            let mut skipped = skipped.clone();
            skipped.path = full(&skipped.path);
            skipped
        }));
        // Each folder of a set has the whole set.
        for group in &plan.duplicate_groups {
            if !all.duplicate_groups.iter().any(|other| other.id == group.id) {
                all.duplicate_groups.push(group.clone());
            }
        }
        all.warnings.extend(plan.warnings.iter().cloned());
    }
    all.warnings.sort();
    all.warnings.dedup();
    all.duplicate_groups.sort_by_key(|group| std::cmp::Reverse(group.size));
    Some(all)
}

impl App {
    /// The folders that the rule builder looks through on this page, with their real paths.
    pub fn searched_folders(&self) -> Vec<(PathBuf, String)> {
        roots(self.settings.folders.iter().map(|folder| folder.path.clone()))
    }

    /// Such as "Downloads/invoice.pdf", for a full path in one of the folders.
    pub fn in_folder(&self, file: &str) -> String {
        let folders = &self.rule.folders_searched;
        let names: Vec<String> = folders.iter().map(|(_, root)| root.clone()).collect();
        let Some(at) = sorta_core::owner(&names, file) else { return sorta_core::shown(file) };
        let name = file_name(&folders[at].0.to_string_lossy()).to_owned();
        format!("{name}/{}", &file[full_path(&names[at], "").len()..])
    }

    /// Keeps the copies that are in this folder, or says nothing about which.
    pub fn keep_folder(&mut self, folder: Option<PathBuf>) {
        self.rule.keep = folder;
        self.rule.forget_picks();
        self.try_rule();
    }
}
