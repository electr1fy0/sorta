//! What the window shows and what every button does. Slow work runs on other threads and comes
//! back as messages, so nothing here waits for a disk.

use sorta_core::i18n::set_language;
use sorta_core::t;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jiff::Zoned;
use jiff::tz::TimeZone;
use rune::{Live, Pixels, PointerPress, TextEdit, Tx};
use rune_kit::shell::PaneState;
use rune_kit::shell::{Reorder, ReorderLanding};
use rune_kit::{SelectState, SortableState};
use sorta_core::conditions::Age;
use sorta_core::config::{Config, split_words};
use sorta_core::{
    ConfigDocument, Error, FileNow, Job, Mode, Operation, Past, Place, Plan, Progress, Record, Request, Result, Rules,
    Sorta, Status,
};

use crate::all::{All, Outcome};
use crate::app_icon;
use crate::back::Back;
use crate::builder::RuleEditor;
use crate::dropped::Drops;
use crate::finished::Finished;
use crate::global::Hotkey;
use crate::history::{self, Entry, Line};
use crate::jump::Jump;
use crate::lesson::Lesson;
use crate::pictures::{self, Pictures};
use crate::rows::{GroupIcon, Row, file_name, files, names, rows, target};
use crate::settings::{InstalledCommand, SavedFolder, Settings, Theme};
use crate::settings_window::SettingsWindow;
use crate::show::{self, Content, End, Line as ShowLine, Picture, ROW_HEIGHT, Show, Ticked, Trip, Turn};
use crate::skill;
use crate::system::{self, Trouble, Watched};
use crate::templates::Templates;
use crate::toy::Toy;
use crate::tray::HANDLE;
use crate::tray::{self, MenuBar};
use crate::update::Updates;

/// The pattern that stands for a file or folder inside `root`, and for nothing else if it is further down.
fn pattern_for(root: &Path, picked: &Path) -> Option<String> {
    // The picker may spell a folder another way than the list does, such as past a link.
    let real = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let picked = real(picked.parent()?).join(picked.file_name()?);
    let rel = picked.strip_prefix(real(root)).ok()?;
    let parts: Vec<String> = rel.iter().map(|part| literal(&part.to_string_lossy())).collect();
    let pattern = parts.join("/");
    // Spaces at either end of a pattern don't count, so one at the end of a name is any character.
    let kept = pattern.trim_end();
    let pattern = format!("{kept}{}", "?".repeat(pattern.chars().count() - kept.chars().count()));
    if pattern.is_empty() {
        None
    } else if pattern.starts_with(char::is_whitespace) {
        Some(format!("/{pattern}"))
    } else {
        Some(pattern)
    }
}

/// A name as a pattern that means only itself.
fn literal(name: &str) -> String {
    name.chars().flat_map(|c| matches!(c, '*' | '?' | '[' | '\\').then_some('\\').into_iter().chain([c])).collect()
}

/// Older changes are still in the command's history.
const SHOWN_CHANGES: usize = 2000;
/// How often the list fills in while files are read.
const FILL_IN: Duration = Duration::from_millis(600);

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
    /// What is waiting in every folder.
    All,
    Rules,
    History,
    Settings,
}

/// The steps of the first launch, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Hello,
    /// What else Sorta does, after the practice.
    More,
    Agents,
    Folder,
}

impl Step {
    pub const ALL: [Step; 4] = [Step::Hello, Step::More, Step::Agents, Step::Folder];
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
    },
}

/// From how many files on a change is one line.
const MANY: usize = 10;

/// The folder on screen.
#[derive(Default)]
pub struct Folder {
    pub path: PathBuf,
    pub plan: Option<Plan>,
    /// The list is from before the folder is read again, so nothing is moved by it.
    pub(crate) stale: bool,
    pub rows: Vec<Row>,
    /// Changes whenever the list has to be drawn again.
    pub version: u64,
    pub unchecked: HashSet<String>,
    /// The files of these, by path. They stay unticked when the folder is read again.
    pub left_out: HashSet<String>,
    /// Folders that someone chose instead of the proposed ones, by the file that leads its set.
    pub chosen: BTreeMap<String, String>,
    /// What `chosen` was before each of these choices, so they can be taken back.
    pub(crate) chosen_before: Vec<BTreeMap<String, String>>,
    /// The files of the last choice, by those that lead their sets, until it is clear that they can go there.
    pub(crate) trying: Option<(Vec<String>, String)>,
    /// The files that are selected, to go to another folder together. Ticking a file is something else.
    pub marked: HashSet<String>,
    /// The file that a selection with Shift starts from.
    pub(crate) anchor: Option<String>,
    /// The key of the line that has the keyboard's attention, if it is about a file.
    pub current: Option<String>,
    /// The files that Undo just put back, and for how many frames the list with them has been there.
    pub(crate) putting_back: Option<(HashSet<String>, usize)>,
    /// The file that is being dragged, and the line and folder that it is over.
    pub dragged: Option<String>,
    pub over: Option<(String, String)>,
    pub menu: Option<FileMenu>,
    pub toggled: HashSet<String>,
    pub work: Option<Work>,
    pub error: Option<String>,
    /// Why Sorta won't move anything here, and whether the user may insist.
    pub closed: Option<(String, bool)>,
    pub finished: Option<Finished>,
    /// No one has said yet how this folder should be sorted.
    pub asks: bool,
    /// It was said how, and there is no rule.
    pub ruleless: bool,
    /// The answer to that, until something is done with the list or the rules change.
    pub picked: Option<Option<usize>>,
    /// The files slipping into their folders, for a moment after a sort.
    pub show: Option<Show>,
    /// Results of an older request are ignored.
    pub(crate) request: u64,
}

impl Folder {
    /// Checks all of these changes, or unchecks them if they all were.
    pub fn check(&mut self, operations: &[usize]) {
        let folder = self;
        let Some(plan) = &folder.plan else { return }; // Files that belong together are checked together.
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

    /// Why there is no list to show.
    pub fn unreadable(&self) -> Option<&str> {
        let nothing = self.plan.is_none() && self.work.is_none() && self.closed.is_none();
        self.error.as_deref().filter(|_| nothing)
    }
}

/// Whether the system keeps Sorta out of a folder.
fn denied(folder: &Path) -> bool {
    std::fs::read_dir(folder).is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied)
}

/// What can be done with one file, next to its line.
pub struct FileMenu {
    pub file: String,
    pub at: PointerPress,
    /// The files that it is about: that one, or the selection that it is part of.
    pub files: Vec<String>,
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
    /// The folder whose rules these are. There is none while the list of folders is empty.
    pub root: Option<PathBuf>,
    pub document: Option<ConfigDocument>,
    /// What is typed under Never touch.
    pub ignore: TextEdit,
    /// The entry of Never touch that is being changed.
    pub editing_ignore: Option<String>,
    pub error: Option<String>,
    /// What just happened to the rules of a folder.
    pub note: Option<String>,
    pub picker: SelectState,
    /// The menu with what is rarely done to the rules is open.
    pub more: bool,
    /// The rule that is being dragged.
    pub sorting: SortableState,
    /// The page that the rules were opened from, which the way back leads to.
    pub from: Page,
}

