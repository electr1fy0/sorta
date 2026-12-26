//! The ⌘K bar: type what to do, see the files, press Return. It happens once, and no rule is saved.
//!
//! It works on every folder of the sidebar, unless the words name the ones to look in. Over the window and from any
//! other app it is the same bar.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{TextEdit, Tx};
use sorta_core::{Job, Kind as Change, Operation, Plan, t};
use sorta_words::{Planned, Spots, Understood, as_sentence, longer_name, name_of, plan_once, roots, understand};

use crate::builder::RuleEditor;
use crate::finished::{Finished, Stayed};
use crate::lesson::Task;
use crate::parts::Picked;
use crate::rows::count_items;
use crate::state::{App, Page};
use sorta_words::sentence::What;

#[derive(Default)]
pub struct Jump {
    pub open: bool,
    /// It has a window of its own, and Sorta's may be closed.
    pub window: bool,
    pub query: TextEdit,
    pub read: Understood,
    /// The folders that the words are about: the ones they name, or every folder of the sidebar.
    pub roots: Vec<PathBuf>,
    pub spots: Spots,
    /// The folders that a name in the words can mean.
    pub folders: Vec<String>,
    /// The part of the words that is being changed.
    pub picked_part: Picked,
    /// What would happen, one for each folder that could be looked at.
    pub plans: Vec<Plan>,
    /// The bar's own window waits for the files to arrive.
    sent: bool,
    /// What they did, and the changes that Undo takes back. It is all the window shows then.
    pub done: Option<(String, Vec<String>)>,
    /// What to say once the files that were sent off are all in one place.
    moved: Option<String>,
    /// Why there is nothing to show.
    pub stuck: Option<String>,
    /// Files that were left out, and extra copies that were taken in, which are left out until then.
    unticked: HashSet<(usize, String)>,
    ticked: HashSet<(usize, String)>,
    /// The plan for what was last typed is still on its way.
    pub working: bool,
    /// Return was pressed, so what is in the way is said even while a word may not be finished.
    asked: bool,
    /// Stops the work on `plan` when something else was typed.
    search: Arc<AtomicBool>,
}

