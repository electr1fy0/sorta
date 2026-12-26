//! Settings in a window of its own, which is where a Mac has them. Windows and Linux keep them on a page of
//! Sorta's window, as their own apps do, and so do pictures and tests.

use rune::{AppHandle, Chrome, KeyEvent, SharedWindowSpec, Shortcut, Tx, WindowHandle};
use rune_kit::SelectState;
use rune_kit::shell::PaneState;
use sorta_core::t;

use crate::shortcuts::Command;
use crate::state::{App, Page};
use crate::tray::{self, HANDLE};
use crate::view;

const SIZE: (f32, f32) = (740.0, 540.0);
/// The sections need no more and no less.
const SIDEBAR: f32 = 210.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    General,
    Appearance,
    Integrations,
    About,
}

impl Section {
    pub const ALL: [Section; 4] = [Section::General, Section::Appearance, Section::Integrations, Section::About];

    pub fn name(self) -> &'static str {
        match self {
            Section::General => t!("General"),
            Section::Appearance => t!("Appearance"),
            Section::Integrations => t!("Integrations"),
            Section::About => t!("About"),
        }
    }
}

pub struct SettingsWindow {
    window: Option<WindowHandle>,
    /// The keys go to it now.
    pub in_front: bool,
    pub section: Section,
    pub sidebar: PaneState,
    /// Where Sorta's window goes back to after the setup was run again from here.
    pub before_setup: Page,
}

impl Default for SettingsWindow {
    fn default() -> Self {
        SettingsWindow {
            window: None,
            in_front: false,
            section: Section::default(),
            sidebar: PaneState::new(SIDEBAR).range(SIDEBAR, SIDEBAR),
            before_setup: Page::default(),
        }
    }
}

impl SettingsWindow {
    pub fn is_open(&self) -> bool {
        self.window.as_ref().is_some_and(|window| !window.is_closed())
    }
}

/// Sorta, where Settings open a window.
pub fn offered() -> Option<AppHandle<App>> {
    HANDLE.get().filter(|_| cfg!(target_os = "macos") && !rune::is_headless()).cloned()
}

impl App {
    /// Opens the window or brings it forward, and says whether there is such a window here.
    pub fn show_settings_window(&mut self) -> bool {
        let Some(handle) = offered() else { return false };
        handle.set_dock_icon(true);
        match self.settings_window.window.as_ref().filter(|window| !window.is_closed()) {
            Some(window) => window.open(),
            None => {
                let mut spec = window();
                spec = spec.color_scheme(self.settings.theme.scheme());
                let window = handle.open_shared_window(spec);
                window.open();
                self.settings_window.window = Some(window);
            }
        }
        true
    }

    pub fn show_update_settings(&mut self) {
        self.settings_window.section = Section::About;
    }

    pub fn close_settings_window(&mut self) {
        if let Some(window) = self.settings_window.window.take() {
            window.close();
        }
    }
}

pub fn window() -> SharedWindowSpec<App> {
    SharedWindowSpec::new("settings", t!("Settings"), SIZE, view::settings)
        .min_size((660.0, 440.0))
        .centered()
        // Drawn under its buttons, as Sorta's window is.
        .chrome(Chrome { full_size_content: true, traffic_lights: Some((16.0, 17.0)), drag_regions: true })
        .on_key_capture(on_key)
        .on_focus(|app, focused, _| app.settings_window.in_front = focused)
        .on_close(|app, _| {
            app.settings_window.window = None;
            app.settings_window.in_front = false;
            app.settings_note = None;
            app.language_picker = SelectState::default();
            app.inbox_picker = SelectState::default();
            // Without any window, Sorta is only its icon in the menu bar. The setup opens Sorta's window.
            let hidden = HANDLE.get().filter(|handle| !handle.is_visible() && !matches!(app.page, Page::Setup(_)));
            if let Some(handle) = hidden.filter(|_| app.menu_bar.is_shown()) {
                handle.set_dock_icon(false);
            }
        })
}

/// The keys that close this window, and the one that leaves only the menu bar icon.
fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let is = |keys: &str| keys.parse::<Shortcut>().is_ok_and(|keys| keys.to_chord().matches_tx(event, tx));
    if is("mod+w") {
        tx.close_window();
        true
    } else if is(Command::Close.keys()) {
        tray::close_windows(app, tx);
        true
    } else {
        false
    }
}
