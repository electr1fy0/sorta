//! What the keyboard does. The menus, the hints on buttons and the list in Settings all come from here.

use rune::{Key, KeyEvent, MenuItem, Mods, PointerPress, Shortcut, Tx};
use sorta_core::t;

use crate::state::{App, Page};
use crate::tray;
use crate::view::pick_folder;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Jump,
    Open,
    Apply,
    Undo,
    Look,
    MoveTo,
    Files,
    Back,
    Rules,
    History,
    GoBack,
    Find,
    NewRule,
    Settings,
    Sidebar,
    Close,
}

impl Command {
    /// In the order Settings lists them.
    pub const ALL: [Command; 16] = [
        Command::Jump,
        Command::Open,
        Command::Apply,
        Command::Undo,
        Command::Look,
        Command::MoveTo,
        Command::Files,
        Command::Back,
        Command::Rules,
        Command::History,
        Command::GoBack,
        Command::Find,
        Command::NewRule,
        Command::Settings,
        Command::Sidebar,
        Command::Close,
    ];

    /// `mod` is Command on a Mac and Ctrl elsewhere.
    pub fn keys(self) -> &'static str {
        match self {
            Command::Jump => "mod+k",
            Command::Open => "mod+o",
            Command::Apply => "mod+enter",
            Command::Undo => "mod+z",
            Command::Look => "space",
            Command::MoveTo => "mod+shift+m",
            Command::Files => "mod+1",
            Command::Rules => "mod+2",
            // What each system uses for back.
            Command::Back if cfg!(target_os = "macos") => "mod+[",
            Command::Back => "alt+left",
            Command::History => "mod+3",
            Command::GoBack => "mod+y",
            Command::Find => "mod+f",
            Command::NewRule => "mod+n",
            Command::Settings => "mod+comma",
            // The kit's button for the sidebar says so in its tooltip.
            Command::Sidebar => "mod+shift+b",
            // Ctrl+W closes a window on Windows and Linux. A Mac's Window menu has ⌘W for that already, so there this
            // takes the keys of Quit, which would also stop the watching. The menu bar has a Quit that does.
            Command::Close if cfg!(target_os = "macos") => "mod+q",
            Command::Close => "mod+w",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Command::Jump => t!("Type what to sort"),
            Command::Open => t!("Open a folder"),
            Command::Apply => t!("Move or rename the checked files"),
            Command::Undo => t!("Undo the change you just made"),
            Command::Look => t!("Preview the selected file"),
            Command::MoveTo => t!("Choose another folder for the selected file"),
            Command::Files => t!("The files of the folder"),
            Command::Rules => t!("Rules"),
            Command::Back => t!("Go back from Rules"),
            Command::History => t!("History"),
            Command::GoBack => t!("Go back in time"),
            Command::Find => t!("Find a file in History"),
            Command::NewRule => t!("Add a rule"),
            Command::Settings => t!("Settings"),
            Command::Sidebar => t!("Show or hide the sidebar"),
            Command::Close => t!("Close the window and keep running"),
        }
    }

    fn shortcut(self) -> Shortcut {
        self.keys().parse().expect("a valid shortcut")
    }

    /// The keys as this system writes them, such as ⌘O or Ctrl+O.
    pub fn label(self) -> String {
        self.shortcut().menu_display()
    }

    /// Whether it would do something now. Only closing reaches past an open dialog.
    fn is_available(self, app: &App) -> bool {
        if self == Command::Close {
            return true;
        }
        // A window of its own covers nothing, so it opens whatever Sorta's window is busy with.
        if self == Command::Settings && crate::settings_window::offered().is_some() {
            return !matches!(app.page, Page::Setup(_)) && app.lesson.is_none();
        }
        // The bar is over everything else.
        if app.jump.open {
            return matches!(self, Command::Jump | Command::Apply);
        }
        if self == Command::Jump {
            return app.can_jump();
        }
        if self == Command::Apply && app.is_building() {
            return app.rule.for_now && app.rule.ready() > 0;
        }
        if app.is_building() || app.look.is_some() || app.folder.menu.is_some() {
            return false;
        }
        // Practicing is part of the setup, and stays on its one folder.
        let in_setup = matches!(app.page, Page::Setup(_)) || app.lesson.is_some();
        // Nothing there is about one file of the list, which isn't on screen.
        if app.looking_back().is_some() {
            match self {
                Command::Apply => return !app.is_applying(),
                Command::Look | Command::MoveTo => return false,
                _ => {}
            }
        }
        match self {
            Command::Open => app.lesson.is_none(),
            Command::GoBack => app.page == Page::Folder && !in_setup && !app.folder.path.as_os_str().is_empty(),
            Command::NewRule if app.lesson.is_some() => app.page == Page::Folder && !app.folder.asks,
            Command::Apply => app.page == Page::Folder && app.is_ready() || app.is_all_ready(),
            Command::Undo => {
                let went_back = app.folder.finished.as_ref().is_some_and(|done| !done.redo.is_empty());
                app.page == Page::Folder && (app.can_unchoose() || went_back && !app.is_applying())
                    || !self.undoes(app).is_empty()
            }
            Command::Look => matches!(app.page, Page::Folder | Page::All) && app.current_file().is_some(),
            Command::MoveTo => app.page == Page::Folder && app.can_choose() && app.current_file().is_some(),
            Command::Files => !in_setup && !app.files_folder().as_os_str().is_empty(),
            Command::Back => !in_setup && app.page == Page::Rules && app.behind_rules().is_some(),
            _ => !in_setup,
        }
    }

    /// The change that was just made, also after its toast is gone.
    fn undoes(self, app: &App) -> Vec<String> {
        if app.is_applying() || matches!(app.page, Page::Setup(_)) {
            return Vec::new();
        }
        // What was dropped on the window came after anything else.
        let folder = app.folder.finished.as_ref().filter(|_| matches!(app.page, Page::Folder | Page::All));
        app.drops.done.last().or(folder).map_or_else(Vec::new, |done| done.undo.clone())
    }

    /// Does it, and returns whether there was anything to do.
    pub fn run(self, app: &mut App, tx: &mut Tx) -> bool {
        if !self.is_available(app) {
            return false;
        }
        // A menu picked from the window with Settings is about Sorta's window, which comes forward. The keys for
        // files stay out of it, as their list isn't there.
        if app.settings_window.in_front && !matches!(self, Command::Settings | Command::Close) {
            if matches!(self, Command::Apply | Command::Undo | Command::Look | Command::MoveTo) {
                return false;
            }
            tray::show();
        }
        // A click elsewhere would have saved what is being typed there.
        if app.page == Page::Rules {
            app.save_ignore();
        }
        match self {
            Command::Jump => app.toggle_jump(tx),
            Command::Open => pick_folder(app, tx),
            Command::Apply if app.jump.open => app.jump_go(),
            Command::Apply if app.is_building() => app.do_once(),
            Command::Apply if app.page == Page::All => app.apply_all(),
            Command::Apply if app.looking_back().is_some() => app.put_back_to_then(),
            Command::Apply => app.apply(),
            // A folder that was chosen after a move is what was done last.
            // Only on the folder's page, or it would change a list that nobody sees.
            Command::Undo if app.page == Page::Folder && app.can_unchoose() => app.unchoose(),
            Command::Undo => {
                let done = app.folder.finished.as_ref().filter(|_| app.page == Page::Folder);
                let redo = done.map(|done| done.redo.clone()).unwrap_or_default();
                if !redo.is_empty() {
                    app.redo(redo);
                } else {
                    app.undo_changes(self.undoes(app));
                }
            }
            Command::Look => {
                if let Some(file) = app.current_file().map(str::to_owned) {
                    app.look_at(&file, tx);
                }
            }
            Command::MoveTo => {
                let line = app.folder.current.clone().unwrap_or_default();
                if let Some(file) = app.current_file().map(str::to_owned) {
                    tx.read_layout(line, move |app: &mut App, place, _| {
                        let at = place.map_or(PointerPress { x: 0.0, y: 0.0 }, |[x, y, _, h]| PointerPress {
                            x: x + 56.0,
                            y: y + h,
                        });
                        app.open_file_menu(&file, at);
                    });
                }
            }
            // From a folder's rules, its files are the ones of that folder.
            Command::Files => app.open_folder(app.files_folder().to_owned()),
            Command::Rules => app.open_rules(None),
            Command::Back => app.leave_rules(),
            Command::History => app.open_history(),
            Command::GoBack => app.toggle_looking_back(tx),
            Command::Find => {
                app.open_history();
                tx.focus("find-file", true);
            }
            Command::NewRule => {
                app.new_rule();
                tx.focus("rule-search", false);
            }
            Command::Settings => app.open_settings(),
            Command::Sidebar => app.sidebar.toggle(),
            Command::Close => tray::close_windows(app, tx),
        }
        true
    }
}