pub struct App {
    pub sorta: Sorta,
    pub settings: Settings,
    pub sidebar: PaneState,
    pub page: Page,
    pub folder: Folder,
    pub all: All,
    /// Opens when the files that are being moved have arrived.
    pub next_folder: Option<PathBuf>,
    pub rules: RulesPage,
    pub rule: RuleEditor,
    /// The ⌘K bar.
    pub jump: Jump,
    /// The changes on their way were typed in the bar, which says how they went on any page.
    pub typed_sort: bool,
    /// The keys that open it from any app.
    pub hotkey: Hotkey,
    pub templates: Templates,
    /// The folder as it was, while someone looks.
    pub back: Option<Back>,
    /// How wide the slider of that page is.
    pub timeline_width: f32,
    pub history: Option<Vec<Past>>,
    /// What the history page has a line for.
    pub entries: Vec<Entry>,
    /// The entries whose files are listed, by key.
    pub opened: HashSet<String>,
    /// The folders in those whose files are listed, keys of [`history::Group`].
    pub opened_folders: HashSet<String>,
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
    pub pictures: Pictures,
    pub look: Option<Look>,
    /// Where the part of the page with the list is in the window, and the whole list, which can be scrolled.
    pub stage: [f32; 4],
    pub list_at: Live<[f32; 4]>,
    /// The system asks for less motion.
    pub still: Cell<bool>,
    /// When the page of the setup that moves was first drawn, and for how long it has been.
    pub(crate) shown_since: Option<f64>,
    pub elapsed: f64,
    /// A folder of the sidebar that is being dragged to another place.
    pub sidebar_order: Reorder,
    /// The folder of the sidebar whose icon is being picked, and where its row was pressed.
    pub icon_picker: Option<(PathBuf, PointerPress)>,
    /// The menu of a folder in the sidebar, and where it was asked for.
    pub folder_menu: Option<(PathBuf, PointerPress)>,
    /// Whether the window fills the screen, as last drawn.
    pub full_screen: Cell<bool>,
    /// What is typed to find an icon there.
    pub icon_search: TextEdit,
    /// The papers of "All sorted".
    pub toy: Toy,
    /// The fonts of the app's own have been added.
    pub has_fonts: bool,
    pub settings_note: Option<String>,
    pub settings_window: SettingsWindow,
    pub inbox_picker: SelectState,
    pub language_picker: SelectState,
    pub open_at_login: Option<bool>,
    /// The folders of agents that have the Sorta skill.
    pub skills: Vec<PathBuf>,
    pub changing_skill: bool,
    /// The list in Settings is long, so it is closed until asked for.
    pub shortcuts_shown: bool,
    pub home: PathBuf,
    #[cfg(test)]
    pub scene_home: Option<tempfile::TempDir>,
    pub watched: Watched,
    /// Watched folders whose new files aren't sorted now, and why.
    pub troubles: BTreeMap<PathBuf, Trouble>,
    pub menu_bar: MenuBar,
    pub drops: Drops,
    /// Someone is trying Sorta on made-up files.
    pub lesson: Option<Lesson>,
    pub updates: Updates,
    pub link: Link,
    inbox: Receiver<Message>,
}

/// Makes every rule of a folder look into subfolders.
fn include_subfolders(sorta: &Sorta, folder: &Path) -> Result<()> {
    if !folder.is_dir() {
        return Err(Error::new("invalid_root", t!("the folder isn't there now")));
    }
    let document = sorta.config(Some(folder), &Rules::Automatic)?;
    let mut config = document.config.clone();
    config.rules.iter_mut().for_each(|rule| rule.subfolders = true);
    sorta.save_rules(&document, &config).map(drop)
}

/// Makes every rule of a folder leave files alone that were used less than this long ago. A rule about age does
/// that already, and one that takes files that fit any condition would take more with another one.
fn ask_to_wait(sorta: &Sorta, folder: &Path, wait: Age) -> Result<()> {
    if !folder.is_dir() {
        return Err(Error::new("invalid_root", t!("the folder isn't there now")));
    }
    let document = sorta.config(Some(folder), &Rules::Automatic)?;
    let mut config = document.config.clone();
    for rule in &mut config.rules {
        let only_if = &mut rule.only_if;
        if !only_if.any && only_if.older_than.is_none() && only_if.unused_for.is_none() {
            only_if.unused_for = Some(wait);
        }
    }
    sorta.save_rules(&document, &config).map(drop)
}

impl App {
    pub fn new(sorta: Sorta, home: Option<PathBuf>) -> Self {
        let (messages, inbox) = channel();
        let settings = Settings::load(sorta.data_dir(), home.clone());
        let home = home.unwrap_or_default();
        let mut watched = Watched::default();
        watched.sort_renamed(settings.sort_renamed);
        watched.set(settings.watched());
        let mut app = App {
            sidebar: PaneState::new(220.0).range(180.0, 340.0),
            sidebar_order: Reorder::new().landing(ReorderLanding::HalfRow),
            page: if settings.setup_due { Page::Setup(Step::Hello) } else { Page::Welcome },
            folder: Folder::default(),
            all: All::default(),
            next_folder: None,
            rules: RulesPage {
                more: false,
                root: None,
                document: None,
                ignore: TextEdit::new(""),
                editing_ignore: None,
                error: None,
                note: None,
                picker: SelectState::default(),
                sorting: SortableState::default(),
                from: Page::default(),
            },
            rule: RuleEditor::default(),
            jump: Jump::default(),
            typed_sort: false,
            hotkey: Hotkey::new(&settings),
            templates: Templates::default(),
            back: None,
            timeline_width: 0.0,
            history: None,
            entries: Vec::new(),
            opened: HashSet::new(),
            opened_folders: HashSet::new(),
            finding: TextEdit::default(),
            searched: HashSet::new(),
            history_lines: Vec::new(),
            history_version: 0,
            history_request: 0,
            notice: None,
            history_note: None,
            interrupted: Vec::new(),
            pictures: Pictures::default(),
            look: None,
            stage: [0.0; 4],
            list_at: Live::new([0.0; 4]),
            still: Cell::new(false),
            shown_since: None,
            elapsed: 0.0,
            icon_picker: None,
            folder_menu: None,
            full_screen: Cell::new(false),
            icon_search: TextEdit::default(),
            toy: Toy::default(),
            has_fonts: false,
            settings_note: None,
            settings_window: SettingsWindow::default(),
            inbox_picker: SelectState::default(),
            language_picker: SelectState::default(),
            open_at_login: None,
            skills: Vec::new(),
            changing_skill: false,
            shortcuts_shown: false,
            home,
            #[cfg(test)]
            scene_home: None,
            watched,
            troubles: BTreeMap::new(),
            menu_bar: MenuBar::default(),
            drops: Drops::default(),
            lesson: None,
            updates: Updates::default(),
            link: Link { messages, waker: Arc::default() },
            inbox,
            settings,
            sorta,
        };
        app.update_rules();
        app
    }

    /// Up to v0.10.0, folders could share one set of rules. Each gets a copy, so that a change to one never means
    /// another. The shared file stays, for an older version.
    ///
    /// A folder could also include subfolders for all of its rules. Then each of them does so now.
    ///
    /// Up to v0.11.1, Settings had a time that every new file stayed put. Each rule of the folders asks for it now.
    fn update_rules(&mut self) {
        let wait = Age::of_seconds(self.settings.wait);
        let is_shared = !self.settings.setup_due && self.sorta.global_config_path().is_file();
        let folders: Vec<(PathBuf, bool)> =
            self.settings.folders.iter().map(|folder| (folder.path.clone(), folder.subfolders)).collect();
        if !is_shared && wait.is_none() && !folders.iter().any(|(_, subfolders)| *subfolders) {
            return;
        }
        // A folder on a drive that is gone can take long to answer. It goes by the same rules until it is back.
        self.run(move |sorta, link| {
            let mut all_wait = true;
            for (folder, subfolders) in folders {
                if is_shared && !sorta.has_own_rules(&folder) {
                    let _ = sorta.give_own_rules(&folder, &Rules::Automatic);
                }
                if let Some(wait) = wait {
                    all_wait &= ask_to_wait(sorta, &folder, wait).is_ok();
                }
                if subfolders && include_subfolders(sorta, &folder).is_ok() {
                    link.send(move |app| app.let_rules_decide(&folder));
                }
            }
            // A folder that isn't there now gets it at a later start.
            if wait.is_some() && all_wait {
                link.send(|app| {
                    app.settings.wait = 0;
                    app.save_settings();
                });
            }
        });
    }

    /// The rules of a folder say now whether they look into subfolders.
    fn let_rules_decide(&mut self, folder: &Path) {
        if let Some(saved) = self.settings.folder_mut(folder) {
            saved.subfolders = false;
        }
        self.save_settings();
        if self.folder.path == folder && !self.is_applying() {
            self.preview();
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

    /// Waits for the page that looks back, for tests and pictures.
    #[cfg(any(test, debug_assertions))]
    pub fn settle_past(&mut self) {
        while self.back.as_ref().is_some_and(|back| back.rewind.is_none()) {
            match self.inbox.recv_timeout(Duration::from_secs(20)) {
                Ok(message) => message(self),
                Err(_) => panic!("the past was never read"),
            }
        }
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
        while self.folder.work.is_some() || self.changing_skill || self.drops.is_busy() || self.jump.working {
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
                app.folder.error = Some(t!("This computer is too busy to start that.").into());
            });
        }
    }

    pub fn save_settings(&mut self) {
        self.settings_note = self.settings.save(self.sorta.data_dir()).err().map(|e| e.to_string());
        // The made-up folder must not take the place of the watched ones.
        if self.lesson.is_none() {
            self.watched.set(self.settings.watched());
            self.troubles.retain(|path, _| self.watched.contains(path));
        }
    }

    // The first launch

    pub fn set_step(&mut self, step: Step) {
        self.settings_note = None;
        (self.shown_since, self.elapsed) = (None, 0.0);
        self.skills = skill::find(&self.home);
        // The setup is in Sorta's window, also when it is run again from the window with Settings.
        if self.settings_window.is_open() && !matches!(self.page, Page::Setup(_)) {
            self.settings_window.before_setup = self.page;
            self.page = Page::Setup(step);
            self.close_settings_window();
            crate::tray::show();
        }
        self.page = Page::Setup(step);
    }

