//! What the window shows and what every button does. Slow work runs on other threads and comes
//! back as messages, so nothing here waits for a disk or a server.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::TextEdit;
use rune_kit::shell::PaneState;
use sorta_core::ai::{Model, Server};
use sorta_core::case::Case;
use sorta_core::config::{Config, Rule};
use sorta_core::{ConfigDocument, Error, Job, Kind, Mode, Plan, Progress, Record, Request, Result, Rules, Sorta};

use crate::rows::{Row, file_name, files, rows, size};
use crate::settings::{SavedFolder, Settings};
use crate::system;
use crate::tray::MenuBar;

type Message = Box<dyn FnOnce(&mut App) + Send>;

/// Sends results from other threads to the window.
#[derive(Clone)]
pub struct Link {
    messages: Sender<Message>,
    waker: Arc<Mutex<Option<rune::Waker>>>,
}

impl Link {
    pub fn send(&self, message: impl FnOnce(&mut App) + Send + 'static) {
        // Fails only while the app is closing.
        self.messages.send(Box::new(message)).ok();
        if let Some(waker) = self.waker.lock().ok().and_then(|waker| waker.clone()) {
            waker();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Welcome,
    Folder,
    Rules,
    History,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Tidy,
    Duplicates,
    Rename,
}

/// Something that takes a while.
pub struct Work {
    pub label: String,
    pub completed: usize,
    pub total: usize,
    cancel: Arc<AtomicBool>,
}

/// What just happened, with a way back if there is one.
pub struct Finished {
    pub text: String,
    pub undo: Option<String>,
    /// Extra copies that can be deleted for good.
    pub set_aside: Option<Record>,
}

/// The folder on screen.
#[derive(Default)]
pub struct Folder {
    pub path: PathBuf,
    pub tab: Tab,
    pub plan: Option<Plan>,
    pub rows: Vec<Row>,
    /// Changes whenever the list has to be drawn again.
    pub version: u64,
    pub unchecked: HashSet<String>,
    pub toggled: HashSet<String>,
    pub keepers: BTreeMap<String, String>,
    pub work: Option<Work>,
    pub error: Option<String>,
    pub finished: Option<Finished>,
    pub ask: TextEdit,
    /// What the AI was asked, if the list shows its answer.
    pub asked: Option<String>,
    pub answers: Vec<TextEdit>,
    hints: Vec<String>,
    pub case: Option<Case>,
    /// Results of an older request are ignored.
    request: u64,
}

pub struct RulesPage {
    /// The folder whose rules these are, or `None` for the ones that apply everywhere.
    pub root: Option<PathBuf>,
    pub document: Option<ConfigDocument>,
    pub ignore: TextEdit,
    pub error: Option<String>,
}

/// The rule being added or changed.
#[derive(Default)]
pub struct RuleEditor {
    pub open: bool,
    pub index: Option<usize>,
    pub folder: TextEdit,
    pub words: TextEdit,
    pub error: Option<String>,
}

pub struct App {
    pub sorta: Sorta,
    pub settings: Settings,
    pub sidebar: PaneState,
    pub page: Page,
    pub folder: Folder,
    pub rules: RulesPage,
    pub rule: RuleEditor,
    pub history: Option<Vec<Record>>,
    /// Shown on every page.
    pub notice: Option<String>,
    pub history_note: Option<String>,
    pub interrupted: Vec<Record>,
    pub deleting: Option<Record>,
    pub key: TextEdit,
    pub settings_note: Option<String>,
    pub open_at_login: Option<bool>,
    /// Folders the watcher looks after. It reads this from its own thread.
    pub watched: Arc<Mutex<Vec<PathBuf>>>,
    pub menu_bar: MenuBar,
    /// Stands in for the AI server in tests.
    pub model: Option<Arc<dyn Model>>,
    pub link: Link,
    inbox: Receiver<Message>,
}

impl App {
    pub fn new(sorta: Sorta, home: Option<PathBuf>) -> Self {
        let (messages, inbox) = channel();
        let settings = Settings::load(sorta.data_dir(), home);
        App {
            sidebar: PaneState::new(220.0).range(180.0, 340.0),
            page: Page::Welcome,
            folder: Folder::default(),
            rules: RulesPage { root: None, document: None, ignore: TextEdit::new(""), error: None },
            rule: RuleEditor::default(),
            history: None,
            notice: None,
            history_note: None,
            interrupted: Vec::new(),
            deleting: None,
            key: TextEdit::new(""),
            settings_note: None,
            open_at_login: None,
            watched: Arc::new(Mutex::new(settings.watched())),
            menu_bar: MenuBar::default(),
            model: None,
            link: Link { messages, waker: Arc::default() },
            inbox,
            settings,
            sorta,
        }
    }

    pub fn set_waker(&mut self, waker: rune::Waker) {
        if let Ok(mut slot) = self.link.waker.lock() {
            *slot = Some(waker);
        }
    }

    /// Handles everything that arrived. Returns whether there was anything.
    pub fn receive(&mut self) -> bool {
        let mut any = false;
        while let Ok(message) = self.inbox.try_recv() {
            message(self);
            any = true;
        }
        any
    }

    /// Waits for running work, for tests and pictures.
    #[cfg(any(test, debug_assertions))]
    pub fn settle(&mut self) {
        while self.folder.work.is_some() {
            match self.inbox.recv_timeout(Duration::from_secs(20)) {
                Ok(message) => message(self),
                Err(_) => panic!("the work never finished"),
            }
        }
        self.receive();
    }

    fn run(&self, work: impl FnOnce(&Sorta, &Link) + Send + 'static) {
        let (sorta, link) = (self.sorta.clone(), self.link.clone());
        if rune::task::spawn("sorta-work", move || work(&sorta, &link)).is_err() {
            self.link.send(|app| {
                app.folder.work = None;
                app.folder.request = 0;
                app.folder.error = Some("This computer is too busy to start that.".into());
            });
        }
    }

    fn save_settings(&mut self) {
        self.settings_note = self.settings.save(self.sorta.data_dir()).err().map(|e| e.to_string());
        if let Ok(mut watched) = self.watched.lock() {
            *watched = self.settings.watched();
        }
    }

    // Folders

    pub fn open_folder(&mut self, path: PathBuf) {
        let path = if path.is_file() { path.parent().map(Path::to_path_buf).unwrap_or(path) } else { path };
        if self.settings.folder(&path).is_none() {
            self.settings.folders.push(SavedFolder { path: path.clone(), ..Default::default() });
            self.save_settings();
        }
        self.page = Page::Folder;
        if self.folder.path != path || self.folder.plan.is_none() {
            if self.is_applying() {
                return;
            }
            self.stop();
            self.folder = Folder { path, request: self.folder.request, ..Default::default() };
            self.preview();
        }
    }

    pub fn remove_folder(&mut self, path: &Path) {
        self.settings.folders.retain(|folder| folder.path != path);
        self.save_settings();
        if self.folder.path == path && !self.is_applying() {
            self.stop();
            self.folder = Folder { request: self.folder.request, ..Default::default() };
            if self.page == Page::Folder {
                self.page = Page::Welcome;
            }
        }
    }

    pub fn saved(&self) -> SavedFolder {
        self.settings.folder(&self.folder.path).cloned().unwrap_or_default()
    }

    pub fn set_subfolders(&mut self, on: bool) {
        if let Some(folder) = self.settings.folder_mut(&self.folder.path) {
            folder.subfolders = on;
        }
        self.save_settings();
        self.preview();
    }

    /// Turns watching on or off for one folder. Turning it on also ends a pause.
    pub fn set_automatic(&mut self, path: &Path, on: bool) {
        if on && self.settings.paused {
            self.settings.folders.iter_mut().for_each(|folder| folder.automatic = false);
            self.settings.paused = false;
        }
        if on {
            // Files that are here now are for the user to look through.
            self.sorta.stop_watching(path);
        }
        if let Some(folder) = self.settings.folder_mut(path) {
            folder.automatic = on;
        }
        self.save_settings();
    }

    /// Stops watching every folder until it is turned on again. Files that arrive in between stay.
    pub fn set_paused(&mut self, paused: bool) {
        self.settings.paused = paused;
        for path in self.settings.watched() {
            self.sorta.stop_watching(&path);
        }
        self.save_settings();
    }

    /// Whether new files in the folder on screen are sorted now.
    pub fn is_watched(&self) -> bool {
        self.settings.watched().contains(&self.folder.path)
    }

    pub fn set_tab(&mut self, tab: Tab) {
        if self.folder.tab == tab || self.is_applying() {
            return;
        }
        self.folder.tab = tab;
        self.folder.ask = TextEdit::new("");
        self.folder.asked = None;
        self.folder.hints.clear();
        self.folder.finished = None;
        self.preview();
    }

    pub fn set_case(&mut self, case: Case) {
        self.folder.case = Some(case);
        self.folder.asked = None;
        self.preview();
    }

    pub fn keep_copy(&mut self, group: &str, member: &str) {
        self.folder.keepers.insert(group.to_owned(), member.to_owned());
        self.preview();
    }

    /// Shows the answer to whatever is in the box.
    pub fn ask(&mut self) {
        let text = self.folder.ask.text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.folder.asked = Some(text);
        self.folder.hints.clear();
        self.preview();
    }

    pub fn answer(&mut self) {
        let Some(plan) = &self.folder.plan else { return };
        let answered =
            plan.questions.iter().zip(&self.folder.answers).filter(|(_, answer)| !answer.text.trim().is_empty());
        let hints: Vec<_> = answered.map(|(question, answer)| format!("{question} {}", answer.text.trim())).collect();
        if !hints.is_empty() {
            self.folder.hints.extend(hints);
            self.preview();
        }
    }

    pub fn stop_asking(&mut self) {
        self.folder.asked = None;
        self.folder.ask = TextEdit::new("");
        self.folder.hints.clear();
        self.preview();
    }

    pub fn has_ai(&self) -> bool {
        self.settings.has_key || self.model.is_some() || Server::from_env(None).is_ok()
    }

    /// Whether files are being moved, which must not be stopped by a click elsewhere.
    pub fn is_applying(&self) -> bool {
        self.folder.work.is_some() && self.folder.request == u64::MAX
    }

    fn stop(&mut self) {
        if let Some(work) = self.folder.work.take() {
            work.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn cancel(&mut self) {
        if let Some(work) = &mut self.folder.work {
            work.cancel.store(true, Ordering::Relaxed);
            work.label = "Stopping…".into();
        }
    }

    fn start(&mut self, label: String) -> Arc<AtomicBool> {
        self.stop();
        let cancel = Arc::new(AtomicBool::new(false));
        self.folder.work = Some(Work { label, completed: 0, total: 0, cancel: cancel.clone() });
        self.folder.error = None;
        cancel
    }

    /// Reads the folder again and shows what would change. Nothing moves.
    pub fn preview(&mut self) {
        if self.is_applying() || self.folder.path.as_os_str().is_empty() {
            return;
        }
        let request_number = next_request();
        let folder = &mut self.folder;
        folder.request = request_number;
        let (tab, case, asked) = (folder.tab, folder.case, folder.asked.clone());
        if tab == Tab::Rename && case.is_none() && asked.is_none() {
            self.stop();
            self.show(None);
            return;
        }
        if asked.is_some() && !self.has_ai() {
            self.stop();
            self.show(None);
            return;
        }
        let name = file_name(&self.folder.path.to_string_lossy()).to_owned();
        let label = match (&asked, tab) {
            (Some(_), _) => "Asking…".to_owned(),
            (None, Tab::Duplicates) => format!("Comparing files in {name}…"),
            (None, _) => format!("Looking through {name}…"),
        };
        let request = Request {
            root: self.folder.path.clone(),
            rules: Rules::Automatic,
            max_depth: if self.saved().subfolders { usize::MAX } else { 0 },
            keepers: self.folder.keepers.clone(),
        };
        let hints = self.folder.hints.clone();
        let model = self.model.clone();
        let cancel = self.start(label);
        self.run(move |sorta, link| {
            let progress = reporter(link.clone(), request_number);
            let job = Job { cancelled: Some(&cancel), progress: Some(&progress) };
            let result = (|| match (asked, tab) {
                (Some(text), tab) => {
                    let model = model.map_or_else(system::ai_server, Ok)?;
                    match tab {
                        Tab::Rename => sorta.plan_ai_rename(&request, &text, &hints, &*model, &job),
                        _ => sorta.plan_goal(&request, &text, &hints, &*model, &job),
                    }
                }
                (None, Tab::Tidy) => sorta.plan_sort(&request, &job),
                (None, Tab::Duplicates) => sorta.plan_duplicates(&request, &job),
                (None, Tab::Rename) => sorta.plan_case(&request, case.unwrap_or(Case::Lower), &job),
            })();
            link.send(move |app| {
                if app.folder.request != request_number {
                    return;
                }
                app.folder.work = None;
                match result {
                    Ok(plan) => app.show(Some(plan)),
                    Err(e) if e.code == "cancelled" => {}
                    Err(e) => {
                        app.show(None);
                        app.folder.error = Some(sentence(&e));
                    }
                }
            });
        });
    }

    fn show(&mut self, plan: Option<Plan>) {
        let folder = &mut self.folder;
        folder.unchecked.clear();
        folder.answers = plan.iter().flat_map(|plan| &plan.questions).map(|_| TextEdit::new("")).collect();
        folder.plan = plan;
        self.redraw_rows();
    }

    fn redraw_rows(&mut self) {
        let folder = &mut self.folder;
        folder.rows = folder.plan.as_ref().map(|plan| rows(plan, &folder.toggled)).unwrap_or_default();
        folder.version += 1;
    }

    pub fn toggle_group(&mut self, key: &str) {
        if !self.folder.toggled.remove(key) {
            self.folder.toggled.insert(key.to_owned());
        }
        self.redraw_rows();
    }

    /// Checks all of these changes, or unchecks them if they all were.
    pub fn check(&mut self, operations: &[usize]) {
        let folder = &mut self.folder;
        let Some(plan) = &folder.plan else { return };
        let ids: Vec<&String> = operations.iter().filter_map(|i| plan.operations.get(*i)).map(|op| &op.id).collect();
        if ids.iter().any(|id| folder.unchecked.contains(*id)) {
            ids.into_iter().for_each(|id| {
                folder.unchecked.remove(id);
            });
        } else {
            folder.unchecked.extend(ids.into_iter().cloned());
        }
        folder.version += 1;
    }

    /// The changes that would be made now.
    pub fn selected(&self) -> usize {
        self.folder.plan.as_ref().map_or(0, |plan| plan.operations.len() - self.folder.unchecked.len())
    }

    /// What the main button says.
    pub fn action(&self) -> String {
        let count = self.selected();
        let Some(plan) = &self.folder.plan else { return String::new() };
        match plan.mode {
            Mode::Rename => format!("Rename {}", files(count)),
            Mode::Duplicates => {
                let chosen = plan.operations.iter().filter(|op| !self.folder.unchecked.contains(&op.id));
                let bytes = chosen.map(|op| op.size).sum();
                let copies = if count == 1 { "1 extra copy".into() } else { format!("{count} extra copies") };
                format!("Set aside {copies} ({})", size(bytes))
            }
            Mode::Goal if plan.operations.iter().any(|op| op.kind != Kind::Move) => format!("Change {}", files(count)),
            _ => format!("Move {}", files(count)),
        }
    }

    /// Makes the checked changes.
    pub fn apply(&mut self) {
        if self.is_applying() || self.selected() == 0 {
            return;
        }
        let Some(plan) = self.folder.plan.clone() else { return };
        let ids = plan.operations.iter().map(|op| op.id.clone()).filter(|id| !self.folder.unchecked.contains(id));
        let ids: HashSet<String> = ids.collect();
        let label = if plan.mode == Mode::Rename { "Renaming…" } else { "Moving…" };
        self.change(label, move |sorta, job| sorta.apply(&plan, Some(&ids), job));
    }

    pub fn undo(&mut self, id: &str) {
        if self.is_applying() {
            return;
        }
        let id = id.to_owned();
        self.change("Putting files back…", move |sorta, job| {
            let plan = sorta.undo_plan(&id)?;
            if plan.operations.is_empty() {
                return Err(Error::new("nothing_to_undo", "None of these files are where Sorta left them"));
            }
            sorta.apply(&plan, None, job)
        });
    }

    /// Runs something that moves files. Only one runs at a time, and it is stopped only by its own button.
    fn change(&mut self, label: &str, work: impl FnOnce(&Sorta, &Job) -> Result<Record> + Send + 'static) {
        let cancel = self.start(label.to_owned());
        self.folder.request = u64::MAX;
        self.folder.finished = None;
        self.history_note = None;
        self.run(move |sorta, link| {
            let progress = reporter(link.clone(), u64::MAX);
            let result = work(sorta, &Job { cancelled: Some(&cancel), progress: Some(&progress) });
            link.send(move |app| app.changed(result));
        });
    }

    fn changed(&mut self, result: Result<Record>) {
        self.folder.work = None;
        self.folder.request = 0;
        let note = match &result {
            Ok(record) => done_text(record),
            Err(e) if e.code == "cancelled" => "Stopped. Every file is back where it was.".to_owned(),
            Err(e) => sentence(e),
        };
        self.history_note = result.is_err().then(|| note.clone());
        self.preview();
        match result {
            Ok(record) if !self.shows(&record) => {}
            Ok(record) => {
                self.folder.finished = Some(Finished {
                    text: note,
                    undo: record.can_undo().then(|| record.id.clone()),
                    set_aside: (record.mode == Mode::Duplicates).then_some(record),
                });
            }
            Err(e) if e.code == "cancelled" => {
                self.folder.finished = Some(Finished { text: note, undo: None, set_aside: None });
            }
            Err(_) => self.folder.error = Some(note),
        }
        self.load_history();
    }

    /// The watcher moved new files.
    pub fn arrived(&mut self, record: Record) {
        self.load_history();
        if self.shows(&record) && self.folder.work.is_none() && self.selected_is_untouched() {
            self.preview();
            self.folder.finished = Some(Finished {
                text: format!("New here: {}", lower_first(&done_text(&record))),
                undo: Some(record.id),
                set_aside: None,
            });
        }
    }

    /// Whether the record is about the folder on screen. Records have the real path, and the folder may
    /// have been opened through a link.
    fn shows(&self, record: &Record) -> bool {
        let root = Path::new(&record.root);
        self.folder.path == root || dunce::canonicalize(&self.folder.path).is_ok_and(|path| path == root)
    }

    /// Whether reading the folder again would throw nothing away.
    fn selected_is_untouched(&self) -> bool {
        self.folder.unchecked.is_empty() && self.folder.asked.is_none() && self.folder.ask.text.is_empty()
    }

    pub fn delete_for_good(&mut self) {
        let Some(record) = self.deleting.take() else { return };
        if self.is_applying() {
            return;
        }
        self.run(move |sorta, link| {
            let result = sorta.delete_set_aside(&record, &Job::default());
            link.send(move |app| match result {
                Ok(freed) => {
                    let text = format!("Deleted for good. {} freed.", size(freed));
                    app.history_note = Some(text.clone());
                    app.folder.finished = Some(Finished { text, undo: None, set_aside: None });
                }
                Err(e) => app.folder.error = Some(sentence(&e)),
            });
        });
    }

    // History

    pub fn load_history(&mut self) {
        self.run(|sorta, link| {
            let records = sorta.records(None);
            let interrupted = sorta.interrupted().unwrap_or_default();
            link.send(move |app| {
                app.interrupted = interrupted;
                match records {
                    Ok(records) => app.history = Some(records),
                    Err(e) => app.history_note = Some(sentence(&e)),
                }
            });
        });
    }

    pub fn recover(&mut self, id: &str, put_back: bool) {
        let id = id.to_owned();
        self.run(move |sorta, link| {
            let job = Job::default();
            let result = if put_back { sorta.recover(&id, &job) } else { sorta.dismiss(&id, &job) };
            link.send(move |app| {
                if let Err(e) = result {
                    app.history_note = Some(sentence(&e));
                    app.page = Page::History;
                }
                app.load_history();
                app.preview();
            });
        });
    }

    // Rules

    pub fn open_rules(&mut self, root: Option<PathBuf>) {
        self.page = Page::Rules;
        self.load_rules(root);
    }

    fn load_rules(&mut self, root: Option<PathBuf>) {
        let result = self.sorta.config(root.as_deref(), &Rules::Automatic);
        self.rules.root = root;
        self.rules.error = result.as_ref().err().map(sentence);
        self.rules.document = result.ok();
        let ignore = self.rules.document.as_ref().map(|doc| doc.config.ignore.join(", "));
        self.rules.ignore = TextEdit::new(ignore.unwrap_or_default());
    }

    /// Whether these rules are for one folder only.
    pub fn rules_are_local(&self) -> bool {
        let path = self.rules.document.as_ref().and_then(|document| document.path.as_deref());
        path.is_some_and(|path| path != self.sorta.global_config_path())
    }

    fn save_rules(&mut self, change: impl FnOnce(&mut Config)) -> Result<()> {
        let Some(document) = &self.rules.document else {
            return Err(Error::new("no_rules", "The rules could not be read"));
        };
        let mut config = document.config.clone();
        change(&mut config);
        self.sorta.save_rules(document, &config)?;
        self.load_rules(self.rules.root.clone());
        if self.folder.tab == Tab::Tidy && self.folder.asked.is_none() {
            self.preview();
        }
        Ok(())
    }

    /// Opens the editor for a new rule, for a file like this one if there is one.
    pub fn new_rule(&mut self, like: Option<&str>) {
        if let Some(rel) = like {
            self.load_rules(Some(self.folder.path.clone()));
            let name = file_name(rel);
            let word = name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).map(|(_, end)| format!(".{end}"));
            self.edit_rule(None, "", &word.unwrap_or_else(|| name.to_owned()));
        } else {
            self.edit_rule(None, "", "");
        }
    }

    pub fn change_rule(&mut self, index: usize) {
        let Some(rule) = self.rules.document.as_ref().and_then(|doc| doc.config.rules.get(index)) else { return };
        let (folder, words) = (rule.folder.clone(), rule_words(rule));
        self.edit_rule(Some(index), &folder, &words);
    }

    fn edit_rule(&mut self, index: Option<usize>, folder: &str, words: &str) {
        self.rule =
            RuleEditor { open: true, index, folder: TextEdit::new(folder), words: TextEdit::new(words), error: None };
    }

    fn edited_rule(&self) -> Result<Rule> {
        let words: Vec<&str> = split_words(&self.rule.words.text);
        Rule::new(&self.rule.folder.text, &words)
    }

    /// Files on screen that the rule being edited would catch.
    pub fn rule_matches(&self) -> Option<(usize, Vec<String>)> {
        let words = split_words(&self.rule.words.text);
        let config = Config { rules: vec![Rule::new("x", &words).ok()?], ..Default::default() };
        let plan = self.folder.plan.as_ref()?;
        let names = plan.operations.iter().map(|op| &op.source).chain(&plan.unmatched).map(|rel| file_name(rel));
        let hits: Vec<&str> = names.filter(|name| config.categorize(name).is_some()).collect();
        Some((hits.len(), hits.into_iter().take(4).map(str::to_owned).collect()))
    }

    pub fn save_rule(&mut self) {
        let index = self.rule.index;
        let result = self.edited_rule().and_then(|mut rule| {
            self.save_rules(|config| match index.and_then(|i| config.rules.get_mut(i)) {
                Some(old) => {
                    (rule.priority, rule.match_all) = (old.priority, old.match_all);
                    *old = rule;
                }
                None => config.rules.push(rule),
            })
        });
        match result {
            Ok(()) => self.rule = RuleEditor::default(),
            Err(e) => self.rule.error = Some(sentence(&e)),
        }
    }

    pub fn delete_rule(&mut self, index: usize) {
        if self.rules.document.as_ref().is_some_and(|document| document.config.rules.len() <= 1) {
            self.rules.error = Some("Keep at least one rule.".into());
            return;
        }
        let result = self.save_rules(|config| {
            config.rules.remove(index);
        });
        if let Err(e) = result {
            self.rules.error = Some(sentence(&e));
        }
    }

    pub fn save_ignore(&mut self) {
        let patterns: Vec<String> = split_words(&self.rules.ignore.text).into_iter().map(str::to_owned).collect();
        if self.rules.document.as_ref().is_some_and(|document| document.config.ignore != patterns)
            && let Err(e) = self.save_rules(|config| config.ignore = patterns)
        {
            self.rules.error = Some(sentence(&e));
        }
    }

    // Settings

    pub fn open_settings(&mut self) {
        self.page = Page::Settings;
        self.settings_note = None;
        if self.open_at_login.is_none() {
            self.run(|_, link| {
                let on = system::opens_at_login();
                link.send(move |app| app.open_at_login = Some(on));
            });
        }
    }

    pub fn save_key(&mut self) {
        let key = self.key.text.trim().to_owned();
        if key.is_empty() {
            return;
        }
        self.key = TextEdit::new("");
        self.run(move |_, link| {
            let result = system::save_key(Some(&key));
            link.send(move |app| match result {
                Ok(()) => app.key_changed(true),
                Err(e) => app.settings_note = Some(e),
            });
        });
    }

    pub fn remove_key(&mut self) {
        self.run(|_, link| {
            let result = system::save_key(None);
            link.send(move |app| match result {
                Ok(()) => app.key_changed(false),
                Err(e) => app.settings_note = Some(e),
            });
        });
    }

    fn key_changed(&mut self, has_key: bool) {
        self.settings.has_key = has_key;
        self.save_settings();
        // The question that needed the key is still in the box.
        if has_key && self.folder.asked.is_some() && self.folder.plan.is_none() {
            self.preview();
        }
    }

    pub fn set_open_at_login(&mut self, on: bool) {
        self.run(move |_, link| {
            let result = system::set_open_at_login(on);
            link.send(move |app| match result {
                Ok(on) => app.open_at_login = Some(on),
                Err(e) => app.settings_note = Some(e),
            });
        });
    }

    pub fn install_command(&mut self) {
        self.run(|_, link| {
            let result = system::install_command();
            link.send(move |app| match result {
                Ok((command, note)) => {
                    app.settings.command = Some(command);
                    app.save_settings();
                    app.settings_note = Some(note);
                }
                Err(e) => app.settings_note = Some(e),
            });
        });
    }
}

fn next_request() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Passes progress on, but not more often than anyone can see.
fn reporter(link: Link, request: u64) -> impl Fn(Progress) + Sync {
    let last = Mutex::new(Instant::now());
    move |progress| {
        let Ok(mut last) = last.lock() else { return };
        if last.elapsed() < Duration::from_millis(80) {
            return;
        }
        *last = Instant::now();
        link.send(move |app| {
            if app.folder.request == request
                && let Some(work) = &mut app.folder.work
            {
                (work.completed, work.total) = (progress.completed, progress.total);
            }
        });
    }
}

fn done_text(record: &Record) -> String {
    let mut text = record.summary();
    if record.mode == Mode::Goal && record.operations.iter().all(|op| op.kind == Kind::Move) {
        text = format!("Moved {}", files(record.operations.len()));
    }
    if record.mode == Mode::Duplicates {
        let bytes = record.operations.iter().filter(|op| op.kind == Kind::Dedupe).map(|op| op.size).sum();
        text += &format!(". They take up {} until you delete them", size(bytes));
    }
    if !record.skipped.is_empty() {
        text += &format!(", left {} alone", files(record.skipped.len()));
    }
    text
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

/// An error as something to read.
pub fn sentence(error: &Error) -> String {
    let text = error.to_string();
    let mut chars = text.chars();
    let mut text: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
    if !text.ends_with(['.', '!', '?']) {
        text.push('.');
    }
    text
}

pub fn split_words(text: &str) -> Vec<&str> {
    text.split(',').map(str::trim).filter(|word| !word.is_empty()).collect()
}

pub fn rule_words(rule: &Rule) -> String {
    rule.matchers.iter().map(|matcher| matcher.text()).collect::<Vec<_>>().join(", ")
}
