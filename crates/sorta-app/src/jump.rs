//! The ⌘K bar: type what to do, see the files, press Return. It happens once, and no rule is saved.

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{TextEdit, Tx};
use sorta_core::config::Rule;
use sorta_core::{Job, Kind as Change, Operation, Plan, Request, Rules, t};

use crate::builder::RuleEditor;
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
    /// The folder that it works on.
    pub root: PathBuf,
    /// The folders that a name in the words can mean.
    folders: Vec<String>,
    pub plan: Option<Plan>,
    /// Why there is nothing to show.
    pub stuck: Option<String>,
    /// Files that were left out, and extra copies that were taken in, which are left out until then.
    unticked: HashSet<String>,
    ticked: HashSet<String>,
    /// The plan for what was last typed is still on its way.
    pub working: bool,
    /// Return was pressed, so what is in the way is said even while a word may not be finished.
    asked: bool,
    /// Stops the work on `plan` when something else was typed.
    search: Arc<AtomicBool>,
}

impl Jump {
    pub fn is_out(&self, op: &Operation) -> bool {
        if op.optional { !self.ticked.contains(op.set(false)) } else { self.unticked.contains(op.set(false)) }
    }

    /// The changes that Return would make.
    fn changes(&self) -> impl Iterator<Item = &Operation> {
        let plan = self.plan.iter().filter(|_| !self.read.finds);
        plan.flat_map(|plan| &plan.operations).filter(|op| !self.is_out(op))
    }

    /// How many files the words found, while they don't say what to do with them.
    pub fn found(&self) -> Option<usize> {
        let plan = self.plan.as_ref().filter(|_| self.read.finds)?;
        Some(plan.operations.len()).filter(|count| *count > 0)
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
}

impl App {
    /// Whether the bar has somewhere to work: a folder that was opened, and nothing in the way.
    pub fn can_jump(&self) -> bool {
        let busy = self.is_applying() || self.is_building() || self.deleting.is_some() || self.look.is_some();
        let setting_up = matches!(self.page, Page::Setup(_) | Page::Welcome) || self.lesson.is_some();
        !busy && !setting_up && self.folder.path.is_dir()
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
        self.open_jump_in(self.folder.path.clone());
    }

    fn open_jump_in(&mut self, root: PathBuf) {
        let document = self.sorta.config(Some(&root), &Rules::Automatic).ok();
        let rules = document.iter().flat_map(|document| &document.config.rules);
        let folders = folders_of(&root, rules.map(|rule| rule.folder.clone()));
        self.jump = Jump { open: true, root, folders, ..Jump::default() };
    }

    /// Gets the bar ready for a window of its own, unless there is no folder to work in yet.
    pub fn open_jump_window(&mut self) -> bool {
        let setting_up = matches!(self.page, Page::Setup(_)) || self.lesson.is_some();
        let saved = self.settings.folders.iter().map(|folder| &folder.path);
        let open = std::iter::once(&self.folder.path).chain(saved).find(|path| path.is_dir()).cloned();
        let Some(folder) = open.filter(|_| !setting_up) else { return false };
        self.close_jump();
        self.open_jump_in(folder);
        self.jump.window = true;
        true
    }

    pub fn close_jump(&mut self) {
        self.jump.search.store(true, Ordering::Relaxed);
        self.jump = Jump::default();
    }

    /// Something was typed in the bar.
    pub fn jump_typed(&mut self) {
        let read = understand(&self.jump.query.text, &self.jump.root, &self.jump.folders);
        self.jump_understood(read);
    }

    /// Finds what the words would do. Nothing moves.
    pub fn jump_understood(&mut self, read: Understood) {
        let jump = &mut self.jump;
        jump.search.store(true, Ordering::Relaxed);
        jump.search = Arc::default();
        (jump.plan, jump.stuck, jump.working) = (None, None, false);
        (jump.unticked, jump.ticked) = Default::default();
        jump.read = read;
        jump.asked = false;
        // A command only runs for a rule that someone saved with it.
        let Some(rule) = jump.read.rule.clone().filter(|rule| rule.also.run.is_none()) else { return self.fit_bar() };
        jump.working = true;
        let (root, search) = (jump.root.clone(), jump.search.clone());
        self.run(move |sorta, link| {
            let job = Job { cancelled: Some(&search), progress: None };
            let request = Request { root: root.clone(), ..Request::default() };
            let result = sorta
                .config(Some(&root), &Rules::Automatic)
                .and_then(|document| sorta.plan_once(&request, &rule, &document.config, &job));
            if result.as_ref().is_err_and(|e| e.code == "cancelled") {
                return;
            }
            let result = result.map_err(|e| sentence_of(&e));
            link.send(move |app| {
                // Something else may have been typed since.
                if app.jump.open && Arc::ptr_eq(&app.jump.search, &search) {
                    app.jump.working = false;
                    match result {
                        Ok(plan) => app.jump.plan = Some(plan),
                        Err(why) => app.jump.stuck = Some(why),
                    }
                    app.fit_bar();
                }
            });
        });
    }

    /// Leaves a file out, or takes it in again, with what belongs to it.
    pub fn jump_tick(&mut self, file: &str) {
        let jump = &mut self.jump;
        let Some(op) = jump.plan.iter().flat_map(|plan| &plan.operations).find(|op| op.source == file) else { return };
        let (set, optional) = (op.set(false).to_owned(), op.optional);
        let notes = if optional { &mut jump.ticked } else { &mut jump.unticked };
        if !notes.remove(&set) {
            notes.insert(set);
        }
    }

    /// Return: does what the list shows. Until the list is there, it does nothing.
    pub fn jump_go(&mut self) {
        if self.is_applying() || self.jump.ready() == 0 {
            self.jump.asked = true;
            return;
        }
        let Some(plan) = self.jump.plan.take() else { return };
        let left_out = plan.operations.iter().filter(|op| self.jump.is_out(op)).map(|op| op.source.clone()).collect();
        let root = std::mem::take(&mut self.jump.root);
        let outside = self.close_bar_window();
        self.close_jump();
        self.open_folder(root);
        self.did(Task::Rule);
        self.apply_plan(plan, left_out);
        if outside {
            // From another app, this is where it shows what happened, with Undo.
            crate::tray::show_today(self);
        }
    }

    /// Opens the typed words as a rule, to be looked at and saved there.
    pub fn jump_keep(&mut self) {
        let Some(rule) = self.jump.read.rule.clone().filter(|_| !self.jump.read.finds) else { return };
        let root = std::mem::take(&mut self.jump.root);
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
        let nothing = jump
            .plan
            .as_ref()
            .filter(|plan| plan.operations.is_empty() && (jump.read.finds || plan.skipped.is_empty()));
        jump.stuck.clone().or_else(|| jump.read.why_not.clone().filter(|_| jump.asked || !jump.read.typing)).or_else(
            || {
                let name = crate::rows::file_name(&jump.root.to_string_lossy()).to_owned();
                nothing.map(|_| t!("Nothing in {folder} fits.", folder = name))
            },
        )
    }
}