/// The files of one folder that go to one place, as the list shows them.
pub struct Group<'a> {
    /// The number of the plan that they are in.
    pub plan: usize,
    /// Where they go, or nothing for files that are only renamed or found.
    pub to: String,
    pub ops: Vec<&'a Operation>,
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn last(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// A name that means this folder and no other of these, as words find them: however it is written.
pub(crate) fn only_name(roots: &[PathBuf], folder: &Path) -> String {
    let only = |called: fn(&Path) -> String| {
        let name = called(folder).to_lowercase();
        let same = roots.iter().filter(|root| called(root).to_lowercase() == name).count();
        (same < 2).then(|| called(folder))
    };
    only(name_of).or_else(|| only(longer_name)).unwrap_or_else(|| folder.to_string_lossy().into_owned())
}

/// The folder that a file only gets a copy in, while it stays where it is.
fn only_copy(op: &Operation) -> Option<&str> {
    (op.kind == Change::Move && op.destination == op.source && !op.copy.is_empty()).then(|| parent(&op.copy))
}

/// Where a change takes a file, in the words of the folder it is in.
fn goes_to(root: &Path, op: &Operation) -> String {
    // A folder inside says so, because `Documents` alone reads like the one in the home folder.
    let folder = |path: &str| match path {
        "" => name_of(root),
        _ if path.starts_with('~') || Path::new(path).is_absolute() => sorta_core::shown(path),
        _ => format!("{}/{path}", name_of(root)),
    };
    match op.kind {
        Change::Trash if !op.zip.is_empty() => folder(&op.zip),
        Change::Trash => t!("Trash").to_owned(),
        Change::Tag => crate::rule::tag_words(&op.tags, &op.untag),
        _ => match only_copy(op) {
            Some(copy) => format!("{} {}", t!("Copy to"), folder(copy)),
            None if parent(&op.destination) == parent(&op.source) => String::new(),
            None => folder(parent(&op.destination)),
        },
    }
}

/// What else happens to a file than the heading above it says, such as the new name it gets.
pub fn also(op: &Operation) -> Option<String> {
    let mut also = Vec::new();
    if op.kind != Change::Trash {
        let name = last(&op.destination);
        if name != last(&op.source) {
            also.push(format!("\u{2192} {name}"));
        }
        if only_copy(op).is_none() && !op.copy.is_empty() {
            also.push(format!("{} {}", t!("Copy to"), sorta_core::shown(parent(&op.copy))));
        }
        if op.kind != Change::Tag && !op.tags.is_empty() {
            also.push(t!("Tag {tags}", tags = op.tags.join(", ")));
        }
        if op.kind != Change::Tag && !op.untag.is_empty() {
            also.push(t!("Remove tag {tags}", tags = op.untag.join(", ")));
        }
    }
    (!also.is_empty()).then(|| also.join(", "))
}

impl Jump {
    /// The list, one group for each folder and place.
    pub fn groups(&self) -> Vec<Group<'_>> {
        let mut groups: Vec<Group> = Vec::new();
        for (at, plan) in self.plans.iter().enumerate() {
            let first = groups.len();
            for op in &plan.operations {
                let to = if self.read.finds { String::new() } else { goes_to(Path::new(&plan.root), op) };
                match groups[first..].iter_mut().find(|group| group.to == to) {
                    Some(group) => group.ops.push(op),
                    None => groups.push(Group { plan: at, to, ops: vec![op] }),
                }
            }
            if groups.len() == first && !plan.skipped.is_empty() && !self.read.finds {
                groups.push(Group { plan: at, to: String::new(), ops: Vec::new() });
            }
        }
        groups
    }

    /// Whether a file of the `at`th plan stays.
    pub fn is_out(&self, at: usize, op: &Operation) -> bool {
        let file = (at, op.set(false).to_owned());
        if op.optional { !self.ticked.contains(&file) } else { self.unticked.contains(&file) }
    }

    fn operations(&self) -> impl Iterator<Item = (usize, &Operation)> {
        self.plans.iter().enumerate().flat_map(|(at, plan)| plan.operations.iter().map(move |op| (at, op)))
    }

    /// The changes that Return would make.
    fn changes(&self) -> impl Iterator<Item = &Operation> {
        let all = self.operations().filter(|_| !self.read.finds);
        all.filter(|(at, op)| !self.is_out(*at, op)).map(|(_, op)| op)
    }

    /// How many files the words found, while they don't say what to do with them.
    pub fn found(&self) -> Option<usize> {
        Some(self.operations().count()).filter(|count| *count > 0 && self.read.finds)
    }

    pub fn ready(&self) -> usize {
        self.changes().count()
    }

    /// What Return does, once there is something for it to do.
    pub fn label(&self) -> Option<String> {
        let kind = self.changes().next()?.kind;
        let folders = self.changes().filter(|op| op.folder).count();
        let count = count_items(self.ready() - folders, folders);
        // The button says where to, when it is one place.
        let place = self.one_place();
        let copies = self.changes().all(|op| only_copy(op).is_some());
        Some(match kind {
            Change::Move if copies => match place {
                Some(folder) => t!("Copy {files} to {folder}", files = count, folder = folder),
                None => t!("Copy {files}", files = count),
            },
            Change::Move if place.is_some() => {
                t!("Move {files} to {folder}", files = count, folder = place.unwrap_or_default())
            }
            Change::Tag => t!("Tag {files}", files = count),
            Change::Trash if self.changes().all(|op| !op.zip.is_empty()) => {
                t!("Compress {files}", files = count)
            }
            Change::Trash => t!("Move {files} to Trash", files = count),
            Change::Rename => t!("Rename {files}", files = count),
            _ => t!("Move {files}", files = count),
        })
    }

    /// The folder that all the changes take their files to, if it is one.
    fn one_place(&self) -> Option<String> {
        let mut places = self.changes().map(|op| only_copy(op).unwrap_or_else(|| parent(&op.destination)));
        let first = places.next()?;
        (!first.is_empty() && places.all(|place| place == first)).then(|| sorta_core::shown(first))
    }

    /// The only folder with files in the list, which is where a rule for them would go.
    pub fn one_folder(&self) -> Option<&Path> {
        if let [root] = self.roots.as_slice() {
            return Some(root);
        }
        let mut with = self.plans.iter().filter(|plan| !plan.operations.is_empty());
        let (only, None) = (with.next()?, with.next()) else { return None };
        Some(Path::new(&only.root))
    }

    /// The folder that a rule with these words would be for. Rules belong to the folders of the sidebar.
    pub fn rule_folder(&self) -> Option<&Path> {
        // A rule can't leave out a folder that is inside its own, as the words may ask.
        let folder = self.one_folder().filter(|_| self.read.left.is_empty())?;
        let real = |path: &Path| dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let own = real(folder);
        let mut saved = self.spots.all.iter().filter(|spot| spot.inside.is_none());
        saved.find(|spot| real(&spot.path) == own).map(|spot| spot.path.as_path())
    }

    /// The folders that it looks in, in a few words.
    pub fn place(&self) -> String {
        match self.roots.as_slice() {
            roots if roots.len() < 4 && !self.read.places.is_empty() || roots.len() == 1 => {
                roots.iter().map(|root| name_of(root)).collect::<Vec<_>>().join(", ")
            }
            _ => t!("All folders").to_owned(),
        }
    }
}

