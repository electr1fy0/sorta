//! The keys that open the bar from any app, and the window of its own that they open. The rest of Sorta stays
//! closed.

use rune::{
    AppHandle, ColorScheme, Display, Key, KeyEvent, SharedWindowSpec, Shortcut, ShortcutError, ShortcutId, Tx,
    WindowHandle, WindowOptions,
};
use rune_kit::ShortcutRecorderState;
use sorta_core::t;

use crate::settings::Settings;
use crate::state::App;
use crate::tray::HANDLE;
use crate::view;

/// Next to ⌘K. Spotlight, Raycast and the systems leave it alone.
pub const DEFAULT: &str = "ctrl+alt+k";
/// What a desktop with a settings page of its own files it under.
const ID: &str = "sorta-bar";
pub const SIZE: (f32, f32) = (620.0, 440.0);
/// The corners of the window. Elsewhere than on a Mac the system shapes it, and what is outside a rounded fill
/// shows as black.
pub const RADIUS: f32 = if cfg!(target_os = "macos") { 12.0 } else { 0.0 };
/// The window with nothing but the field and the last line.
const BARE: f32 = 102.0;
/// With only what happened.
const DONE: f32 = 58.0;
/// The padding of the card that opens from a part, and room around it.
const CARD_AROUND: f32 = 32.0;

#[derive(Default)]
pub struct Hotkey {
    /// The keys as Settings shows and records them.
    pub recorder: ShortcutRecorderState,
    id: Option<ShortcutId>,
    /// Why the keys don't work, if they don't.
    pub problem: Option<ShortcutError>,
    window: Option<WindowHandle>,
    /// The top left corner of that window, in points, and how tall it is now.
    at: Option<(f64, f64)>,
    height: f32,
    /// How tall the bar's words, files and last line were last laid out.
    pub content: f32,
    /// The field and the parts below it.
    pub top: f32,
    /// What is in the card that opens from a part.
    pub card: f32,
}

impl Hotkey {
    pub fn new(settings: &Settings) -> Self {
        Hotkey { recorder: ShortcutRecorderState::new(chosen(settings)), ..Hotkey::default() }
    }
}

/// The keys that were picked, the usual ones, or none if they are off.
pub fn chosen(settings: &Settings) -> Option<Shortcut> {
    settings.hotkey.as_deref().unwrap_or(DEFAULT).parse().ok()
}

/// What Settings says below the keys.
pub fn problem_text(problem: &ShortcutError) -> &'static str {
    match problem {
        ShortcutError::Conflict => t!("Another app has these keys. Pick others."),
        ShortcutError::Unsupported => t!("This desktop doesn\u{2019}t let apps have keys that work everywhere."),
        ShortcutError::PermissionDenied => t!("Your desktop didn\u{2019}t allow these keys."),
        _ => t!("These keys can\u{2019}t be used. Pick others."),
    }
}

/// Wayland asks the person first, which would keep the app waiting.
fn asks_first() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some()
}

fn register(handle: &AppHandle<App>, keys: Shortcut) -> Result<ShortcutId, ShortcutError> {
    handle.register_shortcut_named(keys, ID, t!("Type what to sort"), |app: &mut App, _: &mut Tx| app.hotkey_pressed())
}

/// Registers on another thread, and says later how it went.
fn register_later(app: &App, handle: AppHandle<App>, keys: Shortcut) {
    let (link, asked) = (app.link.clone(), keys.clone());
    let work = move || {
        let result = register(&handle, keys);
        link.send(move |app| {
            // Someone may have picked other keys while the desktop asked, and then this answer is about old ones.
            let wanted = app.hotkey.recorder.shortcut() == Some(&asked);
            let unused = match result {
                Ok(id) if wanted => app.hotkey.id.replace(id),
                Ok(id) => Some(id),
                Err(e) => {
                    if wanted {
                        app.hotkey_failed(e);
                    }
                    None
                }
            };
            if let Some((handle, id)) = handle_of().zip(unused) {
                handle.unregister_shortcut(id).ok();
            }
        });
    };
    if rune::task::spawn("sorta-keys", work).is_err() {
        app.link.send(|app| app.hotkey_failed(ShortcutError::NotRunning));
    }
}

