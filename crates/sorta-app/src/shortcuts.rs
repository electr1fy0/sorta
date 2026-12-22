//! What the keyboard does. The menus, the hints on buttons and the list in Settings all come from here.

use rune::{KeyEvent, MenuItem, Shortcut, Tx};

use crate::state::{App, Page, Tab};
use crate::view::pick_folder;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Open,
    Apply,
    Undo,
    Show(Tab),
    Rules,
    History,
    NewRule,
    Settings,
    Sidebar,
}

impl Command {
    /// In the order Settings lists them.
    pub const ALL: [Command; 11] = [
        Command::Open,
        Command::Apply,
        Command::Undo,
        Command::Show(Tab::Tidy),
        Command::Show(Tab::Duplicates),
        Command::Show(Tab::Rename),
        Command::Rules,
        Command::History,
        Command::NewRule,
        Command::Settings,
        Command::Sidebar,
    ];

    /// `mod` is Command on a Mac and Ctrl elsewhere.
    pub fn keys(self) -> &'static str {
        match self {
            Command::Open => "mod+o",
            Command::Apply => "mod+enter",
            Command::Undo => "mod+z",
            Command::Show(Tab::Tidy) => "mod+1",
            Command::Show(Tab::Duplicates) => "mod+2",
            Command::Show(Tab::Rename) => "mod+3",
            Command::Rules => "mod+4",
            Command::History => "mod+5",
            Command::NewRule => "mod+n",
            Command::Settings => "mod+comma",
            // The kit's button for the sidebar says so in its tooltip.
            Command::Sidebar => "mod+shift+b",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Command::Open => "Open a folder",
            Command::Apply => "Move or rename the checked files",
            Command::Undo => "Undo the change you just made",
            Command::Show(Tab::Tidy) => "Tidy",
            Command::Show(Tab::Duplicates) => "Duplicates",
            Command::Show(Tab::Rename) => "Rename",
            Command::Rules => "Rules",
            Command::History => "History",
            Command::NewRule => "Add a rule",
            Command::Settings => "Settings",
            Command::Sidebar => "Show or hide the sidebar",
        }
    }

    fn shortcut(self) -> Shortcut {
        self.keys().parse().expect("a valid shortcut")
    }

    /// The keys as this system writes them, such as ⌘O or Ctrl+O.
    pub fn label(self) -> String {
        self.shortcut().menu_display()
    }

    /// Whether it would do something now. Nothing reaches past an open dialog.
    fn is_available(self, app: &App) -> bool {
        if app.rule.open || app.deleting.is_some() {
            return false;
        }
        let in_setup = matches!(app.page, Page::Setup(_));
        match self {
            Command::Open => true,
            Command::Apply => app.page == Page::Folder && app.is_ready(),
            Command::Undo => self.undoes(app).is_some(),
            Command::Show(_) => !in_setup && !app.folder.path.as_os_str().is_empty(),
            _ => !in_setup,
        }
    }

    /// The change that the Undo button on screen is about.
    fn undoes(self, app: &App) -> Option<String> {
        let shown = app.page == Page::Folder && app.folder.work.is_none() && app.folder.error.is_none();
        app.folder.finished.as_ref().filter(|_| shown)?.undo.clone()
    }

    /// Does it, and returns whether there was anything to do.
    pub fn run(self, app: &mut App, tx: &mut Tx) -> bool {
        if !self.is_available(app) {
            return false;
        }
        // A click elsewhere would have saved what is being typed there.
        if app.page == Page::Rules {
            app.save_ignore();
        }
        match self {
            Command::Open => pick_folder(app, tx),
            Command::Apply => app.apply(),
            Command::Undo => {
                if let Some(id) = self.undoes(app) {
                    app.undo(&id);
                }
            }
            Command::Show(tab) => {
                app.open_folder(app.folder.path.clone());
                app.set_tab(tab);
            }
            Command::Rules => app.open_rules(None),
            Command::History => app.open_history(),
            Command::NewRule => app.new_rule(None),
            Command::Settings => app.open_settings(),
            Command::Sidebar => app.sidebar.toggle(),
        }
        true
    }
}

/// Hears every key before the field or button with the focus, which would keep Return for itself.
pub fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(command) = Command::ALL.into_iter().find(|c| c.shortcut().to_chord().matches_tx(event, tx)) else {
        return false;
    };
    // While someone types, this is about their text.
    if command == Command::Undo && tx.text_focused() {
        return false;
    }
    // Holding the keys must not go on to move the files that were left out the first time.
    tx.key_repeat() || command.run(app, tx)
}

/// The menus. Moving files and undoing it have a button in the window, which says what it will do.
pub fn menu() -> Vec<MenuItem<App>> {
    let item = |command: Command, title: &str| {
        MenuItem::with_action(title, move |app: &mut App, tx: &mut Tx| {
            command.run(app, tx);
        })
        .key_equivalent(command.shortcut())
        // So that `on_key` decides, as it does where there are no menus.
        .keys_first()
    };
    let settings = item(Command::Settings, "Settings…");
    vec![
        item(Command::Open, "Open Folder…").menu("File"),
        item(Command::NewRule, "New Rule…").menu("File"),
        // A Mac has it in the menu with the app's name.
        if cfg!(target_os = "macos") { settings } else { settings.menu("File") },
        item(Command::Show(Tab::Tidy), "Tidy").menu("View"),
        item(Command::Show(Tab::Duplicates), "Duplicates").menu("View"),
        item(Command::Show(Tab::Rename), "Rename").menu("View"),
        item(Command::Rules, "Rules").menu("View"),
        item(Command::History, "History").menu("View"),
        MenuItem::separator().menu("View"),
        item(Command::Sidebar, "Show or Hide Sidebar").menu("View"),
    ]
}