/// The guide on the website.
pub fn open_help(tx: &mut Tx) {
    let opened = tx.open_url_then("https://trysorta.app/help", |app: &mut App, result, _| {
        if let Err(e) = result {
            app.notice = Some(t!("Couldn't open the help page: {error}", error = e));
        }
    });
    // A link that is refused never gets as far as that.
    debug_assert!(opened.is_ok());
}

/// Whether the keys are for closing a window on Windows or Linux. Ctrl+Q does it too, so that it never does nothing.
pub fn closes(event: &KeyEvent, tx: &mut Tx) -> bool {
    ["mod+w", "mod+q"]
        .iter()
        .any(|keys| keys.parse::<Shortcut>().is_ok_and(|keys| keys.to_chord().matches_tx(event, tx)))
}

/// Hears every key before the field or button with the focus, which would keep Return for itself.
pub fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if on_timeline_key(app, event, tx) {
        return true;
    }
    // Where F1 is the key for help. A Mac has it in the menu bar.
    if cfg!(not(target_os = "macos")) && event.key == Key::Function(1) && event.mods == Mods::NONE {
        open_help(tx);
        return true;
    }
    let command = Command::ALL.into_iter().find(|c| c.shortcut().to_chord().matches_tx(event, tx));
    let command = command.or_else(|| (cfg!(not(target_os = "macos")) && closes(event, tx)).then_some(Command::Close));
    let Some(command) = command else {
        return false;
    };
    // While someone types, this is about their text.
    if matches!(command, Command::Undo | Command::Look) && tx.text_focused() {
        return false;
    }
    if command == Command::Look && !command.is_available(app) {
        return false;
    }
    // Holding the keys must not go on to move the files that were left out the first time.
    tx.key_repeat() || command.run(app, tx)
}