impl App {
    /// Whether the bar has somewhere to work, and nothing in the way.
    pub fn can_jump(&self) -> bool {
        let busy = self.is_applying() || self.is_building() || self.look.is_some();
        // What is shown there is the past.
        let busy = busy || self.looking_back().is_some();
        let setting_up = matches!(self.page, Page::Setup(_)) || self.lesson.is_some();
        !busy && !setting_up && !self.bar_roots().is_empty()
    }

    /// Opens the bar, or closes it.
    pub fn toggle_jump(&mut self, tx: &mut Tx) {
        if self.jump.open {
            self.close_jump();
        } else if self.can_jump() {
            self.open_jump();
            tx.focus("jump-field", true);
        }
    }

    pub fn open_jump(&mut self) {
        self.folder.menu = None;
        self.icon_picker = None;
        self.close_bar_window();
        let roots = self.bar_roots();
        // What is open is what is meant, most of the time. It is written there, so it can be seen and taken away.
        let here = roots.iter().filter(|_| self.page == Page::Folder).find(|root| **root == self.folder.path);
        let starts = here.map(|here| {
            // The words go on after it.
            t!("In {folder}, ", folder = only_name(&roots, here))
        });
        self.open_jump_in(roots);
        if let Some(starts) = starts {
            self.jump.query = TextEdit::new(starts);
            self.jump_typed();
        }
    }

    /// Where the bar looks: the folders of the sidebar, and one that is only open.
    fn bar_roots(&self) -> Vec<PathBuf> {
        let mut roots = self.saved_roots();
        let open = &self.folder.path;
        if self.page == Page::Folder && open.is_dir() && !roots.contains(open) {
            roots.push(open.clone());
        }
        roots
    }

    /// The folders of the sidebar that are there now.
    pub fn saved_roots(&self) -> Vec<PathBuf> {
        let there = self.settings.folders.iter().map(|folder| folder.path.clone()).filter(|path| path.is_dir());
        roots(there).into_iter().map(|(path, _)| path).collect()
    }

    fn open_jump_in(&mut self, roots: Vec<PathBuf>) {
        let (spots, folders) = Spots::look(&self.sorta, &roots);
        self.jump = Jump { open: true, roots, spots, folders, ..Jump::default() };
    }

    /// Gets the bar ready for a window of its own, unless there is no folder to work in yet.
    pub fn open_jump_window(&mut self) -> bool {
        let setting_up = matches!(self.page, Page::Setup(_)) || self.lesson.is_some();
        let roots = self.saved_roots();
        if setting_up || roots.is_empty() {
            return false;
        }
        self.close_jump();
        self.open_jump_in(roots);
        self.jump.window = true;
        true
    }

