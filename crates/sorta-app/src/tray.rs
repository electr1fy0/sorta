//! The icon in the menu bar or system tray. It keeps Sorta within reach after its window is closed.
//! A click shows today's files, and its menu turns watching on and off.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use rune::{
    AppHandle, Display, Key, KeyEvent, SharedWindowSpec, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx,
    WindowHandle, WindowOptions,
};

use crate::rows::file_name;
use crate::state::App;
use crate::system::APP_ID;
use crate::view::arrivals;

pub static HANDLE: OnceLock<AppHandle<App>> = OnceLock::new();

const WATCH: &str = "watch";
const TODAY: &str = "today";
const OPEN: &str = "open";
const QUIT: &str = "quit";
const FOLDER: &str = "folder:";

#[derive(Default)]
pub struct MenuBar {
    icon: Option<Tray>,
    /// It couldn't be made, so don't try again on every change.
    failed: bool,
    menu: Vec<TrayItem>,
    /// The window with today's files.
    today: Option<WindowHandle>,
    /// When a click elsewhere closed it.
    left: Option<Instant>,
}

impl MenuBar {
    /// Whether the user can see it. Some Linux desktops show no such icons.
    pub fn is_shown(&self) -> bool {
        self.icon.as_ref().is_some_and(|icon| icon.host_shown() != Some(false))
    }
}

fn menu(app: &App) -> Vec<TrayItem> {
    let settings = &app.settings;
    let chosen = settings.can_watch();
    let action = |id: &str, label: &str| TrayItem::Action { id: id.into(), label: label.into(), enabled: true };
    let mut menu = vec![TrayItem::Check {
        id: WATCH.into(),
        label: "Watch for new files".into(),
        enabled: chosen,
        checked: chosen && !settings.paused,
    }];
    menu.extend(settings.folders.iter().map(|folder| TrayItem::Check {
        id: format!("{FOLDER}{}", folder.path.display()),
        label: file_name(&folder.path.to_string_lossy()).to_owned(),
        enabled: true,
        checked: folder.automatic && !settings.paused,
    }));
    menu.extend([
        TrayItem::Separator,
        action(TODAY, "Today's Files"),
        action(OPEN, "Open Sorta"),
        action(QUIT, "Quit Sorta"),
    ]);
    menu
}

fn tooltip(app: &App) -> String {
    let watched = app.settings.watched();
    let names: Vec<_> = watched.iter().map(|path| file_name(&path.to_string_lossy()).to_owned()).collect();
    if names.is_empty() { "Sorta".into() } else { format!("Sorta is watching {}", names.join(", ")) }
}

/// Makes the icon match the settings. It must run on the window's thread.
pub fn sync(app: &mut App) {
    if app.menu_bar.failed || rune::is_headless() {
        return;
    }
    let menu = menu(app);
    if app.menu_bar.menu == menu {
        return;
    }
    let tooltip = tooltip(app);
    if let Some(icon) = &app.menu_bar.icon {
        icon.set_menu(menu.clone());
        icon.set_tooltip(tooltip);
    } else {
        let spec = TraySpec::new(APP_ID, "Sorta", picture()).tooltip(tooltip).menu(menu.clone());
        match Tray::new(spec, answer) {
            Ok(icon) => app.menu_bar.icon = Some(icon),
            Err(_) => app.menu_bar.failed = true,
        }
    }
    app.menu_bar.menu = menu;
}

fn answer(event: TrayEvent) {
    let Some(handle) = HANDLE.get() else { return };
    match event {
        TrayEvent::Activate { .. } => handle.update(|app, _| toggle_today(app)),
        TrayEvent::Menu(id) if id == TODAY => handle.update(|app, _| toggle_today(app)),
        TrayEvent::Menu(id) if id == OPEN => show(),
        TrayEvent::Menu(id) if id == QUIT => handle.quit(),
        TrayEvent::Menu(id) => handle.update(move |app, _| {
            pick(app, &id);
            sync(app);
        }),
        _ => {}
    }
}

fn pick(app: &mut App, id: &str) {
    if id == WATCH {
        app.set_paused(!app.settings.paused);
    } else if let Some(path) = id.strip_prefix(FOLDER).map(PathBuf::from) {
        let on = app.settings.watched().contains(&path);
        app.set_automatic(&path, !on);
    }
}

pub fn show() {
    if let Some(handle) = HANDLE.get() {
        handle.set_dock_icon(true);
        handle.open();
    }
}

/// Opens the list of today's files, or closes it.
fn toggle_today(app: &mut App) {
    let Some(handle) = HANDLE.get() else { return };
    if let Some(window) = app.menu_bar.today.take().filter(|window| !window.is_closed()) {
        window.close();
        return;
    }
    // A click on the icon takes the focus away from the list first, which has just closed it.
    if app.menu_bar.left.take().is_some_and(|left| left.elapsed() < Duration::from_millis(400)) {
        return;
    }
    app.history_note = None;
    app.load_history();
    let size = (arrivals::WIDTH, arrivals::height(app.arrivals().len()));
    let icon = app.menu_bar.icon.as_ref();
    let position = icon.and_then(Tray::rect).and_then(|icon| beside(icon, size, &rune::displays()));
    let window = handle.open_shared_window(today(size, position));
    window.open();
    if let Some(icon) = icon {
        icon.set_highlighted(true);
    }
    app.menu_bar.today = Some(window);
}

