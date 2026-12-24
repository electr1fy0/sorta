//! The ⌘K bar: type what to do, see the files, press Return. It happens once, and no rule is saved.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{TextEdit, Tx};
use sorta_core::config::Rule;
use sorta_core::{Job, Kind as Change, Operation, Plan, Request, Rules, own, t};

use crate::all;
use crate::builder::RuleEditor;
use crate::finished::{Finished, Stayed};
use crate::lesson::Task;
use crate::rows::count_items;
use crate::sentence;
use crate::state::{App, Page, sentence as sentence_of};
use crate::typed::folders_of;

/// What the typed words say.
#[derive(Debug, Clone, Default)]
pub struct Understood {
    /// The words that mean something, which light up.
    pub known: Vec<Range<usize>>,
    /// Only once every word is understood and they say which files and what happens to them. Anything less could
    /// move files that nobody meant.
    pub rule: Option<Rule>,
    /// The words say which files and nothing about them yet, so `rule` only finds them.
    pub finds: bool,
    /// What is still in the way.
    pub why_not: Option<String>,
    /// Only the word at the end isn't understood, which may not be finished yet.
    pub typing: bool,
}

/// A folder that nobody has, so that no file counts as being there already.
const NOWHERE: &str = "Sorta \u{2063}found";

/// Reads what was typed. The sentences are the rule builder's, so there is one way to read them.
fn understand(text: &str, root: &Path, folders: &[String]) -> Understood {
    let mut reading = sentence::read(text);
    reading.spell(folders);
    // The word that is still being typed isn't a mistake yet.
    let lost = reading.unknown.iter().find(|range| range.end < text.len()).or_else(|| reading.unknown.first());
    let typing = lost.is_some_and(|range| range.end == text.len());
    let why_not = lost.map(|range| {
        t!("Sorta doesn't understand \u{201c}{words}\u{201d}", words = text.get(range.clone()).unwrap_or_default())
    });
    let mut read = Understood { known: reading.lit.clone(), rule: None, finds: false, why_not, typing };
    if !reading.unknown.is_empty() {
        return read;
    }
    let mut editor = RuleEditor::of_said(&reading.said);
    editor.root = root.to_path_buf();
    read.finds = reading.asks() && !reading.said.acts();
    if read.finds {
        // A rule has to say where files go. Nothing goes there: Return and the button stay off.
        editor.folder = TextEdit::new(NOWHERE);
    }
    let rule = match editor.refused() {
        Some(why) => Err(why),
        None if !reading.asks() => Err(t!("say which files it is for").to_owned()),
        None if !read.finds && !reading.said.acts() => Err(t!("add what happens to these files").to_owned()),
        None => editor.rule(false).map_err(|e| sentence_of(&e)),
    };
    match rule {
        Ok(rule) => read.rule = Some(rule),
        Err(why) => read.why_not = Some(why),
    }
    read
}

#[derive(Default)]
pub struct Jump {
    pub open: bool,
    /// It has a window of its own, and Sorta's may be closed.
    pub window: bool,
    pub query: TextEdit,
    pub read: Understood,
    /// The folders that it works on: the open one, or every folder of the sidebar.
    pub roots: Vec<PathBuf>,
    /// The folders that a name in the words can mean.
    folders: Vec<String>,
    /// What would happen, one for each folder that could be looked at.
    pub plans: Vec<Plan>,
    /// The bar's own window waits for the files to arrive.
    sent: bool,
    /// What they did, and the changes that Undo takes back. It is all the window shows then.
    pub done: Option<(String, Vec<String>)>,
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

impl Jump {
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
        Some(match kind {
            Change::Tag => t!("Tag {files}", files = count),
            Change::Trash => t!("Move {files} to Trash", files = count),
            Change::Rename => t!("Rename {files}", files = count),
            _ => t!("Move {files}", files = count),
        })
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
}

impl App {
    /// Whether the bar has somewhere to work: a folder that was opened, and nothing in the way.
    pub fn can_jump(&self) -> bool {
        let busy = self.is_applying() || self.is_building() || self.look.is_some();
        // What is shown there is the past.
        let busy = busy || self.looking_back().is_some();
        let setting_up = matches!(self.page, Page::Setup(_) | Page::Welcome) || self.lesson.is_some();
        let somewhere = self.folder.path.is_dir() || self.page == Page::All;
        !busy && !setting_up && somewhere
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
        let roots = match self.page {
            Page::All => self.saved_roots(),
            _ => vec![self.folder.path.clone()],
        };
        self.open_jump_in(roots);
    }