    /// Whether the user came back to the setup from Settings. Nothing is reset for that.
    pub fn repeats_setup(&self) -> bool {
        matches!(self.page, Page::Setup(_)) && !self.settings.setup_due
    }

    /// Never shows the first launch again. Any folder that opens ends it too.
    pub fn end_setup(&mut self) {
        if self.repeats_setup() {
            // With Settings in a window of its own, Sorta's goes back to the page it had.
            if crate::settings_window::offered().is_some() {
                self.page = self.settings_window.before_setup;
            }
            self.open_settings();
        } else if self.settings.setup_due {
            self.settings.setup_due = false;
            self.save_settings();
            self.page = Page::Welcome;
        }
    }

    /// Copies the prompt that makes an agent add the skill, and installs the command that it needs.
    pub fn copy_skill_prompt(&mut self, tx: &mut Tx) {
        tx.copy(skill::prompt());
        self.change_skill(|home| {
            let mut note = t!("Copied. Paste it into your agent.").to_owned();
            let command = if system::has_command(home) {
                None
            } else {
                let command = system::install_command(home).map_err(|e| t!("Copied the prompt. {error}", error = e))?.0;
                note.push(' ');
                note += &t!("The sorta command, which it needs, is now in {path}.", path = short(&command.path, home));
                Some(command)
            };
            Ok((command, note))
        });
    }

    pub fn remove_skill(&mut self) {
        self.change_skill(|home| skill::remove(home).map(|()| (None, t!("Removed the skill.").into())));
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
                app.skills = skill::find(&app.home);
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
        if self.lesson.is_some() && !self.is_practice(&path) {
            self.end_lesson();
            // Files are still on their way there.
            if self.lesson.is_some() {
                return;
            }
        }
        // The page with all folders waits for its files to arrive.
        if self.page == Page::All && self.is_applying() {
            return;
        }
        self.remember_folder(&path);
        self.end_setup();
        self.page = Page::Folder;
        self.back = None;
        if self.folder.path != path || self.folder.plan.is_none() {
            if self.is_applying() {
                return;
            }
            self.stop();
            self.folder = Folder { path, request: self.folder.request, ..Default::default() };
            self.preview();
        }
    }

    /// Gives a folder of the sidebar another icon.
    pub fn set_folder_icon(&mut self, path: &Path, icon: &str) {
        if let Some(folder) = self.settings.folder_mut(path) {
            folder.icon = Some(icon.to_owned());
            self.save_settings();
        }
    }

    /// Gives the icon of a folder another line color, or none.
    pub fn set_folder_color(&mut self, path: &Path, color: Option<&str>) {
        if let Some(folder) = self.settings.folder_mut(path) {
            folder.color = color.map(str::to_owned);
            self.save_settings();
        }
    }

    /// Speaks another language from now on. Empty is the system's.
    pub fn set_app_language(&mut self, code: String) {
        self.settings.language = Some(code).filter(|code| !code.is_empty());
        set_language(self.settings.language());
        self.save_settings();
        // What is on screen was worded in the old one.
        (self.notice, self.history_note, self.rules.note, self.folder.finished) = (None, None, None, None);
        self.history_version += 1;
        self.refresh();
        if self.lesson.is_none() {
            self.load_templates();
        }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.settings.theme = theme;
        self.save_settings();
        // Also the frame of each window, and the glass of the menu bar's.
        if let Some(handle) = HANDLE.get() {
            handle.set_color_scheme(theme.scheme());
        }
    }

    /// Draws what is on or chosen in another color.
    pub fn set_accent(&mut self, accent: &str) {
        self.settings.accent = Some(accent).filter(|key| *key != crate::view::accent::USUAL).map(str::to_owned);
        self.save_settings();
    }

    /// Shows another icon of Sorta's in the Dock or on the taskbar.
    pub fn set_app_icon(&mut self, key: &str) {
        self.settings.app_icon = Some(key).filter(|key| *key != app_icon::CHOICES[0].key).map(str::to_owned);
        self.save_settings();
        app_icon::show(Some(key));
    }

    /// Writes the menus again, for what they now say about full screen.
    pub fn name_full_screen(&mut self) {
        if let Some(handle) = crate::tray::HANDLE.get()
            && let Err(e) = handle.set_menu(crate::shortcuts::menu(self.full_screen.get()))
        {
            eprintln!("Couldn't change the menus: {e}");
        }
    }

    /// Takes back what was picked for a folder's icon.
    pub fn usual_folder_icon(&mut self, path: &Path) {
        if let Some(folder) = self.settings.folder_mut(path) {
            (folder.icon, folder.color) = (None, None);
            self.save_settings();
        }
        self.icon_picker = None;
    }

    /// Puts a folder in the list, without watching it.
    pub fn remember_folder(&mut self, path: &Path) {
        if self.settings.folder(path).is_none() {
            self.settings.folders.push(SavedFolder { path: path.to_owned(), ..Default::default() });
            self.save_settings();
        }
    }