    pub fn close_jump(&mut self) {
        self.jump.search.store(true, Ordering::Relaxed);
        self.jump = Jump::default();
    }

    /// Something was typed in the bar.
    pub fn jump_typed(&mut self) {
        let read = understand(&self.jump.query.text, &self.jump.spots, &self.jump.folders);
        self.jump_understood(read);
    }

    /// Finds what the words would do. Nothing moves.
    pub fn jump_understood(&mut self, read: Understood) {
        let jump = &mut self.jump;
        jump.search.store(true, Ordering::Relaxed);
        jump.search = Arc::default();
        jump.picked_part.part = None;
        (jump.stuck, jump.working, jump.sent, jump.done) = (None, false, false, None);
        jump.plans.clear();
        (jump.unticked, jump.ticked) = Default::default();
        jump.read = read;
        jump.roots = jump.spots.paths(&jump.read.places);
        jump.asked = false;
        // A command only runs for a rule that someone saved with it.
        let Some(rule) = jump.read.rule.clone().filter(|rule| rule.also.run.is_none()) else { return self.fit_bar() };
        jump.working = true;
        let (roots, search) = (jump.roots.clone(), jump.search.clone());
        let saved = [jump.spots.paths(&[]), jump.read.left.clone()].concat();
        self.run(move |sorta, link| {
            let job = Job { cancelled: Some(&search), progress: None };
            let Ok(Planned { plans, failed }) = plan_once(sorta, &rule, &roots, &saved, false, &job) else { return };
            let stuck = failed.last().map(|(_, e)| as_sentence(e));
            link.send(move |app| {
                // Something else may have been typed since.
                if app.jump.open && Arc::ptr_eq(&app.jump.search, &search) {
                    app.jump.working = false;
                    // One folder that can't be read doesn't keep the others from being sorted.
                    app.jump.stuck = stuck.filter(|_| plans.is_empty());
                    app.jump.plans = plans;
                    app.fit_bar();
                }
            });
        });
    }

    /// Leaves a file out, or takes it in again, with what belongs to it.
    pub fn jump_tick(&mut self, at: usize, file: &str) {
        let jump = &mut self.jump;
        let mut operations = jump.plans.get(at).into_iter().flat_map(|plan| &plan.operations);
        let Some(op) = operations.find(|op| op.source == file) else { return };
        let (set, optional) = ((at, op.set(false).to_owned()), op.optional);
        let notes = if optional { &mut jump.ticked } else { &mut jump.unticked };
        if !notes.remove(&set) {
            notes.insert(set);
        }
    }

    /// Return: does what the list shows. Until the list is there, it does nothing.
    pub fn jump_go(&mut self) {
        if self.jump.done.is_some() {
            self.close_bar_window();
            return;
        }
        if self.is_applying() || self.jump.sent || self.jump.ready() == 0 {
            self.jump.asked = true;
            return;
        }
        let jump = &self.jump;
        let changes = jump.plans.iter().enumerate().filter_map(|(at, plan)| {
            let kept = plan.operations.iter().filter(|op| !jump.is_out(at, op));
            let ids: HashSet<String> = kept.map(|op| op.id.clone()).collect();
            (!ids.is_empty()).then(|| (plan.clone(), ids))
        });
        let changes: Vec<_> = changes.collect();
        self.did(Task::Rule);
        if self.jump.window {
            // The window stays, to say what happened and offer Undo.
            self.jump.sent = true;
            let moves = self.jump.changes().all(|op| op.kind == Change::Move && only_copy(op).is_none());
            let folders = self.jump.changes().filter(|op| op.folder).count();
            let count = count_items(self.jump.ready() - folders, folders);
            let place = self.jump.one_place().filter(|_| moves);
            self.jump.moved = place.map(|folder| t!("Moved {files} to {folder}", files = count, folder = folder));
            // The window of Sorta may be looking at how a folder was, which this changes.
            self.stop_looking_back();
            self.apply_many(changes);
            return;
        }
        if self.page == Page::Welcome {
            // Nothing is on screen yet, so it shows where this happens.
            match self.jump.rule_folder().map(Path::to_path_buf).filter(|_| changes.len() == 1) {
                Some(folder) => self.open_folder(folder),
                None if self.has_all() => self.open_all(),
                None => {}
            }
        }
        let real = dunce::canonicalize(&self.folder.path).unwrap_or_else(|_| self.folder.path.clone());
        self.close_jump();
        match changes.as_slice() {
            // The files of the folder on screen are seen moving.
            [(plan, ids)] if self.page == Page::Folder && Path::new(&plan.root) == real => {
                let left_out = plan.operations.iter().filter(|op| !ids.contains(&op.id)).map(|op| op.source.clone());
                self.apply_plan(plan.clone(), left_out.collect());
            }
            _ => {
                self.typed_sort = true;
                self.apply_many(changes);
            }
        }
    }