    /// The folders of the sidebar that are there now.
    fn saved_roots(&self) -> Vec<PathBuf> {
        let there = self.settings.folders.iter().map(|folder| folder.path.clone()).filter(|path| path.is_dir());
        all::roots(there).into_iter().map(|(path, _)| path).collect()
    }

    fn open_jump_in(&mut self, roots: Vec<PathBuf>) {
        let mut used = Vec::new();
        for root in &roots {
            let document = self.sorta.config(Some(root), &Rules::Automatic).ok();
            let rules = document.iter().flat_map(|document| &document.config.rules);
            used.push((root, rules.map(|rule| rule.folder.clone()).collect::<Vec<_>>()));
        }
        let mut folders: Vec<String> =
            used.into_iter().flat_map(|(root, rules)| folders_of(root, rules.into_iter())).collect();
        folders.sort();
        folders.dedup();
        self.jump = Jump { open: true, roots, folders, ..Jump::default() };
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
        let read = {
            let root = self.jump.roots.first().cloned().unwrap_or_default();
            understand(&self.jump.query.text, &root, &self.jump.folders)
        };
        self.jump_understood(read);
    }

    /// Finds what the words would do. Nothing moves.
    pub fn jump_understood(&mut self, read: Understood) {
        let jump = &mut self.jump;
        jump.search.store(true, Ordering::Relaxed);
        jump.search = Arc::default();
        (jump.stuck, jump.working, jump.sent, jump.done) = (None, false, false, None);
        jump.plans.clear();
        (jump.unticked, jump.ticked) = Default::default();
        jump.read = read;
        jump.asked = false;
        // A command only runs for a rule that someone saved with it.
        let Some(rule) = jump.read.rule.clone().filter(|rule| rule.also.run.is_none()) else { return self.fit_bar() };
        jump.working = true;
        let (roots, search) = (jump.roots.clone(), jump.search.clone());
        self.run(move |sorta, link| {
            let job = Job { cancelled: Some(&search), progress: None };
            let real = all::roots(roots.into_iter());
            let names: Vec<String> = real.iter().map(|(_, root)| root.clone()).collect();
            let (mut plans, mut stuck) = (Vec::new(), None);
            for (at, (root, _)) in real.iter().enumerate() {
                let request = Request { root: root.clone(), ..Request::default() };
                let result = sorta
                    .config(Some(root), &Rules::Automatic)
                    .and_then(|document| sorta.plan_once(&request, &rule, &document.config, &job));
                match result {
                    Ok(mut plan) => {
                        // A folder inside another one keeps its files to itself.
                        own(&names, at, &mut plan);
                        plans.push(plan);
                    }
                    Err(e) if e.code == "cancelled" => return,
                    Err(e) => stuck = Some(sentence_of(&e)),
                }
            }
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
            // The window of Sorta may be looking at how a folder was, which this changes.
            self.stop_looking_back();
            self.apply_many(changes);
        } else if self.page == Page::All {
            self.close_jump();
            self.apply_many(changes);
        } else if let Some((plan, ids)) = changes.into_iter().next() {
            let left_out = plan.operations.iter().filter(|op| !ids.contains(&op.id)).map(|op| op.source.clone());
            let left_out = left_out.collect();
            let root = std::mem::take(&mut self.jump.roots).swap_remove(0);
            self.close_jump();
            self.open_folder(root);
            self.apply_plan(plan, left_out);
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
                let words = [Some(done.title.clone()), stayed].into_iter().flatten().collect::<Vec<_>>().join(". ");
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
        let Some(root) = self.jump.one_folder().map(Path::to_path_buf) else { return };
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
        if jump.query.text.trim().is_empty() {
            return None;
        }
        let nothing = !jump.plans.is_empty()
            && jump.operations().next().is_none()
            && (jump.read.finds || jump.plans.iter().all(|plan| plan.skipped.is_empty()));
        jump.stuck.clone().or_else(|| jump.read.why_not.clone().filter(|_| jump.asked || !jump.read.typing)).or_else(
            || {
                let name = match jump.roots.as_slice() {
                    [root] => crate::rows::file_name(&root.to_string_lossy()).to_owned(),
                    _ => t!("All folders").to_owned(),
                };
                nothing.then(|| t!("Nothing in {folder} fits.", folder = name))
            },
        )
    }
}