/// The window with today's files. Linux doesn't say where the icon is, so there it is a normal one.
pub fn today(size: (f32, f32), position: Option<(i32, i32)>) -> SharedWindowSpec<App> {
    let spec = SharedWindowSpec::new("today", "Today in Sorta", size, arrivals::view)
        .on_key(|_, key: &KeyEvent, tx: &mut Tx| {
            let escape = key.key == Key::Escape;
            if escape {
                tx.close_window();
            }
            escape
        })
        .on_close(|app, _| {
            app.menu_bar.today = None;
            if let Some(icon) = &app.menu_bar.icon {
                icon.set_highlighted(false);
            }
        });
    let Some(position) = position else {
        return spec.options(WindowOptions::default().resizable(false).min_size(size));
    };
    const MENU_LEVEL: isize = 25;
    // Rune's panel takes the keyboard without bringing Sorta's other window forward. It only does so on
    // a Mac, and on Windows it stays invisible.
    let window = if cfg!(target_os = "macos") { WindowOptions::launcher_panel() } else { WindowOptions::default() };
    let options = window
        .position(position)
        .borderless(true)
        .resizable(false)
        .min_size((0.0, 0.0))
        .always_on_top(true)
        .macos(|mac| mac.level(MENU_LEVEL).shadow(true).corner_radius(10.0))
        .windows(|windows| windows.tool_window(true).undecorated_shadow(true));
    spec.options(options).on_focus(|app, focused, tx| {
        if !focused {
            app.menu_bar.left = Some(Instant::now());
            tx.close_window();
        }
    })
}

/// Where a window of this size goes: centred on the icon, below it at the top of a screen and above
/// it at the bottom. All but `size` is in pixels.
fn beside(icon: [i32; 4], size: (f32, f32), displays: &[Display]) -> Option<(i32, i32)> {
    let middle = (icon[0] + icon[2] / 2, icon[1] + icon[3] / 2);
    let holds = |display: &&Display| {
        let (x, y) = (middle.0 - display.position.0, middle.1 - display.position.1);
        x >= 0 && y >= 0 && x < display.size.0 as i32 && y < display.size.1 as i32
    };
    let display = displays.iter().find(holds)?;
    let pixels = |points: f32| (f64::from(points) * display.scale).round() as i32;
    let (width, height, gap) = (pixels(size.0), pixels(size.1), pixels(6.0));
    let (from, area) = display.work_area();
    let to = (from.0 + area.0 as i32 - width - gap, from.1 + area.1 as i32 - height - gap);
    let on_top = middle.1 < display.position.1 + display.size.1 as i32 / 2;
    let y = if on_top { icon[1] + icon[3] + gap } else { icon[1] - height - gap };
    let x = middle.0 - width / 2;
    Some((x.min(to.0).max(from.0 + gap), y.min(to.1).max(from.1)))
}

/// The S of the app icon, made of five rows, in one colour that the system tints. Every edge is on
/// an even pixel, so the rows stay sharp on screens that show it at half this size.
fn picture() -> TrayIcon {
    const SIZE: usize = 36;
    const ROWS: [(usize, usize); 5] = [(6, 30), (6, 16), (6, 30), (20, 30), (6, 30)];
    let mut pixels = vec![0; SIZE * SIZE * 4];
    for (row, (left, right)) in ROWS.into_iter().enumerate() {
        let top = 4 + row * 6;
        for y in top..top + 4 {
            for x in left..right {
                let corner = (x == left || x == right - 1) && (y == top || y == top + 3);
                pixels[(y * SIZE + x) * 4 + 3] = if corner { 110 } else { 255 };
            }
        }
    }
    TrayIcon::rgba(SIZE as u32, SIZE as u32, pixels).point_size(18.0, 18.0).template(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checks(app: &App) -> Vec<bool> {
        let checked = |item: TrayItem| match item {
            TrayItem::Check { checked, .. } => Some(checked),
            _ => None,
        };
        menu(app).into_iter().filter_map(checked).collect()
    }

    #[test]
    fn the_list_opens_beside_the_icon() {
        let display = |x: i32, scale: f64| Display {
            id: None,
            name: None,
            position: (x, 0),
            size: (2000, 1000),
            scale,
            primary: x == 0,
        };
        let displays = [display(0, 1.0), display(2000, 2.0)];
        let place = |icon| beside(icon, (300.0, 200.0), &displays);
        assert_eq!(place([1000, 0, 20, 24]), Some((860, 30)));
        assert_eq!(place([1960, 0, 20, 24]), Some((1694, 30)), "it stays on the screen");
        assert_eq!(place([1000, 960, 20, 40]), Some((860, 754)), "above a taskbar");
        assert_eq!(place([3000, 0, 40, 48]), Some((2720, 60)), "on a second, sharper screen");
        assert_eq!(place([9000, 0, 20, 24]), None);
    }

    #[test]
    fn the_menu_turns_watching_on_and_off() {
        let mut app = crate::scenes::demo();
        let downloads = app.settings.folders[0].path.clone();
        let folder = format!("{FOLDER}{}", downloads.display());
        assert_eq!(checks(&app), [false, false, false]);

        pick(&mut app, &folder);
        assert_eq!(checks(&app), [true, true, false]);
        assert_eq!(*app.watched.lock().unwrap(), std::slice::from_ref(&downloads));

        pick(&mut app, WATCH);
        assert_eq!(checks(&app), [false, false, false]);
        assert!(app.watched.lock().unwrap().is_empty());

        // The folder is remembered, and picking it again also ends the pause.
        pick(&mut app, WATCH);
        assert_eq!(checks(&app), [true, true, false]);
        pick(&mut app, WATCH);
        pick(&mut app, &folder);
        assert_eq!(checks(&app), [true, true, false]);

        std::fs::remove_dir_all(downloads.parent().unwrap()).unwrap();
    }
}