    /// Puts a folder of the sidebar in another place in the list.
    pub fn move_folder(&mut self, from: usize, to: usize) {
        let folders = &mut self.settings.folders;
        if from != to && from < folders.len() && to < folders.len() {
            let folder = folders.remove(from);
            folders.insert(to, folder);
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
            self.rules.root = None;
            self.open_rules(None);
        }
        if self.folder.path == path && !self.is_applying() {
            self.stop();
            self.folder = Folder { request: self.folder.request, ..Default::default() };
            if self.page == Page::Folder {
                self.page = Page::Welcome;
            }
        }
        if self.page == Page::All {
            self.refresh();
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
        if self.is_practice(path) {
            self.lesson_watches(on);
        }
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

    /// Whether files are being moved, which must not be stopped by a click elsewhere.
    pub fn is_applying(&self) -> bool {
        self.folder.work.is_some() && self.folder.request == u64::MAX
    }

    pub(crate) fn stop(&mut self) {
        if let Some(work) = self.folder.work.take() {
            work.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn cancel(&mut self) {
        if let Some(work) = &mut self.folder.work {
            work.cancel.store(true, Ordering::Relaxed);
            work.label = t!("Stopping…").into();
        }
    }

    pub(crate) fn start(&mut self, label: String) -> Arc<AtomicBool> {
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
        let name = file_name(&self.folder.path.to_string_lossy()).to_owned();
        let label = t!("Looking through {name}…", name = name);
        let request = Request {
            root: self.folder.path.clone(),
            rules: Rules::Automatic,
            folders: self.folder.chosen.clone(),
            // What can be said without reading inside files comes first.
            quick: true,
            ..Request::default()
        };
        let cancel = self.start(label);
        self.folder.stale = self.folder.plan.is_some();
        self.run(move |sorta, link| {
            let progress = folder_reporter(link.clone(), request_number);
            let job = Job { cancelled: Some(&cancel), progress: Some(&progress) };
            let asks = !sorta.has_own_rules(&request.root);
            let ruleless = sorta.has_no_rules(&request.root);
            let result = plan_in_steps(sorta, request, &job, |plan| {
                // A folder that is asked about shows no list, not even half of one.
                if !asks {
                    link.send(move |app| app.show_so_far(request_number, plan));
                }
            });
            link.send(move |app| {
                if app.folder.request != request_number {
                    return;
                }
                app.folder.work = None;
                app.folder.ruleless = ruleless;
                match result {
                    Ok(_) if asks => {
                        app.folder.asks = true;
                        app.load_templates();
                        app.show(None);
                    }
                    // The list is the one from before the choice, which is what holds now.
                    Ok(plan) if app.cannot_go(&plan) => app.folder.stale = false,
                    Ok(plan) => {
                        app.folder.asks = false;
                        app.show(Some(plan));
                    }
                    // Stopped before anything new was there.
                    Err(e) if e.code == "cancelled" && app.folder.stale => {
                        app.show(None);
                        app.folder.error = Some(t!("Not read yet").into());
                    }
                    Err(e) if e.code == "cancelled" => {}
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
                            Ok(false) => t!("It was moved, renamed or deleted, or its disk isn't connected.").into(),
                            // The path of the rules file and a number from the system say nothing to most people.
                            _ if denied(&app.folder.path) => match cfg!(target_os = "macos") {
                                true => t!("New files stay where they are. Allow Sorta in System Settings, Privacy & Security, Files & Folders. If it is already on there, turn it off and on again.").into(),
                                false => t!("New files stay where they are until your account may open this folder.").into(),
                            },
                            _ => sentence(&e),
                        });
                    }
                }
            });
        });
    }

    /// Shows the files that are settled while the others are still being read.
    fn show_so_far(&mut self, request: u64, plan: Plan) {
        let Some(work) = &mut self.folder.work else { return };
        if self.folder.request != request {
            return;
        }
        let waiting = plan.pending.len();
        work.label = t!("Reading inside {files}…", files = files(waiting));
        self.show(Some(plan));
    }

    fn show(&mut self, plan: Option<Plan>) {
        let folder = &mut self.folder;
        // Someone who unticks a file and then moves the others, or goes on typing a pattern, still wants it left out.
        let left_out = plan.iter().flat_map(|plan| &plan.operations).filter(|op| folder.left_out.contains(&op.source));
        let unchecked = left_out.map(|op| op.id.clone()).collect();
        folder.unchecked = unchecked;
        folder.plan = plan;
        folder.stale = false;
        self.pictures.look_again();
        self.redraw_rows();
        self.look_ahead();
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
        self.folder.plan.is_some() && !self.is_applying()
    }

    /// Lets a file go to another folder this one time, with the files that belong to it. An empty folder is
    /// the one on screen. Nothing moves before the button is pressed.
    pub fn choose_folder(&mut self, file: &str, to: &str) {
        self.choose_folders(&[file.to_owned()], to);
    }

    /// The same for several files at once, as one choice.
    pub fn choose_folders(&mut self, files: &[String], to: &str) {
        if !self.can_choose() {
            return;
        }
        let going: Vec<&String> = files.iter().filter(|file| self.folder_of(file) != Some(to)).collect();
        if going.is_empty() {
            return;
        }
        let folder = &mut self.folder;
        let plan = folder.plan.iter().flat_map(|plan| &plan.operations);
        folder.chosen_before.push(folder.chosen.clone());
        let mut sets = Vec::new();
        for file in going {
            let set = plan.clone().find(|op| op.source == *file).map_or(file.as_str(), |op| op.set(false)).to_owned();
            for op in plan.clone().filter(|op| op.set(false) == set) {
                // Someone who puts a file somewhere wants it to go there.
                folder.left_out.remove(&op.source);
            }
            folder.left_out.remove(file);
            folder.chosen.insert(set.clone(), to.to_owned());
            sets.push(set);
        }
        folder.trying = Some((sets, to.to_owned()));
        // They are elsewhere in the list now, maybe out of sight.
        folder.marked.clear();
        folder.anchor = None;
        folder.version += 1;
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

    /// Whether a file that was just given another folder can't go there. Then everything stays as it was.
    fn cannot_go(&mut self, plan: &Plan) -> bool {
        let Some((files, to)) = self.folder.trying.take() else { return false };
        let Some(skipped) = plan.skipped.iter().find(|skipped| files.contains(&skipped.path)) else { return false };
        let to = if to.is_empty() { t!("this folder") } else { &to };
        let name = file_name(&skipped.path);
        self.notice =
            Some(t!("{name} can't go to {folder}: {reason}.", name = name, folder = to, reason = skipped.reason));
        self.folder.chosen = self.folder.chosen_before.pop().unwrap_or_default();
        true
    }

    // Selecting several files

    /// The files on screen that can be selected, from the top.
    fn selectable(&self) -> Vec<&str> {
        let Some(plan) = &self.folder.plan else { return Vec::new() };
        let can = |row: &&Row| match row {
            Row::Change(_) => plan.mode != Mode::Rename,
            Row::Unmatched(_) | Row::Skipped(_) => true,
            _ => false,
        };
        self.folder.rows.iter().filter(can).filter_map(|row| row.file(plan)).collect()
    }

    /// The selected files that are on screen, from the top. One in a closed group is left alone.
    pub fn marked_files(&self) -> Vec<String> {
        let marked = &self.folder.marked;
        self.selectable().into_iter().filter(|file| marked.contains(*file)).map(str::to_owned).collect()
    }

    /// What goes along when this file is dragged or sent from its menu: the selection, if it is part of it.
    pub fn with_marked(&self, file: &str) -> Vec<String> {
        if self.folder.marked.contains(file) { self.marked_files() } else { vec![file.to_owned()] }
    }

    /// How many files and folders move when these do, counting those that belong to them.
    pub fn moving_with(&self, files: &[String]) -> (usize, usize) {
        let ops = self.folder.plan.iter().flat_map(|plan| &plan.operations);
        let taken: HashSet<&str> =
            ops.clone().filter(|op| files.contains(&op.source)).map(|op| op.set(false)).collect();
        let alone = files.iter().filter(|file| !ops.clone().any(|op| op.source == **file)).count();
        let (folders, others): (Vec<_>, Vec<_>) =
            ops.filter(|op| taken.contains(op.set(false))).partition(|op| op.folder);
        (others.len() + alone, folders.len())
    }

    /// A plain click: only this file.
    pub fn mark_one(&mut self, file: &str) {
        self.folder.marked = HashSet::from([file.to_owned()]);
        self.folder.anchor = Some(file.to_owned());
        self.folder.version += 1;
    }

    /// A click with Command or Ctrl: adds this file, or takes it out.
    pub fn mark_or_unmark(&mut self, file: &str) {
        if !self.folder.marked.remove(file) {
            self.folder.marked.insert(file.to_owned());
        }
        self.folder.anchor = Some(file.to_owned());
        self.folder.version += 1;
    }

    /// A click with Shift: everything from the anchor to this file. `add` keeps what was selected before.
    pub fn mark_to(&mut self, file: &str, add: bool) {
        let files = self.selectable();
        let anchor = self.folder.anchor.as_deref().filter(|anchor| files.contains(anchor)).unwrap_or(file);
        let place = |wanted: &str| files.iter().position(|file| *file == wanted);
        let (Some(from), Some(to)) = (place(anchor), place(file)) else { return };
        let anchor = anchor.to_owned();
        let range: Vec<String> = files[from.min(to)..=from.max(to)].iter().map(|file| (*file).to_owned()).collect();
        if !add {
            self.folder.marked.clear();
        }
        self.folder.marked.extend(range);
        self.folder.anchor = Some(anchor);
        self.folder.version += 1;
    }

    /// Shift with an arrow: selects up to the next file, and returns the key of its line.
    pub fn mark_next(&mut self, file: &str, down: bool) -> Option<String> {
        let files = self.selectable();
        let here = files.iter().position(|other| *other == file)?;
        let next = if down { here + 1 } else { here.checked_sub(1)? };
        let next = (*files.get(next)?).to_owned();
        if self.folder.anchor.is_none() || self.folder.marked.is_empty() {
            self.folder.anchor = Some(file.to_owned());
        }
        self.mark_to(&next, false);
        let plan = self.folder.plan.as_ref()?;
        let row = self.folder.rows.iter().find(|row| row.file(plan) == Some(&next))?;
        Some(row.key(plan))
    }

    /// Whether there was a selection to clear.
    pub fn unmark(&mut self) -> bool {
        let had = !self.folder.marked.is_empty();
        self.folder.marked.clear();
        self.folder.anchor = None;
        self.folder.version += 1;
        had
    }

    /// Every folder on screen and in the rules that a file could go to instead.
    fn other_folders(&self, file: &str) -> Vec<String> {
        let plan = self.folder.plan.iter().flat_map(|plan| &plan.operations).filter_map(target);
        let mut folders: BTreeMap<String, String> = BTreeMap::new();
        let config = self.sorta.config(Some(&self.folder.path), &Rules::Automatic).map(|document| document.config);
        // A rule with a date in its folder has no single one.
        let rules = config
            .iter()
            .flat_map(|config| &config.rules)
            .filter(|rule| !rule.trash && !rule.compress && !rule.has_dates());
        for folder in plan.chain(rules.map(|rule| rule.folder.trim_matches('/'))) {
            folders.entry(folder.to_lowercase()).or_insert_with(|| folder.to_owned());
        }
        let now = self.folder_of(file).unwrap_or_else(|| file.rsplit_once('/').map_or("", |(folder, _)| folder));
        folders.remove(&now.to_lowercase());
        folders.into_values().collect()
    }

    pub fn open_file_menu(&mut self, file: &str, at: PointerPress) {
        // A menu outside the selection is about that file alone.
        if !self.folder.marked.contains(file) {
            self.unmark();
        }
        let files = self.with_marked(file);
        let mut folders = BTreeMap::new();
        if self.can_choose() {
            for file in &files {
                folders.extend(self.other_folders(file).into_iter().map(|folder| (folder.to_lowercase(), folder)));
            }
        }
        let folders = folders.into_values().collect();
        self.folder.menu = Some(FileMenu { file: file.to_owned(), at, files, folders });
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
        if self.page == Page::All {
            return self.all.current_path.as_deref();
        }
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
                Ok(true) => t!("{name} isn't on this computer, only in the cloud.", name = file_name(file)),
                _ => t!("{name} isn't there any more.", name = file_name(file)),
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
        self.folder.check(operations);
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
            Mode::Rename => t!("Rename {files}", files = files(count)),
            _ => {
                // Folders that rules move are counted as folders.
                let ticked = plan.operations.iter().filter(|op| !self.folder.unchecked.contains(&op.id));
                t!("Move {files}", files = crate::rows::items(ticked))
            }
        }
    }

    /// Whether the files on screen can be changed now. While some are still being read, the others can: a
    /// plan has no changes for a file until it is sure.
    pub fn is_ready(&self) -> bool {
        !self.folder.stale && (self.folder.work.is_none() || self.is_reading()) && self.selected() > 0
    }

    /// Whether the list is up, but files are still being read for it.
    pub fn is_reading(&self) -> bool {
        let waiting = self.folder.plan.as_ref().is_some_and(|plan| !plan.pending.is_empty());
        waiting && !self.folder.stale && self.folder.work.is_some() && !self.is_applying()
    }

    /// Makes the checked changes.
    pub fn apply(&mut self) {
        if !self.is_ready() {
            return;
        }
        let Some(plan) = self.folder.plan.clone() else { return };
        let ids = plan.operations.iter().map(|op| op.id.clone()).filter(|id| !self.folder.unchecked.contains(id));
        let ids: HashSet<String> = ids.collect();
        let label = if plan.mode == Mode::Rename { t!("Renaming…") } else { t!("Moving…") };
        self.change(label, move |sorta, job| sorta.apply(&plan, Some(&ids), job));
    }

    /// Makes the changes of a plan from the rule builder, except to the files in `left_out`. The plan is in the list
    /// until the folder is read again, so that the show can start from it.
    pub fn apply_plan(&mut self, plan: Plan, left_out: HashSet<String>) {
        if self.is_applying() {
            return;
        }
        self.stop();
        let before = std::mem::replace(&mut self.folder.left_out, left_out);
        self.show(Some(plan));
        self.folder.left_out = before;
        self.apply();
    }

    pub fn undo(&mut self, id: &str) {
        self.undo_changes(vec![id.to_owned()]);
    }

    /// Puts back what is left of these changes, newest first. They can be of several folders, and one that
    /// can't be reached doesn't keep the others waiting.
    pub fn undo_changes(&mut self, ids: Vec<String>) {
        if self.is_applying() || ids.is_empty() {
            return;
        }
        let label = t!("Putting files back…").to_owned();
        let cancel = self.begin(label);
        self.run(move |sorta, link| {
            let progress = folder_reporter(link.clone(), u64::MAX);
            let job = Job { cancelled: Some(&cancel), progress: Some(&progress) };
            let records = sorta.records(None).unwrap_or_default();
            let folder = |id: &str| records.iter().find(|r| r.id == id).map(|r| r.folder().into_owned());
            // Changes of one folder are said as one.
            let mut folders: Vec<(Option<String>, Vec<String>)> = Vec::new();
            for id in ids {
                let folder = folder(&id);
                match folders.iter_mut().find(|(other, _)| *other == folder) {
                    Some((_, ids)) => ids.push(id),
                    None => folders.push((folder, vec![id])),
                }
            }
            if let [(_, ids)] = folders.as_slice() {
                let result = each(ids, |id| put_back(sorta, id, None, &job));
                link.send(move |app| app.changed(result));
                return;
            }
            let mut outcome = Outcome::default();
            for (folder, ids) in &folders {
                let name = folder.as_deref().map_or("?", file_name);
                outcome.add(name, each(ids, |id| put_back(sorta, id, None, &job)));
                if outcome.cancelled {
                    break;
                }
            }
            link.send(move |app| app.changed_many(outcome));
        });
    }

    /// Puts one file of a change back. The others stay where they are.
    /// Opens the rule that moved a file in the builder, or the folder's rules if it isn't among them any more.
    pub fn open_rule_behind(&mut self, id: &str, file: &str) {
        let records = self.history.iter().flatten().map(|past| &past.record);
        let found = records.filter(|record| record.id == id).find_map(|record| {
            let op = record.operations.iter().find(|op| op.destination == file)?;
            let then = sorta_core::rule_behind(&record.rules, &record.operations, op)?;
            Some((PathBuf::from(record.folder().into_owned()), then))
        });
        let Some((folder, then)) = found else { return };
        self.open_rules(Some(folder));
        let rules = self.rules.document.as_ref().map(|document| document.config.rules.as_slice());
        if let Some(index) = rules.and_then(|rules| crate::history::rule_now(rules, &then)) {
            self.change_rule(index);
        }
    }

    pub fn undo_file(&mut self, id: &str, file: &str) {
        if !self.is_applying() {
            let (id, file) = (id.to_owned(), file.to_owned());
            self.change(t!("Putting files back…"), move |sorta, job| put_back(sorta, &id, Some(&file), job));
        }
    }

    /// Hands files back to the rules that were put back or that the user moved.
    pub fn sort_changes_again(&mut self, ids: Vec<String>) {
        if !self.is_applying() {
            let cancel = self.begin(t!("Sorting again…").to_owned());
            self.run(move |sorta, link| {
                let progress = folder_reporter(link.clone(), u64::MAX);
                let job = Job { cancelled: Some(&cancel), progress: Some(&progress) };
                // The newest first, which is how they are taken back.
                let made = std::cell::RefCell::new(Vec::new());
                let result = each(&ids, |id| {
                    let record = sorta.sort_again(id, None, &job)?;
                    if record.can_undo() {
                        made.borrow_mut().insert(0, record.id.clone());
                    }
                    Ok(record)
                });
                let made = made.into_inner();
                link.send(move |app| {
                    app.changed(result);
                    // One Undo takes back all of them, not only the first.
                    if let Some(finished) = app.folder.finished.as_mut().filter(|_| made.len() > 1) {
                        finished.undo = made;
                    }
                });
            });
        }
    }

    /// The same for one file, and what belongs to it.
    pub fn sort_file_again(&mut self, id: &str, file: &str) {
        if !self.is_applying() {
            let (id, file) = (id.to_owned(), file.to_owned());
            self.change(t!("Sorting again…"), move |sorta, job| sorta.sort_again(&id, Some(&file), job));
        }
    }

    /// Runs something that moves files. Only one runs at a time, and it is stopped only by its own button.
    fn change(&mut self, label: &str, work: impl FnOnce(&Sorta, &Job) -> Result<Record> + Send + 'static) {
        self.change_then(label, move |sorta, job| (work(sorta, job), Vec::new()));
    }

    /// The same, for work whose toast offers to take these undos back.
    fn change_then(
        &mut self,
        label: &str,
        work: impl FnOnce(&Sorta, &Job) -> (Result<Record>, Vec<String>) + Send + 'static,
    ) {
        let cancel = self.begin(label.to_owned());
        self.run(move |sorta, link| {
            let progress = folder_reporter(link.clone(), u64::MAX);
            let (result, undos) = work(sorta, &Job { cancelled: Some(&cancel), progress: Some(&progress) });
            link.send(move |app| {
                let redo = result.as_ref().ok().filter(|_| !undos.is_empty()).map(|record| {
                    let restored = record.operations.iter().any(|op| op.kind == sorta_core::Kind::Trash);
                    let copies = record.operations.iter().any(|op| op.copied.is_some());
                    let available = record.operations.iter().any(|op| op.kind != sorta_core::Kind::Trash);
                    (available, restored, copies)
                });
                app.changed(result);
                if let Some((true, restored, copies)) = redo
                    && let Some(finished) = &mut app.folder.finished
                {
                    finished.redo = undos;
                    for line in [
                        restored.then(|| t!("Redo leaves restored files in place")),
                        copies.then(|| t!("Redo does not recreate backup copies")),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        let detail = finished.detail.get_or_insert_with(String::new);
                        if !detail.is_empty() {
                            detail.push(' ');
                        }
                        detail.push_str(line);
                        detail.push('.');
                    }
                }
            });
        });
    }

    /// Gets the window ready for files to be moved, and returns how to stop that.
    fn begin(&mut self, label: String) -> Arc<AtomicBool> {
        let cancel = self.start(label);
        self.folder.request = u64::MAX;
        self.folder.picked = None;
        self.folder.finished = None;
        self.drops.done.clear();
        self.folder.show = None;
        self.folder.putting_back = None;
        self.history_note = None;
        cancel
    }

    /// The same for several folders.
    pub(crate) fn change_many(&mut self, label: &str, work: impl FnOnce(&Sorta, &Job) -> Outcome + Send + 'static) {
        let cancel = self.begin(label.to_owned());
        self.run(move |sorta, link| {
            let progress = folder_reporter(link.clone(), u64::MAX);
            let outcome = work(sorta, &Job { cancelled: Some(&cancel), progress: Some(&progress) });
            link.send(move |app| app.changed_many(outcome));
        });
    }

    fn changed(&mut self, result: Result<Record>) {
        self.folder.work = None;
        self.folder.request = 0;
        self.history_note = result.as_ref().err().map(|e| match e.code == "cancelled" {
            true => t!("Stopped. Every file is back where it was.").to_owned(),
            false => sentence(e),
        });
        if let Ok(record) = &result
            && record.mode == Mode::Sort
        {
            // The choice was for this move. Files that are still here keep theirs.
            let moved: HashSet<&str> = record.operations.iter().map(|op| op.source.as_str()).collect();
            self.folder.chosen.retain(|file, _| !moved.contains(file.as_str()));
            self.folder.chosen_before.clear();
        }
        if let Ok(record) = &result {
            self.lesson_saw(record);
        }
        self.folder.show = result.as_ref().ok().and_then(|record| self.show_of(record));
        self.folder.putting_back = result.as_ref().ok().and_then(|record| self.put_back_by(record));
        self.refresh();
        let went_well = result.is_ok();
        match result {
            Ok(record) if !self.shows(&record) && self.page != Page::All => {}
            Ok(record) => {
                let still = self.folder.show.is_some();
                let mut finished = Finished::change(record);
                finished.still = still;
                self.folder.finished = Some(finished);
            }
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
        if let Page::Setup(step) = self.page {
            return self.tick_setup(step, tx);
        }
        // What was dropped on the window is said on every page.
        let mut dropped = false;
        for done in &mut self.drops.done {
            dropped |= done.tick(tx);
        }
        if self.page == Page::All {
            return self.folder.finished.as_mut().is_some_and(|done| done.tick(tx)) | dropped;
        }
        if self.page != Page::Folder {
            self.folder.show = None;
            self.folder.putting_back = None;
            return dropped;
        }
        let toast = self.folder.finished.as_mut().is_some_and(|done| done.tick(tx));
        let mut past = false;
        let (still, clock) = (self.still.get(), tx.clock());
        if let Some(back) = self.back.as_mut().filter(|back| back.moving) {
            if still {
                back.arrange(back.at, None);
                past = true;
            } else {
                past = back.tick(clock);
            }
            if back.moving {
                tx.wake_at(clock);
            }
        }
        let toy = self.toy.is_moving();
        if toy {
            self.toy.tick(tx.clock());
            tx.wake_at(tx.clock());
        }
        self.tick_show(tx) | self.tick_putting_back(tx) | self.tick_lesson(tx) | toast | toy | dropped | past
    }

    /// The pictures of the setup that move. The first goes round, and the others come to rest.
    fn tick_setup(&mut self, step: Step, tx: &mut Tx) -> bool {
        let moves = match step {
            Step::Hello => true,
            Step::More => self.elapsed < 3.0,
            Step::Agents | Step::Folder => false,
        };
        if !moves || self.still.get() {
            return false;
        }
        let clock = tx.clock();
        self.elapsed = clock - *self.shown_since.get_or_insert(clock);
        tx.wake_at(clock);
        true
    }

    fn tick_show(&mut self, tx: &mut Tx) -> bool {
        let clock = tx.clock();
        let Some(show) = &mut self.folder.show else { return false };
        if self.still.get() || show.is_over(clock) || show.is_tired_of_waiting(clock) {
            self.folder.show = None;
            tx.animated();
            return true;
        }
        // The new list lies behind the show already.
        let turns = show.wants_new_list(clock, self.folder.work.is_none());
        let lines = turns.then(|| self.lines_on_screen(&HashSet::new()));
        let Some(show) = &mut self.folder.show else { return false };
        if let Some(lines) = lines {
            show.turn_to(lines, clock);
        }
        let changed = show.tick(clock) || turns;
        // The next frame.
        tx.wake_at(clock);
        changed
    }

    /// The show for a change that was just made from the list on screen, before that is read again.
    fn show_of(&self, record: &Record) -> Option<Show> {
        if self.page != Page::Folder
            || self.still.get()
            || !matches!(record.mode, Mode::Sort | Mode::Rename | Mode::Duplicates)
            || !self.shows(record)
        {
            return None;
        }
        self.folder.plan.as_ref()?;
        let gone: HashSet<&str> = record.operations.iter().map(|op| op.source.as_str()).collect();
        let mut lines = self.lines_on_screen(&gone);
        let trips = self.trips(&gone, &lines);
        for line in &mut lines {
            if let Content::Rename { picture, turn, .. } = &mut line.content {
                let turned = Turn { old: Live::new(1.0), new: Live::new([0.0; 2]) };
                *turn = gone.contains(&*picture.file).then_some(turned);
            }
        }
        Show::new(lines, trips, self.stage[2])
    }

    /// Which files go between the lines on screen and the folders of the list, out of those in `moved`.
    fn trips(&self, moved: &HashSet<&str>, lines: &[ShowLine]) -> Vec<Trip> {
        let Some(plan) = &self.folder.plan else { return Vec::new() };
        let own = |file: &str| {
            let is = |line: &ShowLine| match &line.content {
                Content::File { picture, .. } => picture.file == file,
                _ => false,
            };
            lines.iter().position(is)
        };
        let mut trips = Vec::new();
        for row in &self.folder.rows {
            let Row::Group { key, operations, icon, .. } = row else { continue };
            if *icon == GroupIcon::Rename {
                continue;
            }
            let files = operations.iter().map(|op| &plan.operations[*op]).filter(|op| moved.contains(&*op.source));
            // Copies go to the one that is kept.
            let kept = files.clone().next().and_then(|op| {
                let group = plan.duplicate_groups.iter().find(|group| group.id == op.group_id)?;
                own(&group.keeper).filter(|_| *icon == GroupIcon::Copies)
            });
            let Some(to) = kept.or_else(|| lines.iter().position(|line| line.key == *key)) else { continue };
            // Files don't leave the page.
            if !(0.0..self.stage[3]).contains(&lines[to].offset.get()[1]) {
                continue;
            }
            let files = files.take(show::FILES).map(|op| (self.picture_of(&op.source), own(&op.source)));
            trips.push(Trip { to, files: files.collect() });
        }
        trips
    }

    /// The files that an Undo of this folder put back, to show them on their way out of the folders.
    fn put_back_by(&self, record: &Record) -> Option<(HashSet<String>, usize)> {
        if self.page != Page::Folder || self.still.get() || record.mode != Mode::Undo || !self.shows(record) {
            return None;
        }
        let files = record.operations.iter().map(|op| op.destination.clone()).collect();
        Some((files, 0))
    }

    /// Starts that show once the list that has the files again has been laid out.
    fn tick_putting_back(&mut self, tx: &mut Tx) -> bool {
        let Some((_, frames)) = &mut self.folder.putting_back else { return false };
        if self.folder.work.is_some() {
            return false;
        }
        *frames += 1;
        tx.wake_at(tx.clock());
        // The list has a place on the page after two frames.
        if *frames <= 2 {
            return false;
        }
        let Some((files, _)) = self.folder.putting_back.take() else { return false };
        let lines = self.lines_on_screen(&HashSet::new());
        let trips = self.trips(&files.iter().map(String::as_str).collect(), &lines);
        self.folder.show = Show::back(lines, trips, self.stage[2]);
        true
    }

    fn picture_of(&self, file: &str) -> Picture {
        Picture { file: file.to_owned(), pixels: self.pictures.get(&self.place_of(file), &self.link) }
    }

    /// What the list has on screen now, for the show. `gone` are the files that aren't there any more.
    fn lines_on_screen(&self, gone: &HashSet<&str>) -> Vec<ShowLine> {
        let Some(plan) = &self.folder.plan else { return Vec::new() };
        let ([_, top, _, height], [_, list, ..]) = (self.stage, self.list_at.get());
        let ticked = |op: usize| !self.folder.unchecked.contains(&plan.operations[op].id);
        let mut lines = Vec::new();
        for (i, row) in self.folder.rows.iter().enumerate() {
            let y = list - top + ROW_HEIGHT * (i as f32 + 0.5);
            if y < -ROW_HEIGHT / 2.0 || y > height + ROW_HEIGHT / 2.0 {
                continue;
            }
            let file = row.file(plan).unwrap_or_default();
            let content = match row {
                Row::Group { key, title, detail, operations, hint, icon } => {
                    let chosen = operations.iter().filter(|op| ticked(**op)).count();
                    let ticked = (!operations.is_empty()).then_some(match chosen {
                        0 => Ticked::No,
                        _ if chosen < operations.len() => Ticked::Partly,
                        _ => Ticked::Yes,
                    });
                    Content::Folder {
                        title: title.clone(),
                        detail: detail.clone(),
                        hint: hint.clone(),
                        icon: *icon,
                        files: operations.len(),
                        ticked,
                        expanded: self.folder.toggled.contains(key) != (*icon == GroupIcon::Copies),
                        open: false,
                    }
                }
                Row::Change(op) if plan.mode == Mode::Rename => Content::Rename {
                    old: file_name(file).to_owned(),
                    new: file_name(&plan.operations[*op].destination).to_owned(),
                    ticked: if ticked(*op) { Ticked::Yes } else { Ticked::No },
                    picture: self.picture_of(file),
                    turn: None,
                },
                _ => {
                    let (name, reason) = match row {
                        Row::Change(op) => (names(&plan.operations[*op]), String::new()),
                        Row::Skipped(i) => (file_name(file).to_owned(), plan.skipped[*i].reason.clone()),
                        Row::Pending(_) => (file_name(file).to_owned(), String::new()),
                        _ => (file_name(file).to_owned(), String::new()),
                    };
                    let ticked = match row {
                        Row::Change(op) => Some(if ticked(*op) { Ticked::Yes } else { Ticked::No }),
                        _ => None,
                    };
                    let end = match row {
                        Row::Copy(group, _) if plan.duplicate_groups[*group].keeper == file => End::Kept,
                        _ => End::Nothing,
                    };
                    Content::File { name, reason, ticked, picture: self.picture_of(file), end }
                }
            };
            // A renamed file is still there.
            let gone = gone.contains(file) && plan.mode != Mode::Rename;
            lines.push(ShowLine::new(row.key(plan), y, gone, content));
        }
        lines
    }

    pub fn end_show(&mut self) {
        self.folder.show = None;
    }

    /// Asks for pictures of the first files of closed folders too, for the show.
    fn look_ahead(&self) {
        let Some(plan) = self.folder.plan.as_ref().filter(|plan| plan.mode == Mode::Sort && !self.still.get()) else {
            return;
        };
        let folders = self.folder.rows.iter().filter_map(|row| match row {
            Row::Group { operations, .. } => Some(operations),
            _ => None,
        });
        for op in folders.take(20).flat_map(|operations| operations.iter().take(show::FILES)) {
            self.pictures.get(&self.place_of(&plan.operations[*op].source), &self.link);
        }
    }

    /// The result on screen with this number.
    pub fn finished(&mut self, number: u64) -> Option<&mut Finished> {
        self.folder.finished.iter_mut().chain(&mut self.drops.done).find(|done| done.number == number)
    }

    /// New files were moved, by the watcher or because someone dropped them.
    pub fn arrived(&mut self, record: Record) {
        tray::bounce(self, record.dropped);
        self.load_history();
        if (self.shows(&record) || self.page == Page::All) && self.folder.work.is_none() {
            self.refresh();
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
    pub(crate) fn shows(&self, record: &Record) -> bool {
        let root = record.folder();
        let root = Path::new(&*root);
        self.folder.path == root || dunce::canonicalize(&self.folder.path).is_ok_and(|path| path == root)
    }

    // Looking back

    /// The page that looks back, while it is on screen.
    pub fn looking_back(&self) -> Option<&Back> {
        let here = self.page == Page::Folder && !self.is_building() && self.lesson.is_none();
        self.back.as_ref().filter(|back| here && back.folder == self.folder.path)
    }

    pub fn toggle_looking_back(&mut self, tx: &mut Tx) {
        if self.looking_back().is_some() {
            self.stop_looking_back();
            return;
        }
        if self.page != Page::Folder || self.lesson.is_some() || self.is_applying() {
            return;
        }
        self.folder.show = None;
        self.back = Some(Back::new(self.folder.path.clone(), 0));
        self.read_past();
        tx.focus("back-time", false);
    }

    pub fn stop_looking_back(&mut self) {
        self.back = None;
    }

    /// Reads what happened in the folder that is looked at, again if it changed.
    pub fn read_past(&mut self) {
        let Some(back) = &mut self.back else { return };
        let request = next_request();
        (back.request, back.moving) = (request, false);
        let folder = back.folder.clone();
        self.run(move |sorta, link| {
            let past = sorta.rewind(&folder);
            link.send(move |app| {
                let Some(back) = app.back.as_mut().filter(|back| back.request == request) else { return };
                match past {
                    Ok(past) => {
                        back.show(past);
                        back.arrange(back.at, None);
                    }
                    Err(e) => {
                        app.back = None;
                        app.folder.error = Some(sentence(&e));
                    }
                }
            });
        });
    }

    /// Returns whether the page has to be drawn again.
    pub fn size_the_past(&mut self, size: (f32, f32)) -> bool {
        let Some(back) = &mut self.back else { return false };
        if (back.size.0 - size.0).abs() < 0.5 && (back.size.1 - size.1).abs() < 0.5 {
            return false;
        }
        back.size = size;
        back.arrange(back.at, None);
        true
    }

    /// Looks at another moment. Nothing on the disk moves.
    pub fn see_moment(&mut self, at: usize, tx: &mut Tx) {
        let still = self.still.get();
        let Some(back) = &mut self.back else { return };
        let at = at.min(back.moments());
        if at == back.at {
            return;
        }
        let before = std::mem::replace(&mut back.at, at);
        let clock = tx.clock();
        back.arrange(before, (!still).then_some(clock));
        tx.wake_at(clock);
    }

    /// Opens or closes the list of every file that going back is about.
    pub fn see_all_of_the_past(&mut self, open: bool) {
        let Some(back) = &mut self.back else { return };
        back.show_all(open);
        if !open {
            // They were not moved while the list covered them.
            back.tiles.clear();
            back.moving = false;
            back.arrange(back.at, None);
        }
    }

    pub fn open_folder_of_the_past(&mut self, name: &str) {
        if let Some(back) = &mut self.back {
            back.toggle_folder(name);
        }
    }

    /// Undoes everything since the chosen moment.
    pub fn put_back_to_then(&mut self) {
        let Some(back) = self.looking_back().filter(|_| !self.is_applying()) else { return };
        let Some(ids) = back.rewind.as_ref().map(|rewind| rewind.changes_since(back.at)) else { return };
        if ids.is_empty() {
            return;
        }
        self.back = None;
        self.change_then(t!("Putting files back…"), move |sorta, job| match sorta.go_back(&ids, job) {
            Ok((record, undos)) => (Ok(record), undos),
            Err(e) => (Err(e), Vec::new()),
        });
    }

    /// Sends files where they were before going back.
    pub fn redo(&mut self, undos: Vec<String>) {
        if !self.is_applying() {
            self.change(t!("Moving files…"), move |sorta, job| sorta.go_forward(&undos, job));
        }
    }

    // History

    pub fn open_history(&mut self) {
        self.page = Page::History;
        self.load_history();
    }

    pub fn load_history(&mut self) {
        // Whatever changed the history changed that too.
        self.read_past();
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
            self.history_lines = history::lines(past, &self.entries, &self.opened, &self.opened_folders);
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

    /// Lists the files of a folder in an opened entry, or hides them again.
    pub fn toggle_folder(&mut self, key: &str) {
        if !self.opened_folders.remove(key) {
            self.opened_folders.insert(key.to_owned());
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
                    lines.push(Today::Many { past: arrival.past });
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
                app.refresh();
            });
        });
    }

    // Rules

    /// Shows the rules of a folder, or of the one that someone looked at last.
    pub fn open_rules(&mut self, root: Option<PathBuf>) {
        if self.page != Page::Rules {
            self.rules.from = self.page;
        }
        self.page = Page::Rules;
        self.rules.note = None;
        self.load_rules(root.or_else(|| self.folder_for_rules()));
        self.templates.error = None;
        self.load_templates();
    }

    /// Where the way back from the rules leads: all folders, History or Settings if they were opened from there,
    /// and otherwise the folder they are of. Without a folder there is no way back to speak of.
    pub fn behind_rules(&self) -> Option<Page> {
        self.rules.root.as_ref()?;
        Some(match self.rules.from {
            page @ (Page::All | Page::History | Page::Settings) => page,
            _ => Page::Folder,
        })
    }

    pub fn leave_rules(&mut self) {
        let Some(to) = self.behind_rules() else { return };
        // What is being typed under Never touch is kept.
        self.save_ignore();
        match to {
            Page::All => self.open_all(),
            Page::History => self.open_history(),
            Page::Settings => self.open_settings(),
            _ => self.open_folder(self.files_folder().to_owned()),
        }
    }

    /// The folder whose files Files leads to: the one of the rules on screen, or the one that was open last.
    pub fn files_folder(&self) -> &Path {
        match &self.rules.root {
            Some(root) if self.page == Page::Rules => root,
            _ => &self.folder.path,
        }
    }

    /// The folder that someone looked at last, or the first one.
    pub fn folder_for_rules(&self) -> Option<PathBuf> {
        let listed = |path: &&PathBuf| self.settings.folder(path).is_some();
        let last = self.rules.root.iter().chain([&self.folder.path]).find(listed);
        last.or(self.settings.folders.first().map(|folder| &folder.path)).cloned()
    }

    /// Takes every rule from the folder on the page.
    pub fn start_over(&mut self) {
        let Some(root) = self.rules.root.clone() else { return };
        match self.sorta.start_over(&root) {
            Ok(kept) => {
                self.open_rules(Some(root));
                self.rules.note =
                    kept.map(|kept| t!("The rules it had are kept in {path}.", path = short(&kept, &self.home)));
                self.preview_rules();
            }
            Err(e) => self.rules.error = Some(sentence(&e)),
        }
    }

    /// Shows what the changed rules would do.
    pub fn preview_rules(&mut self) {
        self.preview();
    }

    /// Reads the rules for the page and the editor.
    pub fn load_rules(&mut self, root: Option<PathBuf>) {
        let result = root.as_ref().map(|root| self.sorta.config(Some(root), &Rules::Automatic));
        self.rules.root = root;
        self.rules.error = result.as_ref().and_then(|result| result.as_ref().err()).map(sentence);
        self.rules.document = result.and_then(|result| result.ok());
        self.rules.ignore = TextEdit::new("");
        self.rules.editing_ignore = None;
    }

    /// Whose rules these are, to show to people.
    pub fn rules_owner(&self) -> &str {
        self.rules.root.as_ref().and_then(|root| root.to_str()).map_or(t!("a folder"), file_name)
    }

    pub fn save_rules(&mut self, change: impl FnOnce(&mut Config)) -> Result<()> {
        let Some(document) = &self.rules.document else {
            return Err(Error::new("no_rules", t!("The rules could not be read")));
        };
        let mut config = document.config.clone();
        change(&mut config);
        self.sorta.save_rules(document, &config)?;
        self.folder.picked = None;
        self.load_rules(self.rules.root.clone());
        // Which folders have which template may be another story now.
        if self.page == Page::Rules {
            self.load_templates();
        }
        self.preview_rules();
        Ok(())
    }

    pub fn allow_command(&mut self, command: &str) {
        if let Err(e) = self.sorta.allow_command(command, true) {
            self.notice = Some(sentence(&e));
        }
    }

    /// Puts a rule in another place. When two fit a file, the upper one wins.
    pub fn move_rule(&mut self, from: usize, to: usize) {
        if let Err(e) = self.save_rules(|config| config.move_rule(from, to)) {
            self.rules.error = Some(sentence(&e));
        }
    }

    pub fn switch_rule(&mut self, index: usize, on: bool) {
        // The list on screen can be older than the file, which something else may have changed.
        let result = self.save_rules(|config| {
            if let Some(rule) = config.rules.get_mut(index) {
                rule.off = !on;
            }
        });
        if let Err(e) = result {
            self.rules.error = Some(sentence(&e));
        }
    }

    pub fn delete_rule(&mut self, index: usize) {
        let result = self.save_rules(|config| {
            if index < config.rules.len() {
                config.rules.remove(index);
            }
        });
        if let Err(e) = result {
            self.rules.error = Some(sentence(&e));
        }
    }

    /// Adds what is typed to Never touch, in place of the entry that is being changed.
    pub fn save_ignore(&mut self) {
        let editing = self.rules.editing_ignore.take();
        // An entry that was written with a comma in it, such as a file's name, stays one entry.
        let whole = editing.as_deref().is_some_and(|old| old.contains(','));
        let text = self.rules.ignore.text.trim();
        let typed: Vec<String> = match whole && !text.is_empty() {
            true => vec![text.to_owned()],
            false => split_words(text).map(str::to_owned).collect(),
        };
        if typed.is_empty() && editing.is_none() {
            return;
        }
        if !self.change_ignore(editing.as_deref(), typed) {
            self.rules.editing_ignore = editing;
        }
    }

    /// Puts an entry of Never touch in the box, to be changed there.
    pub fn edit_ignore(&mut self, pattern: String) {
        self.rules.ignore = TextEdit::new(pattern.clone());
        self.rules.editing_ignore = Some(pattern);
    }

    pub fn remove_ignore(&mut self, pattern: &str) {
        self.change_ignore(Some(pattern), Vec::new());
    }

    /// Adds the files and folders that were picked for the folder at `root`.
    pub fn leave_alone(&mut self, root: &Path, picked: &[PathBuf]) {
        if self.rules.root.as_deref() != Some(root) {
            return;
        }
        let patterns: Vec<String> = picked.iter().filter_map(|path| pattern_for(root, path)).collect();
        let outside = patterns.len() < picked.len();
        if !patterns.is_empty() {
            self.change_ignore(None, patterns);
        }
        if outside {
            let folder = self.rules_owner().to_owned();
            self.rules.error = Some(t!("Only what is inside {folder} can be added here.", folder = folder));
        }
    }

    /// Takes `old` out of Never touch and puts `new` where it was, or at the end.
    fn change_ignore(&mut self, old: Option<&str>, new: Vec<String>) -> bool {
        let Some(document) = &self.rules.document else { return false };
        let mut patterns = document.config.ignore.clone();
        let at = old.and_then(|old| patterns.iter().position(|one| one == old));
        if let Some(at) = at {
            patterns.remove(at);
        }
        let mut at = at.unwrap_or(patterns.len());
        for one in new {
            if !patterns.contains(&one) {
                patterns.insert(at, one);
                at += 1;
            }
        }
        if patterns == document.config.ignore {
            self.rules.ignore = TextEdit::new("");
            return true;
        }
        let result = self.save_rules(|config| config.ignore = patterns);
        if let Err(e) = &result {
            self.rules.error = Some(sentence(e));
        }
        result.is_ok()
    }

    // Settings

    pub fn open_settings(&mut self) {
        if !self.show_settings_window() {
            self.page = Page::Settings;
        }
        self.settings_note = None;
        self.skills = skill::find(&self.home);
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
pub fn short(path: &Path, home: &Path) -> String {
    let rest = path.strip_prefix(home).ok().filter(|_| cfg!(not(windows)));
    match rest {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

pub(crate) fn next_request() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Passes progress on, but not more often than anyone can see.
/// Sorts in two steps if files have to be read: `so_far` gets the files that are settled without that, and
/// again as more are read. The result has all of them.
pub(crate) fn plan_in_steps(
    sorta: &Sorta,
    mut request: Request,
    job: &Job,
    so_far: impl Fn(Plan) + Sync,
) -> Result<Plan> {
    let quiet = Job { cancelled: job.cancelled, progress: None };
    let first = sorta.plan_sort(&request, &quiet)?;
    if first.pending.is_empty() {
        return Ok(first);
    }
    let mut waiting = first.pending.len();
    so_far(first);
    let again = request.clone();
    request.quick = false;
    std::thread::scope(|scope| {
        let (done, finished) = channel::<()>();
        let so_far = &so_far;
        let quiet = &quiet;
        scope.spawn(move || {
            while finished.recv_timeout(FILL_IN) == Err(RecvTimeoutError::Timeout) {
                match sorta.plan_sort(&again, quiet) {
                    Ok(plan) if plan.pending.len() < waiting && !plan.pending.is_empty() => {
                        waiting = plan.pending.len();
                        so_far(plan);
                    }
                    _ => {}
                }
            }
        });
        let result = sorta.plan_sort(&request, job);
        drop(done);
        result
    })
}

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
            [one] => t!("{name} can't be put back: {reason}", name = file_name(&one.path), reason = one.reason),
            _ => t!("None of these files are where Sorta left them").into(),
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
                all.notes.extend(record.notes);
                all.warnings.extend(record.warnings);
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
    all.ok_or_else(|| nothing.unwrap_or_else(|| Error::new("nothing_to_undo", t!("There is nothing to put back"))))
}

/// Whether there are copies in the holding folder to delete.
pub use sorta_words::as_sentence as sentence;