/// On the page that looks back, the arrows go from moment to moment from wherever the keyboard is.
fn on_timeline_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(back) = app.looking_back().filter(|_| event.mods == Mods::NONE && app.look.is_none()) else {
        return false;
    };
    let (at, moments, listed) = (back.at, back.moments(), back.list.is_some());
    let to = match event.key {
        Key::Escape => {
            // The list is closed first.
            match listed {
                true => app.see_all_of_the_past(false),
                false => app.stop_looking_back(),
            }
            return true;
        }
        Key::Left => at.saturating_sub(1),
        Key::Right => (at + 1).min(moments),
        Key::Home => 0,
        Key::End => moments,
        _ => return false,
    };
    app.see_moment(to, tx);
    true
}

/// The menus. Moving files and undoing it have a button in the window, which says what it will do. A Mac's item for
/// full screen says whether it enters or leaves it.
pub fn menu(full_screen: bool) -> Vec<MenuItem<App>> {
    let item = |command: Command, title: &str| {
        MenuItem::with_action(title, move |app: &mut App, tx: &mut Tx| {
            command.run(app, tx);
        })
        .key_equivalent(command.shortcut())
        // So that `on_key` decides, as it does where there are no menus.
        .keys_first()
    };
    let settings = item(Command::Settings, t!("Settings…"));
    let close = if cfg!(target_os = "macos") { t!("Close to Menu Bar") } else { t!("Close to System Tray") };
    let close = item(Command::Close, close);
    // Only a Mac has the menu with the app's name, where this is looked for. Others leave it out.
    let updates = MenuItem::with_action(t!("Check for Updates…"), |app: &mut App, tx: &mut Tx| {
        // Settings says what there is, at its end.
        app.open_settings();
        app.check_for_updates();
        if crate::settings_window::offered().is_some() {
            app.show_update_settings();
        } else {
            tx.scroll_into_view("check-for-updates");
            tray::show();
        }
    });
    let mut items = vec![
        updates,
        item(Command::Jump, t!("Sort by Typing…")).menu(t!("File")),
        item(Command::Open, t!("Open Folder…")).menu(t!("File")),
        item(Command::NewRule, t!("New Rule…")).menu(t!("File")),
        item(Command::Find, t!("Find in History…")).menu(t!("File")),
        // A Mac has it in the menu with the app's name.
        if cfg!(target_os = "macos") { settings } else { settings.menu(t!("File")) },
        // There it takes the keys of the system's own Quit, which stays below it and really quits.
        if cfg!(target_os = "macos") { close } else { close.menu(t!("File")) },
        item(Command::Back, t!("Back")).menu(t!("View")),
        item(Command::Files, t!("Files")).menu(t!("View")),
        item(Command::Rules, t!("Rules")).menu(t!("View")),
        item(Command::History, t!("History")).menu(t!("View")),
        item(Command::GoBack, t!("Go Back in Time")).menu(t!("View")),
        MenuItem::separator().menu(t!("View")),
        item(Command::Sidebar, t!("Show or Hide Sidebar")).menu(t!("View")),
    ];
    if cfg!(target_os = "macos") {
        let title = if full_screen { t!("Exit Full Screen") } else { t!("Enter Full Screen") };
        let screen = MenuItem::with_action(title, |_: &mut App, tx: &mut Tx| tx.toggle_full_screen())
            .key_equivalent("ctrl+mod+f".parse().expect("a valid shortcut"));
        let help = MenuItem::with_action(t!("Sorta Help"), |_: &mut App, tx: &mut Tx| open_help(tx));
        items.extend([MenuItem::separator().menu(t!("View")), screen.menu(t!("View")), help.menu(t!("Help"))]);
    }
    items
}
