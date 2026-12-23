//! What the window shows and what every button does. Slow work runs on other threads and comes
//! back as messages, so nothing here waits for a disk.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jiff::Zoned;
use jiff::tz::TimeZone;
use rune::{Pixels, PointerPress, TextEdit, Tx};
use rune_kit::shell::PaneState;
use rune_kit::{SelectState, SortableState};
use sorta_core::conditions::Conditions;
use sorta_core::config::{Config, Matcher, Rule};
use sorta_core::{
    ConfigDocument, Error, FileNow, Job, Kind, Mode, Operation, Past, Place, Plan, Progress, Record, Request, Result,
    Rules, Sorta, Status,
};

use sorta_core::names::{Block, Pattern, Recipe};

use crate::dropped::Drops;
use crate::finished::Finished;
use crate::history::{self, Entry, Line};
use crate::pictures::{self, Pictures};
use crate::rename::{Rename, insert_block};
use crate::rows::{Row, file_name, files, rows, size, target};
use crate::settings::{InstalledCommand, SavedFolder, Settings};
use crate::show::{self, Show};
use crate::skill::{self, Agents};
use crate::system::{self, Trouble, Watched};
use crate::tray::{self, MenuBar};
use crate::update::Updates;

/// The height of a line in the list of files.
pub const ROW_HEIGHT: f32 = 36.0;
/// Older changes are still in the command's history.
const SHOWN_CHANGES: usize = 2000;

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
    /// The first launch.
    Setup(Step),
    #[default]
    Welcome,
    Folder,
    Rules,
    History,
    Settings,
}

/// The steps of the first launch, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Hello,
    Agents,
    Folder,
}

impl Step {
    pub const ALL: [Step; 3] = [Step::Hello, Step::Agents, Step::Folder];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Sort,
    Duplicates,
    Rename,
}

/// Something that takes a while.
pub struct Work {
    pub label: String,
    pub completed: usize,
    pub total: usize,
    started: Instant,
    pub cancel: Arc<AtomicBool>,
}

impl Work {
    pub fn new(label: String) -> (Self, Arc<AtomicBool>) {
        let cancel = Arc::new(AtomicBool::new(false));
        (Work { label, completed: 0, total: 0, started: Instant::now(), cancel: cancel.clone() }, cancel)
    }

    /// Whether it takes long enough to say so. Saying it for a moment would only flicker.
    pub fn is_slow(&self) -> bool {
        self.started.elapsed() > Duration::from_millis(300)
    }
}

/// A file that was sorted when it arrived in a watched folder.
pub struct Arrival<'a> {
    pub past: &'a Past,
    pub index: usize,
    pub record: &'a Record,
    pub operation: &'a Operation,
    pub file: &'a FileNow,
}

/// A line in the list of today's files.
pub enum Today<'a> {
    File(Arrival<'a>),
    /// So many files of one change that they are one line, with one way back.
    Many {
        past: &'a Past,
        count: usize,
    },
}

/// From how many files on a change is one line.
const MANY: usize = 10;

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
    /// The files of these, by path. They stay unticked when the folder is read again.
    pub left_out: HashSet<String>,
    /// Folders that someone chose instead of the proposed ones, by the file that leads its set.
    pub chosen: BTreeMap<String, String>,
    /// What `chosen` was before each of these choices, so they can be taken back.
    chosen_before: Vec<BTreeMap<String, String>>,
    /// The last choice, until it is clear that the file can go there.
    trying: Option<(String, String)>,
    /// The key of the line that has the keyboard's attention, if it is about a file.
    pub current: Option<String>,
    /// The file that is being dragged, and the line and folder that it is over.
    pub dragged: Option<String>,
    pub over: Option<(String, String)>,
    pub menu: Option<FileMenu>,
    pub toggled: HashSet<String>,
    pub keepers: BTreeMap<String, String>,
    pub work: Option<Work>,
    pub error: Option<String>,
    /// Why Sorta won't move anything here, and whether the user may insist.
    pub closed: Option<(String, bool)>,
    pub finished: Option<Finished>,
    /// The files flying into their folders, for a moment after a sort.
    pub show: Option<Show>,
    /// Pictures for the show, by file.
    portraits: HashMap<String, Pixels>,
    /// Results of an older request are ignored.
    request: u64,
}

impl Folder {
    /// Why there is no list to show.
    pub fn unreadable(&self) -> Option<&str> {
        let nothing = self.plan.is_none() && self.work.is_none() && self.closed.is_none();
        self.error.as_deref().filter(|_| nothing)
    }
}

/// What can be done with one file, next to its line.
pub struct FileMenu {
    pub file: String,
    pub at: PointerPress,
    /// Where it could go instead.
    pub folders: Vec<String>,
}

/// One file, larger. On a Mac, Quick Look shows it instead.
pub struct Look {
    pub file: String,
    pub size: Option<u64>,
    pub picture: Option<Pixels>,
    /// Whether the picture may still come.
    pub drawing: bool,
}

pub struct RulesPage {
    /// The folder whose rules these are, or `None` for the ones that apply everywhere.
    pub root: Option<PathBuf>,
    pub document: Option<ConfigDocument>,
    pub ignore: TextEdit,
    pub error: Option<String>,
    /// What just happened to the rules of a folder.
    pub note: Option<String>,
    /// The folders in the list that have rules of their own.
    pub own: Vec<PathBuf>,
    pub picker: SelectState,
    /// The rule that is being dragged.
    pub sorting: SortableState,
}

/// Something a rule can ask about a file besides its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    OlderThan,
    LargerThan,
    SmallerThan,
    From,
    Text,
}

impl Ask {
    pub const ALL: [Ask; 5] = [Ask::OlderThan, Ask::LargerThan, Ask::SmallerThan, Ask::From, Ask::Text];

    pub fn key(self) -> &'static str {
        match self {
            Ask::OlderThan => "older",
            Ask::LargerThan => "larger",
            Ask::SmallerThan => "smaller",
            Ask::From => "from",
            Ask::Text => "text",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Ask::OlderThan => "Older than",
            Ask::LargerThan => "Larger than",
            Ask::SmallerThan => "Smaller than",
            Ask::From => "Downloaded from",
            Ask::Text => "Text inside",
        }
    }

    /// For the button that adds it.
    pub fn short(self) -> &'static str {
        match self {
            Ask::OlderThan => "Age",
            Ask::LargerThan => "Larger",
            Ask::SmallerThan => "Smaller",
            Ask::From => "Website",
            Ask::Text => "Text inside",
        }
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            Ask::OlderThan => "30 days",
            Ask::LargerThan => "100 MB",
            Ask::SmallerThan => "1 MB",
            Ask::From => "example.com",
            Ask::Text => "account statement",
        }
    }
}