fn handle_of() -> Option<AppHandle<App>> {
    HANDLE.get().filter(|_| !rune::is_headless()).cloned()
}

impl App {
    /// Takes the keys when Sorta starts. It must run on the window's thread.
    pub fn start_hotkey(&mut self) {
        let (Some(handle), Some(keys)) = (handle_of(), chosen(&self.settings)) else { return };
        if asks_first() {
            return register_later(self, handle, keys);
        }
        match register(&handle, keys) {
            Ok(id) => self.hotkey.id = Some(id),
            Err(e) => self.hotkey_failed(e),
        }
    }

    fn hotkey_failed(&mut self, problem: ShortcutError) {
        self.hotkey.problem = Some(problem);
        // Recording the same keys again tries once more.
        self.hotkey.recorder.mark_unregistered();
    }

    /// Picks other keys, or none. The old ones stay if the new ones can't be had.
    pub fn change_hotkey(&mut self, keys: Option<Shortcut>) -> Result<(), ShortcutError> {
        if let Some(handle) = handle_of() {
            let id = match keys.clone() {
                Some(keys) if asks_first() => {
                    register_later(self, handle.clone(), keys);
                    None
                }
                Some(keys) => Some(register(&handle, keys)?),
                None => None,
            };
            if let Some(old) = std::mem::replace(&mut self.hotkey.id, id) {
                handle.unregister_shortcut(old).ok();
            }
        }
        self.hotkey.problem = None;
        let written = keys.map(|keys| keys.to_string()).unwrap_or_default();
        // The usual keys aren't written down, so that they can change with a new version.
        self.settings.hotkey = (written != DEFAULT).then_some(written);
        self.save_settings();
        Ok(())
    }

    /// The keys were pressed, in Sorta or in any other app.
    pub fn hotkey_pressed(&mut self) {
        if self.close_bar_window() {
            return;
        }
        let Some(handle) = handle_of() else { return };
        if !self.open_jump_window() {
            // There is no folder yet, so this is where to start.
            crate::tray::show();
            return;
        }
        let displays = rune::displays();
        let place = position(&displays);
        let scale = displays.iter().find(|display| display.primary).or(displays.first()).map_or(1.0, |d| d.scale);
        self.hotkey.content = 0.0;
        self.hotkey.card = 0.0;
        let window = handle.open_shared_window(panel(height(self), place, self.settings.theme.scheme()));
        window.open();
        self.hotkey.at = place.map(|(x, y)| (f64::from(x) / scale, f64::from(y) / scale));
        self.hotkey.height = height(self);
        if let Some(at) = self.hotkey.at {
            // Some window managers pick a place of their own when a window opens.
            window.set_outer_frame(at, (SIZE.0, self.hotkey.height));
        }
        self.hotkey.window = Some(window);
    }

    /// Makes the bar's own window as tall as what is in it.
    pub fn fit_bar(&mut self) {
        // While files are being found, it keeps its size, so that it doesn't jump with every letter.
        if !self.jump.window || self.jump.working {
            return;
        }
        let height = height(self);
        let Some(window) = &self.hotkey.window else { return };
        if height != self.hotkey.height {
            // Keeps its place, which may be where it was dragged to. It also resizes in the frame that draws the
            // files; setting the whole frame on a Mac can leave the old drawing.
            window.resize_instant((SIZE.0, height));
            self.hotkey.height = height;
        }
    }

    /// Closes the bar's own window and says whether there was one.
    pub fn close_bar_window(&mut self) -> bool {
        let Some(window) = self.hotkey.window.take().filter(|window| !window.is_closed()) else { return false };
        window.close();
        if self.jump.window {
            self.close_jump();
        }
        true
    }
}

/// Where the bar goes: in the middle of the main screen, in its upper part. All in pixels.
fn position(displays: &[Display]) -> Option<(i32, i32)> {
    let display = displays.iter().find(|display| display.primary).or(displays.first())?;
    let (from, area) = display.work_area();
    let pixels = |points: f32| (f64::from(points) * display.scale).round() as i32;
    let x = from.0 + (area.0 as i32 - pixels(SIZE.0)) / 2;
    let y = from.1 + (area.1 as i32 - pixels(SIZE.1)) / 4;
    Some((x.max(from.0), y.max(from.1)))
}

