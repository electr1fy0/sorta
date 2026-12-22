//! The desktop app. Choose a folder, look at what would change, press one button.
//!
//! `cargo run -p sorta-app` opens the window. `-- --snap out.png --settle --scene tidy` draws it
//! to a picture without one.

#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod rows;
#[cfg(any(test, debug_assertions))]
mod scenes;
mod settings;
mod state;
mod system;
#[cfg(test)]
mod tests;
mod view;

use std::sync::OnceLock;

use rune::{AppHandle, AppSpec, Shortcut, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx};
use sorta_core::Sorta;

use crate::state::App;

static HANDLE: OnceLock<AppHandle<App>> = OnceLock::new();

fn init() -> App {
    let home = std::env::home_dir();
    let sorta = Sorta::from_env().unwrap_or_else(|_| Sorta::new(std::env::temp_dir().join("sorta")));
    App::new(sorta, home)
}

fn setup(app: &mut App, waker: rune::Waker) {
    app.set_waker(waker);
    if rune::is_headless() {
        return;
    }
    app.load_history();
    system::refresh_command(app.settings.command.clone(), app.link.clone());
    system::look_after(app.sorta.clone(), app.watched.clone(), app.link.clone());
}

fn poll(app: &mut App, _: f64, _: &mut Tx) -> bool {
    let changed = app.receive();
    if !rune::is_headless() && app.settings.automatic().is_empty() == app.tray.is_some() {
        app.tray = if app.tray.is_some() { None } else { tray() };
    }
    changed
}

/// Shows that Sorta still runs after its window is closed.
fn tray() -> Option<Tray> {
    let item = |id: &str, label: &str| TrayItem::Action { id: id.into(), label: label.into(), enabled: true };
    let spec = TraySpec::new(system::APP_ID, "Sorta", tray_icon()).tooltip("Sorta is sorting new files").menu(vec![
        item("open", "Open Sorta"),
        TrayItem::Separator,
        item("quit", "Quit"),
    ]);
    let answer = |event| {
        let Some(handle) = HANDLE.get() else { return };
        match event {
            TrayEvent::Activate { .. } => handle.open(),
            TrayEvent::Menu(id) if id == "open" => handle.open(),
            TrayEvent::Menu(id) if id == "quit" => handle.quit(),
            _ => {}
        }
    };
    Tray::new(spec, answer).ok()
}

/// A folder, drawn in one colour that the system tints.
fn tray_icon() -> TrayIcon {
    const SIZE: usize = 36;
    let mut pixels = vec![0; SIZE * SIZE * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let tab = (4..16).contains(&x) && (7..12).contains(&y);
            let body = (4..32).contains(&x) && (11..29).contains(&y);
            let fold = (4..32).contains(&x) && (15..17).contains(&y);
            if (tab || body) && !fold {
                pixels[(y * SIZE + x) * 4 + 3] = 255;
            }
        }
    }
    TrayIcon::rgba(SIZE as u32, SIZE as u32, pixels).point_size(18.0, 18.0).template(true)
}

fn main() {
    if !rune::is_headless() && !rune::single_instance(system::APP_ID) {
        return;
    }
    let spec = AppSpec {
        min_size: Some((680.0, 460.0)),
        setup: Some(setup),
        poll: Some(poll),
        #[cfg(debug_assertions)]
        scenes: scenes::ALL,
        ..AppSpec::new("Sorta", (940.0, 640.0), init, view::view)
    };
    let app = rune::App::new(spec)
        .keep_running()
        // Closing the window ends the app unless it still has folders to look after.
        .on_close(|app: &mut App, tx| {
            if app.settings.automatic().is_empty() && !app.is_applying() {
                tx.quit();
            }
        })
        .on_open_files(|app: &mut App, paths, _| {
            if let Some(path) = paths.first() {
                app.open_folder(path.clone());
            }
        })
        .menu_item(
            rune::MenuItem::new("Open Folder…", view::pick_folder)
                .menu("File")
                .key_equivalent("mod+o".parse::<Shortcut>().expect("a valid shortcut")),
        );
    HANDLE.set(app.handle()).ok();
    app.run();
}