/// The rule being added or changed.
#[derive(Default)]
pub struct RuleEditor {
    pub open: bool,
    pub index: Option<usize>,
    pub folder: TextEdit,
    pub words: TextEdit,
    pub asks: Vec<(Ask, TextEdit)>,
    /// The files go to the Trash instead of a folder.
    pub trash: bool,
    /// How to name the files. Empty keeps their names.
    pub pattern: TextEdit,
    pub clean: bool,
    /// Files on screen that the rule would catch.
    pub matches: Option<Vec<String>>,
    /// Stops the search for `matches` when something else was typed.
    search: Arc<AtomicBool>,
    /// One of them, and its new name.
    pub example: Option<(String, String)>,
    pub error: Option<String>,
}

pub struct App {
    pub sorta: Sorta,
    pub settings: Settings,
    pub sidebar: PaneState,
    pub page: Page,
    pub folder: Folder,
    /// Opens when the files that are being moved have arrived.
    pub next_folder: Option<PathBuf>,
    pub rename: Rename,
    pub rules: RulesPage,
    pub rule: RuleEditor,
    pub history: Option<Vec<Past>>,
    /// What the history page has a line for.
    pub entries: Vec<Entry>,
    /// The entries whose files are listed, by key.
    pub opened: HashSet<String>,
    /// Words from the names of files to look for.
    pub finding: TextEdit,
    /// The changes with files that were found, so that Sorta looks where those files are.
    searched: HashSet<String>,
    pub history_lines: Vec<Line>,
    /// Changes whenever the rows do.
    pub history_version: u64,
    /// Which reading of the history is the latest. An older one can take longer.
    history_request: u64,
    /// Shown on every page.
    pub notice: Option<String>,
    pub history_note: Option<String>,
    pub interrupted: Vec<Record>,
    pub deleting: Option<Record>,
    pub pictures: Pictures,
    pub look: Option<Look>,
    /// The size of the part of the page with the list.
    pub stage: [f32; 2],
    /// The system asks for less motion.
    pub still: Cell<bool>,
    pub settings_note: Option<String>,
    pub inbox_picker: SelectState,
    pub wait_picker: SelectState,
    pub open_at_login: Option<bool>,
    pub agents: Agents,
    pub changing_skill: bool,
    home: PathBuf,
    pub watched: Watched,
    /// Watched folders whose new files aren't sorted now, and why.
    pub troubles: BTreeMap<PathBuf, Trouble>,
    pub menu_bar: MenuBar,
    pub drops: Drops,
    pub updates: Updates,
    pub link: Link,
    inbox: Receiver<Message>,
}