/// How tall the field, what is said below it, the list and the last line are together.
pub fn height(app: &App) -> f32 {
    if app.jump.done.is_some() {
        return DONE;
    }
    // An open part has its choices below the parts, which the window has to hold.
    let open = app.jump.picked_part.part.is_some() && app.hotkey.card > 0.0;
    let card = if open { app.hotkey.top + app.hotkey.card + CARD_AROUND } else { 0.0 };
    let content = if app.hotkey.content > 0.0 { app.hotkey.content } else { guess(app) };
    content.max(card).ceil().min(SIZE.1)
}

/// The height before the bar has been laid out once.
fn guess(app: &App) -> f32 {
    const NOTE: f32 = 32.0;
    const HEADING: f32 = 24.0;
    let groups = app.jump.groups();
    let stay = |plan: &sorta_core::Plan| if app.jump.read.finds { 0 } else { plan.skipped.len() };
    let stay: usize = app.jump.plans.iter().map(stay).sum();
    let ops = groups.iter().flat_map(|group| &group.ops);
    // A file that only has its name in the list takes less.
    let second = ops.clone().filter(|op| !app.jump.read.finds && crate::jump::also(op).is_some()).count();
    let found = ops.count() + stay;
    let lines = found.min(20) as f32 * 40.0 + (second + stay).min(20) as f32 * 6.0;
    let list = if found > 0 { 17.0 + lines + groups.len() as f32 * HEADING } else { 0.0 };
    let note = if app.jump_note().is_some() { NOTE } else { 0.0 };
    // About three parts of the words fit on a line.
    let parts = app.jump.read.parts.len().div_ceil(3) as f32 * 34.0;
    BARE + parts + note + list
}

pub fn panel(height: f32, at: Option<(i32, i32)>, scheme: ColorScheme) -> SharedWindowSpec<App> {
    // Rune's panel takes the keyboard without bringing Sorta's other window forward. It only does so on a Mac,
    // and on Windows it stays invisible.
    let options = if cfg!(target_os = "macos") { WindowOptions::launcher_panel() } else { WindowOptions::default() };
    // On Linux, a window that can't be resized doesn't let Sorta resize it either.
    let linux = cfg!(target_os = "linux");
    let smallest = if linux { (SIZE.0, DONE) } else { (0.0, 0.0) };
    let options = options
        .borderless(true)
        .resizable(linux)
        .min_size(smallest)
        .max_size(SIZE)
        .always_on_top(true)
        .macos(|mac| mac.shadow(true).corner_radius(RADIUS))
        .windows(|windows| windows.tool_window(true).undecorated_shadow(true));
    let options = match at {
        Some(at) => options.position(at),
        None => options,
    };
    SharedWindowSpec::new("jump", t!("Type what to sort"), (SIZE.0, height), view::jump::window)
        .options(options)
        // The glass is light or dark like the words on it, also when Sorta isn't like the system.
        .color_scheme(scheme)
        .on_key(|app: &mut App, key: &KeyEvent, tx: &mut Tx| {
            let closes = key.key == Key::Escape;
            if closes {
                app.close_jump();
                tx.close_window();
            }
            closes
        })
        .on_close(|app, _| {
            app.hotkey.window = None;
            if app.jump.window {
                app.close_jump();
            }
        })
        .on_focus(|app, focused, tx| {
            if focused {
                tx.focus("jump-field", true);
            } else {
                // A click elsewhere puts it away, as it does Spotlight.
                app.close_jump();
                tx.close_window();
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_are_the_usual_ones_until_someone_picks_or_turns_them_off() {
        let keys = |hotkey: Option<&str>| {
            chosen(&Settings { hotkey: hotkey.map(str::to_owned), ..Settings::default() }).map(|keys| keys.to_string())
        };
        assert_eq!(keys(None), Some("ctrl+alt+k".to_owned()));
        assert_eq!(keys(Some("alt+shift+space")), Some("alt+shift+space".to_owned()));
        assert_eq!(keys(Some("")), None);
    }

    #[test]
    fn the_bar_opens_on_the_screen() {
        let display = Display { id: None, name: None, position: (0, 0), size: (1600, 1000), scale: 2.0, primary: true };
        assert_eq!(position(&[display]), Some((180, 30)));
        assert_eq!(position(&[]), None);
    }
}