    /// The files that the bar's own window sent off have arrived, or stayed.
    pub fn jump_finished(&mut self, done: Option<&Finished>, note: Option<&str>) {
        if !self.jump.sent {
            return;
        }
        self.jump.sent = false;
        match done {
            Some(done) => {
                let stayed = done.stayed.as_ref().map(Stayed::sentence);
                let words = [
                    Some(
                        self.jump.moved.take().filter(|_| done.stayed.is_none()).unwrap_or_else(|| done.title.clone()),
                    ),
                    stayed,
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(". ");
                self.jump.done = Some((words, done.undo.clone()));
            }
            None => self.jump.stuck = note.map(str::to_owned),
        }
        self.fit_bar();
    }

    /// Takes back what the bar's own window did.
    pub fn jump_undo(&mut self) {
        let Some((_, changes)) = self.jump.done.clone() else { return };
        self.close_bar_window();
        self.undo_changes(changes);
        // Where the files were can be seen there.
        crate::tray::show();
    }

    /// Opens the typed words as a rule, to be looked at and saved there.
    pub fn jump_keep(&mut self) {
        let Some(rule) = self.jump.read.rule.clone().filter(|_| !self.jump.read.finds) else { return };
        let Some(root) = self.jump.rule_folder().map(Path::to_path_buf) else { return };
        let outside = self.close_bar_window();
        self.close_jump();
        self.open_folder(root);
        if outside {
            crate::tray::show();
        }
        self.build_rule(RuleEditor::of(&rule));
    }

    /// Why Return does nothing, if that is worth saying.
    pub fn jump_note(&self) -> Option<String> {
        let jump = &self.jump;
        // Nothing but where to look has been said.
        let no_parts = jump.read.parts.iter().all(|part| matches!(part.what, What::Places(..)));
        let unsaid = jump.read.why_not.is_none() || jump.read.typing && !jump.asked;
        if no_parts && unsaid && jump.operations().next().is_none() && jump.stuck.is_none() {
            return Some(t!("Say which files and where they go. You see them before anything moves.").to_owned());
        }
        let nothing = !jump.plans.is_empty()
            && jump.operations().next().is_none()
            && (jump.read.finds || jump.plans.iter().all(|plan| plan.skipped.is_empty()));
        let in_the_way = jump.read.why_not.clone().filter(|_| jump.asked || !jump.read.typing);
        jump.stuck
            .clone()
            .or(in_the_way)
            .or_else(|| nothing.then(|| t!("Nothing in {folder} fits.", folder = jump.place())))
            .or_else(|| jump.found().map(|_| t!("Say where they go, such as \u{201c}to Work\u{201d}.").to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_on_screen_is_named_so_that_no_other_is_meant() {
        let paths = ["/a/Old/Work", "/b/New/work", "/c/New/Work", "/d/Inbox"].map(PathBuf::from);
        assert_eq!(only_name(&paths, &paths[0]), "Old/Work");
        assert_eq!(only_name(&paths, &paths[2]), "/c/New/Work");
        assert_eq!(only_name(&paths, &paths[3]), "Inbox");
    }
}
