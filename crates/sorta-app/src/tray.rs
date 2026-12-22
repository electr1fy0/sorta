//! The icon in the menu bar or system tray. It keeps Sorta within reach after its window is closed,
//! and turns watching on and off.

use std::path::PathBuf;
use std::sync::OnceLock;

use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

use crate::rows::file_name;
use crate::state::App;
use crate::system::APP_ID;

pub static HANDLE: OnceLock<AppHandle<App>> = OnceLock::new();

const WATCH: &str = "watch";
const OPEN: &str = "open";
const QUIT: &str = "quit";
const FOLDER: &str = "folder:";

#[derive(Default)]
pub struct MenuBar {
    icon: Option<Tray>,
    /// It couldn't be made, so don't try again on every change.
    failed: bool,
    menu: Vec<TrayItem>,
}

impl MenuBar {
    /// Whether the user can see it. Some Linux desktops show no such icons.
    pub fn is_shown(&self) -> bool {
        self.icon.as_ref().is_some_and(|icon| icon.host_shown() != Some(false))
    }
}

fn menu(app: &App) -> Vec<TrayItem> {
    let settings = &app.settings;
    let chosen = settings.folders.iter().any(|folder| folder.automatic);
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
    menu.extend([TrayItem::Separator, action(OPEN, "Open Sorta"), action(QUIT, "Quit Sorta")]);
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
        // On a Mac a click opens the menu. Elsewhere it opens the window, as people expect there.
        let spec = TraySpec::new(APP_ID, "Sorta", picture())
            .tooltip(tooltip)
            .menu(menu.clone())
            .menu_on_primary_click(cfg!(target_os = "macos"));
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
        TrayEvent::Activate { .. } => show(handle),
        TrayEvent::Menu(id) if id == OPEN => show(handle),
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

pub fn show(handle: &AppHandle<App>) {
    handle.set_dock_icon(true);
    handle.open();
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