impl App {
    pub fn new(sorta: Sorta, home: Option<PathBuf>) -> Self {
        let (messages, inbox) = channel();
        let settings = Settings::load(sorta.data_dir(), home.clone());
        let home = home.unwrap_or_default();
        let mut watched = Watched::default();
        watched.set_wait(settings.wait);
        watched.set(settings.watched());
        App {
            sidebar: PaneState::new(220.0).range(180.0, 340.0),
            page: if settings.setup_due { Page::Setup(Step::Hello) } else { Page::Welcome },
            folder: Folder::default(),
            next_folder: None,
            rename: Rename::default(),
            rules: RulesPage {
                root: None,
                document: None,
                ignore: TextEdit::new(""),
                error: None,
                note: None,
                own: Vec::new(),
                picker: SelectState::default(),
                sorting: SortableState::default(),
            },
            rule: RuleEditor::default(),
            history: None,
            entries: Vec::new(),
            opened: HashSet::new(),
            finding: TextEdit::default(),
            searched: HashSet::new(),
            history_lines: Vec::new(),
            history_version: 0,
            history_request: 0,
            notice: None,
            history_note: None,
            interrupted: Vec::new(),
            deleting: None,
            pictures: Pictures::default(),
            look: None,
            stage: [0.0; 2],
            still: Cell::new(false),
            settings_note: None,
            inbox_picker: SelectState::default(),
            wait_picker: SelectState::default(),
            open_at_login: None,
            agents: Agents::find(&home),
            changing_skill: false,
            home,
            watched,
            troubles: BTreeMap::new(),
            menu_bar: MenuBar::default(),
            drops: Drops::default(),
            updates: Updates::default(),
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

    /// Reads the history now, for tests and pictures.
    #[cfg(any(test, debug_assertions))]
    pub fn read_history(&mut self) {
        self.history_request = next_request();
        if let Ok(past) = self.sorta.look_back(SHOWN_CHANGES, &self.looked_at()) {
            self.show_history(past);
        }
    }

    /// Waits for running work, for tests and pictures.
    #[cfg(any(test, debug_assertions))]
    pub fn settle(&mut self) {
        while self.folder.work.is_some() || self.changing_skill || self.drops.is_busy() {
            match self.inbox.recv_timeout(Duration::from_secs(20)) {
                Ok(message) => message(self),
                Err(_) => panic!("the work never finished"),
            }
        }
        self.receive();
    }

    pub fn run(&self, work: impl FnOnce(&Sorta, &Link) + Send + 'static) {
        let (sorta, link) = (self.sorta.clone(), self.link.clone());
        if rune::task::spawn("sorta-work", move || work(&sorta, &link)).is_err() {
            self.link.send(|app| {
                app.folder.work = None;
                app.folder.request = 0;
                app.drops.work = None;
                app.changing_skill = false;
                app.folder.error = Some("This computer is too busy to start that.".into());
            });
        }
    }

    pub fn save_settings(&mut self) {
        self.settings_note = self.settings.save(self.sorta.data_dir()).err().map(|e| e.to_string());
        self.watched.set_wait(self.settings.wait);
        self.watched.set(self.settings.watched());
        self.troubles.retain(|path, _| self.watched.contains(path));
    }

    // The first launch

    pub fn set_step(&mut self, step: Step) {
        self.settings_note = None;
        self.agents = Agents::find(&self.home);
        self.page = Page::Setup(step);
    }

    /// Whether the user came back to the setup from Settings. Nothing is reset for that.
    pub fn repeats_setup(&self) -> bool {
        matches!(self.page, Page::Setup(_)) && !self.settings.setup_due
    }

    /// Never shows the first launch again. Any folder that opens ends it too.
    pub fn end_setup(&mut self) {
        if self.repeats_setup() {
            self.open_settings();
        } else if self.settings.setup_due {
            self.settings.setup_due = false;
            self.save_settings();
            self.page = Page::Welcome;
        }
    }

    /// Adds the skill to the user's agents, and the command they need for it.
    pub fn add_skill(&mut self) {
        self.change_skill(|home| {
            let command = if system::has_command(home) { None } else { Some(system::install_command(home)?.0) };
            let dirs: Vec<String> = skill::add(home)?.iter().map(|dir| short(dir, home)).collect();
            let mut note = format!("It is in {}.", dirs.join(" and "));
            if let Some(command) = &command {
                note += &format!(" The sorta command, which it needs, is now in {}.", short(&command.path, home));
            }
            Ok((command, note))
        });
    }

    pub fn remove_skill(&mut self) {
        self.change_skill(|home| skill::remove(home).map(|()| (None, "Removed the skill.".into())));
    }

    fn change_skill(
        &mut self,
        work: impl FnOnce(&Path) -> std::result::Result<(Option<InstalledCommand>, String), String> + Send + 'static,
    ) {
        self.changing_skill = true;
        self.settings_note = None;
        let home = self.home.clone();
        self.run(move |_, link| {
            let result = work(&home);
            link.send(move |app| {
                app.changing_skill = false;
                app.agents = Agents::find(&app.home);
                match result {
                    Ok((command, note)) => {
                        if command.is_some() {
                            app.settings.command = command;
                            app.save_settings();
                        }
                        app.settings_note = Some(note);
                    }
                    Err(e) => app.settings_note = Some(e),
                }
            });
        });
    }

    // Folders

    pub fn open_folder(&mut self, path: PathBuf) {
        let path = if path.is_file() { path.parent().map(Path::to_path_buf).unwrap_or(path) } else { path };
        self.remember_folder(&path);
        self.end_setup();
        self.page = Page::Folder;
        if self.folder.path != path || self.folder.plan.is_none() {
            if self.is_applying() {
                return;
            }
            self.stop();
            self.folder = Folder { path, request: self.folder.request, ..Default::default() };
            self.rename.forget_files();
            self.preview();
        }
    }

    /// Puts a folder in the list, without watching it.
    pub fn remember_folder(&mut self, path: &Path) {
        if self.settings.folder(path).is_none() {
            self.settings.folders.push(SavedFolder { path: path.to_owned(), ..Default::default() });
            self.save_settings();
        }
    }

    pub fn remove_folder(&mut self, path: &Path) {
        self.settings.folders.retain(|folder| folder.path != path);
        self.save_settings();
        if let Err(e) = self.sorta.allow(path, false) {
            self.notice = Some(sentence(&e));
        }
        self.sorta.stop_watching(path);
        if self.page == Page::Rules && self.rules.root.as_deref() == Some(path) {
            self.open_rules(None);
        }
        if self.folder.path == path && !self.is_applying() {
            self.stop();
            self.folder = Folder { request: self.folder.request, ..Default::default() };
            if self.page == Page::Folder {
                self.page = Page::Welcome;
            }
        }
    }

    /// Sorts a project or an app after all, until the folder is removed from the list.
    pub fn sort_anyway(&mut self) {
        match self.sorta.allow(&self.folder.path, true) {
            Ok(()) => {
                self.watched.look_now(&self.folder.path);
                self.preview();
            }
            Err(e) => self.folder.error = Some(sentence(&e)),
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
        self.folder.finished = None;
        self.folder.show = None;
        self.folder.left_out.clear();
        self.rename.forget_files();
        self.show(None);
        self.preview();
    }

    pub fn keep_copy(&mut self, group: &str, member: &str) {
        self.folder.keepers.insert(group.to_owned(), member.to_owned());
        self.preview();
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
        let (work, cancel) = Work::new(label);
        self.folder.work = Some(work);
        self.folder.error = None;
        self.folder.closed = None;
        cancel
    }

    /// Reads the folder again and shows what would change. Nothing moves.
    pub fn preview(&mut self) {
        if self.is_applying() || self.folder.path.as_os_str().is_empty() {
            return;
        }
        let request_number = next_request();
        self.folder.request = request_number;
        let tab = self.folder.tab;
        self.rename.error = None;
        let recipe = match self.rename.recipe() {
            Ok(_) if tab == Tab::Rename && self.rename.is_waiting() => {
                self.stop();
                self.show(None);
                return;
            }
            Err(e) if tab == Tab::Rename => {
                self.stop();
                self.rename_mistake(&e);
                return;
            }
            recipe => recipe.unwrap_or_default(),
        };
        self.rename.update_finder();
        let name = file_name(&self.folder.path.to_string_lossy()).to_owned();
        let label = match tab {
            Tab::Duplicates => format!("Comparing files in {name}…"),
            _ => format!("Looking through {name}…"),
        };
        let request = Request {
            root: self.folder.path.clone(),
            rules: Rules::Automatic,
            max_depth: if self.saved().subfolders { usize::MAX } else { 0 },
            keepers: self.folder.keepers.clone(),
            names: self.rename.names.clone(),
            folders: self.folder.chosen.clone(),
            ..Request::default()
        };
        let cancel = self.start(label);
        self.run(move |sorta, link| {
            let progress = folder_reporter(link.clone(), request_number);
            let job = Job { cancelled: Some(&cancel), progress: Some(&progress) };
            let result = match tab {
                Tab::Sort => sorta.plan_sort(&request, &job),
                Tab::Duplicates => sorta.plan_duplicates(&request, &job),
                Tab::Rename => sorta.plan_rename(&request, &recipe, &job),
            };
            link.send(move |app| {
                if app.folder.request != request_number {
                    return;
                }
                app.folder.work = None;
                match result {
                    Ok(plan) if app.cannot_go(&plan) => {}
                    Ok(plan) => app.show(Some(plan)),
                    Err(e) if e.code == "cancelled" => {}
                    Err(e) if e.code == "invalid_regex" => app.rename_mistake(&e),
                    Err(e) if e.code == "invalid_folder" && app.can_unchoose() => {
                        app.notice = Some(sentence(&e));
                        app.unchoose();
                    }
                    Err(e) if e.code == "protected_folder" || e.code == "system_folder" => {
                        app.show(None);
                        app.folder.closed = Some((sentence(&e), e.code == "protected_folder"));
                    }
                    Err(e) => {
                        app.show(None);
                        app.folder.error = Some(match app.folder.path.try_exists() {
                            Ok(false) => "It was moved, renamed or deleted, or its disk isn't connected.".into(),
                            _ => sentence(&e),
                        });
                    }
                }
            });
        });
    }

    fn show(&mut self, plan: Option<Plan>) {
        let folder = &mut self.folder;
        // Someone who unticks a file and then moves the others, or goes on typing a pattern, still wants it left out.
        let left_out = plan.iter().flat_map(|plan| &plan.operations).filter(|op| folder.left_out.contains(&op.source));
        let unchecked = left_out.map(|op| op.id.clone()).collect();
        folder.unchecked = unchecked;
        folder.plan = plan;
        self.pictures.look_again();
        self.redraw_rows();
        self.draw_portraits();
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

    /// Where a file is now.
    pub fn place_of(&self, file: &str) -> PathBuf {
        self.folder.path.join(file)
    }

    // Choosing another folder

    /// The folder that a file goes to as things are.
    pub fn folder_of(&self, file: &str) -> Option<&str> {
        let plan = self.folder.plan.as_ref()?;
        plan.operations.iter().find(|op| op.source == file).and_then(target)
    }

    pub fn is_chosen(&self, op: &Operation) -> bool {
        self.folder.chosen.contains_key(op.set(false))
    }

    /// Whether files can go to another folder than the proposed one now.
    pub fn can_choose(&self) -> bool {
        self.folder.tab == Tab::Sort && self.folder.plan.is_some() && !self.is_applying()
    }

    /// Lets a file go to another folder this one time, with the files that belong to it. An empty folder is
    /// the one on screen. Nothing moves before the button is pressed.
    pub fn choose_folder(&mut self, file: &str, to: &str) {
        if !self.can_choose() || self.folder_of(file) == Some(to) {
            return;
        }
        let folder = &mut self.folder;
        let plan = folder.plan.iter().flat_map(|plan| &plan.operations);
        let set = plan.clone().find(|op| op.source == file).map_or(file, |op| op.set(false)).to_owned();
        for op in plan.filter(|op| op.set(false) == set) {
            // Someone who puts a file somewhere wants it to go there.
            folder.left_out.remove(&op.source);
        }
        folder.left_out.remove(file);
        folder.chosen_before.push(folder.chosen.clone());
        folder.chosen.insert(set.clone(), to.to_owned());
        folder.trying = Some((set, to.to_owned()));
        self.preview();
    }

    pub fn can_unchoose(&self) -> bool {
        self.can_choose() && !self.folder.chosen_before.is_empty()
    }

    /// Takes back the last choice of a folder.
    pub fn unchoose(&mut self) {
        if let Some(before) = self.folder.chosen_before.pop() {
            self.folder.chosen = before;
            self.folder.trying = None;
            self.preview();
        }
    }

    /// Whether the file that was just given another folder can't go there. Then everything stays as it was.
    fn cannot_go(&mut self, plan: &Plan) -> bool {
        if self.folder.tab != Tab::Sort {
            return false;
        }
        let Some((file, to)) = self.folder.trying.take() else { return false };
        let Some(skipped) = plan.skipped.iter().find(|skipped| skipped.path == file) else { return false };
        let to = if to.is_empty() { "this folder" } else { &to };
        self.notice = Some(format!("{} can't go to {to}: {}.", file_name(&file), skipped.reason));
        self.folder.chosen = self.folder.chosen_before.pop().unwrap_or_default();
        true
    }

    /// Every folder on screen and in the rules that a file could go to instead.
    fn other_folders(&self, file: &str) -> Vec<String> {
        let plan = self.folder.plan.iter().flat_map(|plan| &plan.operations).filter_map(target);
        let mut folders: BTreeMap<String, String> = BTreeMap::new();
        let config = self.sorta.config(Some(&self.folder.path), &Rules::Automatic).map(|document| document.config);
        // A rule with a date in its folder has no single one.
        let rules = config.iter().flat_map(|config| &config.rules).filter(|rule| !rule.trash && !rule.has_dates());
        for folder in plan.chain(rules.map(|rule| rule.folder.trim_matches('/'))) {
            folders.entry(folder.to_lowercase()).or_insert_with(|| folder.to_owned());
        }
        let now = self.folder_of(file).unwrap_or_else(|| file.rsplit_once('/').map_or("", |(folder, _)| folder));
        folders.remove(&now.to_lowercase());
        folders.into_values().collect()
    }

    pub fn open_file_menu(&mut self, file: &str, at: PointerPress) {
        let folders = if self.can_choose() { self.other_folders(file) } else { Vec::new() };
        self.folder.menu = Some(FileMenu { file: file.to_owned(), at, folders });
    }

    /// The line that gets the keyboard's attention when this file's line goes to another group.
    pub fn line_after(&self, file: &str) -> Option<String> {
        let plan = self.folder.plan.as_ref()?;
        let rows = &self.folder.rows;
        let here = rows.iter().position(|row| row.file(plan) == Some(file))?;
        let after = rows[here + 1..].iter().find(|row| row.file(plan).is_some());
        let line = after.or_else(|| rows[..here].iter().rev().find(|row| row.file(plan).is_some()))?;
        Some(line.key(plan))
    }

    /// `line` has the keyboard's attention now, or lost it.
    pub fn focus_line(&mut self, line: &str, focused: bool) {
        let current = &mut self.folder.current;
        if focused {
            *current = Some(line.to_owned());
        } else if current.as_deref() == Some(line) {
            *current = None;
        }
        self.folder.version += 1;
    }

    pub fn drag(&mut self, file: Option<&str>) {
        self.folder.dragged = file.map(str::to_owned);
        self.folder.over = None;
        self.folder.version += 1;
    }

    /// The file being dragged is over a line of this folder, or left that line.
    pub fn drag_over(&mut self, line: &str, folder: &str, here: bool) {
        let over = &mut self.folder.over;
        if here {
            *over = Some((line.to_owned(), folder.to_owned()));
        } else if over.as_ref().is_some_and(|(other, _)| other == line) {
            *over = None;
        }
        self.folder.version += 1;
    }

    // Looking at a file

    /// The file of the line that has the keyboard's attention.
    pub fn current_file(&self) -> Option<&str> {
        let (current, plan) = (self.folder.current.as_ref()?, self.folder.plan.as_ref()?);
        let row = self.folder.rows.iter().find(|row| row.key(plan) == *current)?;
        row.file(plan)
    }

    /// Shows what is in a file, without opening another program.
    pub fn look_at(&mut self, file: &str, tx: &mut Tx) {
        let path = self.place_of(file);
        if path.is_dir() {
            return;
        }
        if !sorta_core::is_here(&path) {
            self.notice = Some(match path.try_exists() {
                Ok(true) => format!("{} isn't on this computer, only in the cloud.", file_name(file)),
                _ => format!("{} isn't there any more.", file_name(file)),
            });
            return;
        }
        if cfg!(target_os = "macos") && tx.quick_look_path(&path).is_ok() {
            return;
        }
        self.show_look(file);
    }

    pub fn show_look(&mut self, file: &str) {
        let path = self.place_of(file);
        let size = path.metadata().ok().map(|meta| meta.len());
        self.look = Some(Look { file: file.to_owned(), size, picture: None, drawing: true });
        let file = file.to_owned();
        self.run(move |_, link| {
            let picture = pictures::draw(&path, pictures::LARGE);
            link.send(move |app| {
                if let Some(look) = app.look.as_mut().filter(|look| look.file == file) {
                    (look.picture, look.drawing) = (picture, false);
                }
            });
        });
    }

    /// Checks all of these changes, or unchecks them if they all were.
    pub fn check(&mut self, operations: &[usize]) {
        let folder = &mut self.folder;
        let Some(plan) = &folder.plan else { return };
        // Files that belong together are checked together.
        let sets: HashSet<&str> =
            operations.iter().filter_map(|i| plan.operations.get(*i)).map(|op| op.set(false)).collect();
        let chosen: Vec<_> = plan.operations.iter().filter(|op| sets.contains(op.set(false))).collect();
        if chosen.iter().any(|op| folder.unchecked.contains(&op.id)) {
            for op in chosen {
                folder.unchecked.remove(&op.id);
                folder.left_out.remove(&op.source);
            }
        } else {
            folder.unchecked.extend(chosen.iter().map(|op| op.id.clone()));
            folder.left_out.extend(chosen.iter().map(|op| op.source.clone()));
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
            Mode::Custom if plan.operations.iter().any(|op| op.kind != Kind::Move) => {
                format!("Change {}", files(count))
            }
            _ => format!("Move {}", files(count)),
        }
    }

    /// Whether the list on screen is what would happen now.
    pub fn is_ready(&self) -> bool {
        let mistaken = self.folder.tab == Tab::Rename && (self.rename.error.is_some() || self.rename.typing.is_some());
        self.folder.work.is_none() && !mistaken && self.selected() > 0
    }

    /// Makes the checked changes.
    pub fn apply(&mut self) {
        self.apply_with(|plan| plan);
    }

    /// Moves the checked copies to the Trash instead of setting them aside.
    pub fn trash_copies(&mut self) {
        self.apply_with(Plan::with_copies_in_trash);
    }

    fn apply_with(&mut self, prepare: fn(Plan) -> Plan) {
        if !self.is_ready() {
            return;
        }
        let Some(plan) = self.folder.plan.clone() else { return };
        let ids = plan.operations.iter().map(|op| op.id.clone()).filter(|id| !self.folder.unchecked.contains(id));
        let ids: HashSet<String> = ids.collect();
        let label = if plan.mode == Mode::Rename { "Renaming…" } else { "Moving…" };
        let plan = prepare(plan);
        self.change(label, move |sorta, job| sorta.apply(&plan, Some(&ids), job));
    }

    pub fn undo(&mut self, id: &str) {
        self.undo_changes(vec![id.to_owned()]);
    }

    /// Puts back what is left of these changes, newest first.
    pub fn undo_changes(&mut self, ids: Vec<String>) {
        if !self.is_applying() {
            self.change("Putting files back…", move |sorta, job| each(&ids, |id| put_back(sorta, id, None, job)));
        }
    }

    /// Puts one file of a change back. The others stay where they are.
    pub fn undo_file(&mut self, id: &str, file: &str) {
        if !self.is_applying() {
            let (id, file) = (id.to_owned(), file.to_owned());
            self.change("Putting files back…", move |sorta, job| put_back(sorta, &id, Some(&file), job));
        }
    }

    /// Hands files back to the rules that were put back or that the user moved.
    pub fn sort_changes_again(&mut self, ids: Vec<String>) {
        if !self.is_applying() {
            self.change("Sorting again…", move |sorta, job| each(&ids, |id| sorta.sort_again(id, None, job)));
        }
    }

    /// The same for one file, and what belongs to it.
    pub fn sort_file_again(&mut self, id: &str, file: &str) {
        if !self.is_applying() {
            let (id, file) = (id.to_owned(), file.to_owned());
            self.change("Sorting again…", move |sorta, job| sorta.sort_again(&id, Some(&file), job));
        }
    }

    /// Runs something that moves files. Only one runs at a time, and it is stopped only by its own button.
    fn change(&mut self, label: &str, work: impl FnOnce(&Sorta, &Job) -> Result<Record> + Send + 'static) {
        let cancel = self.start(label.to_owned());
        self.folder.request = u64::MAX;
        self.folder.finished = None;
        self.folder.show = None;
        self.history_note = None;
        self.run(move |sorta, link| {
            let progress = folder_reporter(link.clone(), u64::MAX);
            let result = work(sorta, &Job { cancelled: Some(&cancel), progress: Some(&progress) });
            link.send(move |app| app.changed(result));
        });
    }

    fn changed(&mut self, result: Result<Record>) {
        self.folder.work = None;
        self.folder.request = 0;
        self.history_note = result.as_ref().err().map(|e| match e.code == "cancelled" {
            true => "Stopped. Every file is back where it was.".to_owned(),
            false => sentence(e),
        });
        if let Ok(record) = &result {
            self.rename.forget_files();
            if record.mode == Mode::Sort {
                // The choice was for this move. Files that are still here keep theirs.
                let moved: HashSet<&str> = record.operations.iter().map(|op| op.source.as_str()).collect();
                self.folder.chosen.retain(|file, _| !moved.contains(file.as_str()));
                self.folder.chosen_before.clear();
            }
        }
        self.folder.show = result.as_ref().ok().and_then(|record| self.show_of(record));
        self.preview();
        let went_well = result.is_ok();
        match result {
            Ok(record) if !self.shows(&record) => {}
            Ok(record) => self.folder.finished = Some(Finished::change(record)),
            Err(e) if e.code == "cancelled" => self.folder.finished = self.history_note.clone().map(Finished::new),
            Err(_) => self.folder.error = self.history_note.clone(),
        }
        self.load_history();
        if let Some(next) = self.next_folder.take().filter(|_| went_well) {
            self.sort_from_outside(&[next]);
        }
    }

    /// Lets the toast go when it had its time, and moves the show on. Nobody sees them on another page.
    pub fn tick(&mut self, tx: &mut Tx) -> bool {
        if self.page != Page::Folder {
            self.folder.show = None;
            return false;
        }
        let toast = self.folder.finished.as_mut().is_some_and(|done| done.tick(tx));
        self.tick_show(tx) | toast
    }

    fn tick_show(&mut self, tx: &mut Tx) -> bool {
        let Some(show) = &mut self.folder.show else { return false };
        if self.still.get() || show.is_over(tx.clock()) {
            self.folder.show = None;
            tx.animated();
            return true;
        }
        let begins = !show.is_on();
        let changed = show.tick(tx.clock(), self.stage);
        // The next frame.
        tx.wake_at(tx.clock());
        if begins && !self.settings.seen_show {
            self.settings.seen_show = true;
            self.save_settings();
        }
        changed
    }

    /// The files of a plan or of a change that would be in its show.
    fn cast<'a>(&self, ops: impl Iterator<Item = &'a Operation>) -> Vec<show::Group> {
        let root = file_name(&self.folder.path.to_string_lossy()).to_owned();
        // A folder elsewhere goes by its own name.
        let name = |to| if sorta_core::is_elsewhere(to) { file_name(to) } else { to };
        let moves = ops
            .filter_map(|op| target(op).map(|to| (op.source.as_str(), if to.is_empty() { &root } else { name(to) })));
        show::cast(moves, !self.settings.seen_show)
    }

    /// The show for a change that was just made from the list on screen, before that is read again.
    fn show_of(&self, record: &Record) -> Option<Show> {
        let watching = self.page == Page::Folder && self.folder.tab == Tab::Sort && !self.still.get();
        if !watching || record.mode != Mode::Sort || self.stage[1] <= 0.0 || !self.shows(record) {
            return None;
        }
        // Where each file is in the list: on its own line, or behind the one of its closed folder.
        let plan = self.folder.plan.as_ref()?;
        let mut lines = HashMap::new();
        for (i, row) in self.folder.rows.iter().enumerate() {
            let middle = ROW_HEIGHT * (i as f32 + 0.5);
            match row {
                Row::Group { operations, .. } => {
                    lines.extend(operations.iter().map(|op| (plan.operations[*op].source.as_str(), middle)));
                }
                Row::Change(op) => _ = lines.insert(plan.operations[*op].source.as_str(), middle),
                _ => {}
            }
        }
        let cast = self.cast(record.operations.iter().filter(|op| lines.contains_key(op.source.as_str())));
        let first = !self.settings.seen_show;
        (!cast.is_empty()).then(|| Show::new(cast, &lines, &self.folder.portraits, self.stage, first))
    }

    pub fn end_show(&mut self) {
        self.folder.show = None;
    }

    /// Draws the few files that the show would have, larger than in the list, so that it can begin at once.
    fn draw_portraits(&mut self) {
        let Some(plan) = self.folder.plan.as_ref().filter(|plan| plan.mode == Mode::Sort) else { return };
        if self.still.get() {
            return;
        }
        let files = self.cast(plan.operations.iter()).into_iter().flat_map(|group| group.files);
        let files: Vec<String> = files.filter(|file| !self.folder.portraits.contains_key(file)).collect();
        if files.is_empty() {
            return;
        }
        let root = self.folder.path.clone();
        self.run(move |_, link| {
            for file in files {
                if let Some(picture) = pictures::draw(&root.join(&file), show::PICTURE) {
                    let root = root.clone();
                    link.send(move |app| {
                        if app.folder.path == root {
                            app.folder.portraits.insert(file, picture);
                        }
                    });
                }
            }
        });
    }

    /// New files were moved, by the watcher or because someone dropped them.
    pub fn arrived(&mut self, record: Record) {
        tray::bounce(self, record.dropped);
        self.load_history();
        if self.shows(&record) && self.folder.work.is_none() && self.selected_is_untouched() {
            self.preview();
            // News must not take away the way back from what the user just did.
            if !self.folder.finished.as_ref().is_some_and(Finished::is_fresh) {
                self.folder.finished = Some(Finished::arrival(&record));
            }
        }
    }

    /// The watcher can't do its work in this folder, or can again.
    pub fn watching_went(&mut self, path: PathBuf, trouble: Option<Trouble>) {
        match trouble.filter(|_| self.watched.contains(&path)) {
            Some(trouble) => {
                self.troubles.insert(path, trouble);
                // An interrupted change also keeps new files where they are, and the user decides about it.
                self.load_history();
            }
            None => {
                self.troubles.remove(&path);
            }
        }
    }

    /// Whether the record is about the folder on screen. Records have the real path, and the folder may
    /// have been opened through a link.
    fn shows(&self, record: &Record) -> bool {
        let root = record.folder();
        let root = Path::new(&*root);
        self.folder.path == root || dunce::canonicalize(&self.folder.path).is_ok_and(|path| path == root)
    }

    /// Whether reading the folder again would throw nothing away.
    fn selected_is_untouched(&self) -> bool {
        self.rename.names.is_empty() && self.rename.typing.is_none()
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
                    app.folder.finished = Some(Finished::new(text));
                }
                Err(e) => app.folder.error = Some(sentence(&e)),
            });
        });
    }

    // History

    pub fn open_history(&mut self) {
        self.page = Page::History;
        self.load_history();
    }

    pub fn load_history(&mut self) {
        let request = next_request();
        self.history_request = request;
        let opened = self.looked_at();
        self.run(move |sorta, link| {
            let interrupted = sorta.interrupted().unwrap_or_default();
            link.send(move |app| app.interrupted = interrupted);
            let past = sorta.look_back(SHOWN_CHANGES, &opened);
            link.send(move |app| {
                if app.history_request != request {
                    return;
                }
                match past {
                    Ok(past) => app.show_history(past),
                    Err(e) => app.history_note = Some(sentence(&e)),
                }
            });
        });
    }

    /// The changes whose files are on screen, or were.
    fn looked_at(&self) -> HashSet<String> {
        self.opened.union(&self.searched).cloned().collect()
    }

    fn show_history(&mut self, past: Vec<Past>) {
        self.entries = history::entries(&past);
        self.opened.retain(|key| self.entries.iter().any(|entry| entry.key == *key));
        self.history = Some(past);
        self.redraw_history();
    }

    fn redraw_history(&mut self) {
        let past = self.history.as_deref().unwrap_or_default();
        let words = self.finding.text.trim();
        if words.is_empty() {
            self.searched.clear();
            self.history_lines = history::lines(past, &self.entries, &self.opened);
        } else {
            self.history_lines = history::find(past, words);
            let found = self.history_lines.iter().filter_map(|line| match line {
                Line::Found((change, _)) => Some(&past[*change].record.id),
                _ => None,
            });
            let new: Vec<String> = found.filter(|id| !self.searched.contains(*id)).cloned().collect();
            if !new.is_empty() {
                self.searched.extend(new);
                self.load_history();
            }
        }
        self.history_version += 1;
    }

    /// Looks for files after someone typed.
    pub fn find_files(&mut self) {
        self.redraw_history();
    }

    /// Opens History at the files of one change.
    pub fn show_change(&mut self, id: &str) {
        self.finding = TextEdit::default();
        self.find_files();
        self.open_history();
        if !self.opened.contains(id) {
            self.toggle_entry(id);
        }
    }

    /// Lists the files of an entry, or hides them again. They are there at once, and what became of them
    /// follows when Sorta has looked.
    pub fn toggle_entry(&mut self, key: &str) {
        if !self.opened.remove(key) {
            self.opened.insert(key.to_owned());
            self.load_history();
        }
        self.redraw_history();
    }

    /// The files that were sorted today because they arrived or were dropped, newest first. A file that Sorta moved again since is listed once
    /// or, if that was done by hand, not at all.
    pub fn arrivals(&self) -> Vec<Arrival<'_>> {
        let zone = TimeZone::system();
        let today = Zoned::now().date();
        let arrived = |record: &Record| {
            (record.arrivals || record.dropped)
                && record.status == Status::Done
                && record.created_at.to_zoned(zone.clone()).date() == today
        };
        let past = self.history.iter().flatten().filter(|past| arrived(&past.record));
        past.flat_map(|past| {
            let files = past.record.operations.iter().zip(&past.files).enumerate();
            files.map(move |(index, (operation, file))| Arrival { past, index, record: &past.record, operation, file })
        })
        .filter(|arrival| !arrival.file.is_old_news && arrival.file.place != Place::MovedOn)
        .collect()
    }

    /// The same, with one line for a change of many files.
    pub fn today(&self) -> Vec<Today<'_>> {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let arrivals = self.arrivals();
        for arrival in &arrivals {
            *counts.entry(&arrival.record.id).or_default() += 1;
        }
        let mut lines = Vec::new();
        for arrival in arrivals {
            match counts.get_mut(arrival.record.id.as_str()) {
                Some(count) if *count >= MANY => {
                    lines.push(Today::Many { past: arrival.past, count: *count });
                    *count = 0;
                }
                Some(0) => {}
                _ => lines.push(Today::File(arrival)),
            }
        }
        lines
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

    /// Shows the rules for one folder, or the ones for all of them.
    pub fn open_rules(&mut self, root: Option<PathBuf>) {
        self.page = Page::Rules;
        self.rules.note = None;
        self.load_rules(root);
        self.find_own_rules();
    }

    /// Looks elsewhere, because a folder on a drive that is gone can take long to answer.
    fn find_own_rules(&self) {
        let folders: Vec<PathBuf> = self.settings.folders.iter().map(|folder| folder.path.clone()).collect();
        self.run(move |sorta, link| {
            let own = folders.into_iter().filter(|folder| sorta.has_own_rules(folder)).collect();
            link.send(move |app| app.rules.own = own);
        });
    }

    /// Lets the folder on the page have its own rules, which start as a copy.
    pub fn give_own_rules(&mut self) {
        let Some(root) = self.rules.root.clone() else { return };
        match self.sorta.give_own_rules(&root, &Rules::Automatic) {
            Ok(_) => self.open_rules(Some(root)),
            Err(e) => self.rules.error = Some(sentence(&e)),
        }
    }

    /// Makes the folder on the page follow the rules for all folders again.
    pub fn drop_own_rules(&mut self) {
        let Some(root) = self.rules.root.clone() else { return };
        match self.sorta.drop_own_rules(&root) {
            Ok(kept) => {
                self.open_rules(Some(root));
                self.rules.note = Some(format!("Its own rules are kept in {}.", short(&kept, &self.home)));
                self.preview_rules();
            }
            Err(e) => self.rules.error = Some(sentence(&e)),
        }
    }

    /// Shows what the changed rules would do.
    fn preview_rules(&mut self) {
        if self.folder.tab == Tab::Sort {
            self.preview();
        }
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

    /// Whether the page is about a folder without rules of its own.
    pub fn follows_all(&self) -> bool {
        self.rules.root.is_some() && self.rules.document.is_some() && !self.rules_are_local()
    }

    /// Whose rules these are, to show to people.
    pub fn rules_owner(&self) -> &str {
        let root = self.rules.root.as_ref().filter(|_| self.rules_are_local());
        root.and_then(|root| root.to_str()).map_or("all folders", file_name)
    }

    fn save_rules(&mut self, change: impl FnOnce(&mut Config)) -> Result<()> {
        let Some(document) = &self.rules.document else {
            return Err(Error::new("no_rules", "The rules could not be read"));
        };
        let mut config = document.config.clone();
        change(&mut config);
        self.sorta.save_rules(document, &config)?;
        self.load_rules(self.rules.root.clone());
        self.preview_rules();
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
            // From another page, it is for the folder on screen, if there is one.
            if self.page != Page::Rules {
                self.load_rules((self.page == Page::Folder).then(|| self.folder.path.clone()));
            } else if self.follows_all() {
                self.open_rules(None);
            }
            self.edit_rule(None, "", "");
        }
        self.try_rule();
    }

    pub fn change_rule(&mut self, index: usize) {
        let Some(rule) = self.rules.document.as_ref().and_then(|doc| doc.config.rules.get(index)).cloned() else {
            return;
        };
        self.edit_rule(Some(index), &rule.folder, &rule_words(&rule));
        let only_if = &rule.only_if;
        let asks = Ask::ALL.map(|ask| {
            let text = match ask {
                Ask::OlderThan => only_if.older_than.map(|age| age.to_string()),
                Ask::LargerThan => only_if.larger_than.map(|size| size.to_string()),
                Ask::SmallerThan => only_if.smaller_than.map(|size| size.to_string()),
                Ask::From => Some(only_if.from.join(", ")),
                Ask::Text => Some(only_if.text.join(", ")),
            };
            text.filter(|text| !text.is_empty()).map(|text| (ask, TextEdit::new(text)))
        });
        self.rule.asks = asks.into_iter().flatten().collect();
        self.rule.trash = rule.trash;
        self.rule.pattern = TextEdit::new(rule.names.pattern.map(|pattern| pattern.to_string()).unwrap_or_default());
        self.rule.clean = rule.names.clean;
        self.try_rule();
    }

    fn edit_rule(&mut self, index: Option<usize>, folder: &str, words: &str) {
        self.rule = RuleEditor {
            open: true,
            index,
            folder: TextEdit::new(folder),
            words: TextEdit::new(words),
            ..RuleEditor::default()
        };
    }

    pub fn close_rule(&mut self) {
        self.rule.search.store(true, Ordering::Relaxed);
        self.rule = RuleEditor::default();
    }

    fn edited_rule(&self) -> Result<Rule> {
        let mut rule = self.edited_question()?;
        rule.folder = self.rule.folder.text.trim().to_owned();
        rule.trash = self.rule.trash;
        rule.names = if rule.trash { Recipe::default() } else { self.rule_names()? };
        if !rule.trash && rule.folder.is_empty() {
            return Err(Error::new("invalid_config", "choose a folder for these files"));
        }
        rule.checked()
    }

    /// The part of the rule that says which files it is for.
    fn edited_question(&self) -> Result<Rule> {
        let mut only_if = Conditions::default();
        for (ask, edit) in &self.rule.asks {
            let text = edit.text.trim();
            if text.is_empty() {
                let title = ask.title().to_lowercase();
                return Err(Error::new("invalid_condition", format!("fill in \u{201c}{title}\u{201d}, or remove it")));
            }
            let words = || split_words(text).into_iter().map(str::to_owned).collect();
            match ask {
                Ask::OlderThan => only_if.older_than = Some(text.parse()?),
                Ask::LargerThan => only_if.larger_than = Some(text.parse()?),
                Ask::SmallerThan => only_if.smaller_than = Some(text.parse()?),
                Ask::From => only_if.from = words(),
                Ask::Text => only_if.text = words(),
            }
        }
        let old = self.rule.index.and_then(|i| self.rules.document.as_ref()?.config.rules.get(i));
        Ok(Rule {
            folder: "New folder".into(),
            matchers: Matcher::list(split_words(&self.rule.words.text))?,
            match_all: old.is_some_and(|old| old.match_all),
            priority: old.map_or(0, |old| old.priority),
            only_if,
            ..Rule::default()
        })
    }

    fn rule_names(&self) -> Result<Recipe> {
        let text = self.rule.pattern.text.trim();
        let pattern = if text.is_empty() { None } else { Some(Pattern::parse(text)?) };
        Ok(Recipe { clean: self.rule.clean, pattern, ..Recipe::default() })
    }

    pub fn add_rule_block(&mut self, block: Block) {
        insert_block(&mut self.rule.pattern, block);
        self.try_rule();
    }

    pub fn add_ask(&mut self, ask: Ask) {
        self.rule.asks.push((ask, TextEdit::default()));
        self.try_rule();
    }

    pub fn remove_ask(&mut self, ask: Ask) {
        self.rule.asks.retain(|(other, _)| *other != ask);
        self.try_rule();
    }

    /// Finds the files on screen that the rule would catch, and what it would call one of them. That can
    /// mean reading files, so it happens elsewhere.
    pub fn try_rule(&mut self) {
        self.rule.search.store(true, Ordering::Relaxed);
        self.rule.search = Arc::default();
        self.rule.error = None;
        let names = match self.rule_names() {
            _ if self.rule.trash => Recipe::default(),
            Ok(names) => names,
            Err(e) => {
                self.rule.error = Some(sentence(&e));
                Recipe::default()
            }
        };
        let rule = self.edited_question().and_then(Rule::checked);
        let (Some(plan), Ok(rule)) = (&self.folder.plan, rule) else {
            (self.rule.matches, self.rule.example) = (None, None);
            return;
        };
        let on_screen: Vec<String> =
            plan.operations.iter().map(|op| &op.source).chain(&plan.unmatched).cloned().collect();
        let (root, folder) = (self.folder.path.clone(), self.rule.folder.text.trim().to_owned());
        let search = self.rule.search.clone();
        self.run(move |sorta, link| {
            let job = Job { cancelled: Some(&search), progress: None };
            let Ok(found) = sorta.matches(&root, &on_screen, &rule, &job) else { return };
            let folder = if folder.is_empty() { &rule.folder } else { &folder };
            let example = found.first().filter(|_| !names.changes_nothing()).and_then(|file| {
                let name = sorta.example(&root, file, folder, &names).ok().flatten()?;
                Some((file_name(file).to_owned(), name))
            });
            let search = search.clone();
            link.send(move |app| {
                // Something else may have been typed since.
                if app.rule.open && Arc::ptr_eq(&app.rule.search, &search) {
                    app.rule.matches = Some(found.iter().map(|rel| file_name(rel).to_owned()).collect());
                    app.rule.example = example;
                }
            });
        });
    }

    pub fn save_rule(&mut self) {
        let index = self.rule.index;
        let result = self.edited_rule().and_then(|rule| {
            self.save_rules(|config| match index {
                Some(index) => config.replace(index, rule),
                None => config.add(rule),
            })
        });
        match result {
            Ok(()) => self.close_rule(),
            Err(e) => self.rule.error = Some(sentence(&e)),
        }
    }

    /// Puts a rule in another place. When two fit a file, the upper one wins.
    pub fn move_rule(&mut self, from: usize, to: usize) {
        if let Err(e) = self.save_rules(|config| config.move_rule(from, to)) {
            self.rules.error = Some(sentence(&e));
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
        self.agents = Agents::find(&self.home);
        if self.open_at_login.is_none() {
            self.run(|_, link| {
                let on = system::opens_at_login();
                link.send(move |app| app.open_at_login = Some(on));
            });
        }
    }

    /// Chooses the folder for dropped files from elsewhere.
    pub fn set_inbox(&mut self, path: PathBuf) {
        self.settings.inbox = Some(path);
        self.save_settings();
    }

    /// How long new files stay put in watched folders.
    pub fn set_wait(&mut self, seconds: u64) {
        self.settings.wait = seconds;
        self.save_settings();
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
        let home = self.home.clone();
        self.run(move |_, link| {
            let result = system::install_command(&home);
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

/// A path the way people write it, with `~` for their home folder.
fn short(path: &Path, home: &Path) -> String {
    let rest = path.strip_prefix(home).ok().filter(|_| cfg!(not(windows)));
    rest.map_or_else(|| path.display().to_string(), |rest| format!("~/{}", rest.display()))
}

fn next_request() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Passes progress on, but not more often than anyone can see.
fn folder_reporter(link: Link, request: u64) -> impl Fn(Progress) + Sync {
    reporter(link, move |app| app.folder.work.as_mut().filter(|_| app.folder.request == request))
}

pub fn reporter(
    link: Link,
    work: impl Fn(&mut App) -> Option<&mut Work> + Copy + Send + Sync + 'static,
) -> impl Fn(Progress) + Sync {
    let last = Mutex::new(Instant::now());
    move |progress| {
        let Ok(mut last) = last.lock() else { return };
        if last.elapsed() < Duration::from_millis(80) {
            return;
        }
        *last = Instant::now();
        link.send(move |app| {
            if let Some(work) = work(app) {
                (work.completed, work.total) = (progress.completed, progress.total);
            }
        });
    }
}

/// Puts back one file of a change, or all of them.
fn put_back(sorta: &Sorta, id: &str, file: Option<&str>, job: &Job) -> Result<Record> {
    let plan = sorta.undo_plan(id)?;
    let wanted = |rel: &str| file.is_none_or(|file| file == rel);
    // A photo and its video go back together.
    let sets: HashSet<&str> = plan.operations.iter().filter(|op| wanted(&op.source)).map(|op| op.set(true)).collect();
    let chosen = plan.operations.iter().filter(|op| sets.contains(op.set(true)));
    let chosen: HashSet<String> = chosen.map(|op| op.id.clone()).collect();
    if chosen.is_empty() {
        let skipped: Vec<_> = plan.skipped.iter().filter(|skipped| wanted(&skipped.path)).collect();
        let message = match skipped.as_slice() {
            [one] => format!("{} can't be put back: {}", file_name(&one.path), one.reason),
            _ => "None of these files are where Sorta left them".into(),
        };
        return Err(Error::new("nothing_to_undo", message));
    }
    let mut record = sorta.apply(&plan, Some(&chosen), job)?;
    if file.is_none() {
        record.skipped.extend(plan.skipped);
    }
    Ok(record)
}

/// Does something to several changes of one folder, and says what happened as if it were one.
fn each(ids: &[String], work: impl Fn(&str) -> Result<Record>) -> Result<Record> {
    let mut all: Option<Record> = None;
    let mut nothing = None;
    for id in ids {
        match (work(id), &mut all) {
            (Ok(record), None) => all = Some(record),
            (Ok(record), Some(all)) => {
                all.operations.extend(record.operations);
                all.skipped.extend(record.skipped);
            }
            // The ones before stay done.
            (Err(e), Some(_)) if e.code == "cancelled" => break,
            // Others may still have something.
            (Err(e), _) if matches!(&*e.code, "nothing_to_undo" | "nothing_to_sort" | "not_undoable") => {
                nothing = Some(e);
            }
            (Err(e), _) => return Err(e),
        }
    }
    all.ok_or_else(|| nothing.unwrap_or_else(|| Error::new("nothing_to_undo", "There is nothing to put back")))
}

/// Whether there are copies in the holding folder to delete.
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

/// What a rule looks for, on one line.
pub fn rule_question(rule: &Rule) -> String {
    let words = rule.matchers.iter().map(|matcher| matcher.text());
    let words = if rule.is_fallback() { vec!["Everything else".to_owned()] } else { words.collect() };
    let mut parts: Vec<String> = words.into_iter().chain(rule.only_if.describe()).collect();
    if rule.matchers.is_empty()
        && let Some(first) = parts.first_mut()
    {
        *first = format!("Anything {first}");
    }
    parts.join("  ")
}
