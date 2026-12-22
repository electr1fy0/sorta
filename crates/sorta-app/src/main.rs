//! The desktop app. Choose a folder, look at what would change, press one button.
//!
//! `cargo run -p sorta-app` opens the window. `-- --snap out.png --settle --scene tidy` draws it
//! to a picture without one.

#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod rename;
mod rows;
#[cfg(any(test, debug_assertions))]
mod scenes;
mod settings;
mod skill;
mod state;
mod system;
#[cfg(test)]
mod tests;
mod tray;
mod view;

use std::sync::Arc;

use rune::{AppSpec, Chrome, Shortcut, Tx};
use sorta_core::Sorta;

use crate::state::App;
use crate::tray::HANDLE;

fn init() -> App {
    let home = std::env::home_dir();
    let sorta = Sorta::from_env().unwrap_or_else(|_| Sorta::new(std::env::temp_dir().join("sorta")));
    App::new(sorta, home)
}

fn setup(app: &mut App, waker: rune::Waker) {
    if rune::is_headless() {
        app.set_waker(waker);
        return;
    }
    // Unlike the window's own waker, this also works while there is no window.
    app.set_waker(Arc::new(|| {
        if let Some(handle) = HANDLE.get() {
            handle.update_if(|app, _| {
                let changed = app.receive();
                tray::sync(app);
                changed
            });
        }
    }));
    app.load_history();
    system::refresh_command(app.settings.command.clone(), app.link.clone());
    system::look_after(app.sorta.clone(), app.watched.clone(), app.link.clone());
}

fn poll(app: &mut App, _: f64, _: &mut Tx) -> bool {
    let changed = app.receive();
    tray::sync(app);
    changed
}

/// The app stays in the menu bar, unless that would leave nothing to see and nothing to do.
fn closed(app: &mut App, tx: &mut Tx) {
    if !app.menu_bar.is_shown() && app.settings.watched().is_empty() && !app.is_applying() {
        tx.quit();
    } else if let Some(handle) = HANDLE.get().filter(|_| app.menu_bar.is_shown()) {
        handle.set_dock_icon(false);
    }
}

fn main() {
    // The setup program is this program with the app attached, and it also uninstalls.
    #[cfg(windows)]
    rune_update::win_install::cli::run_if_asked_with_product(|| None, || None);
    rune::set_app_id(system::APP_ID);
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
    // On a Mac, the window's buttons are in the middle of the toolbar, which is 48 points tall.
    let chrome = Chrome { full_size_content: true, traffic_lights: Some((16.0, 17.0)), drag_regions: true };
    let mut app = rune::App::new(spec)
        .chrome(chrome)
        .keep_running()
        .on_close(closed)
        .on_reopen(|_, _, _| {
            HANDLE.get().inspect(|handle| tray::show(handle));
            true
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
    if std::env::args().any(|arg| arg == system::BACKGROUND) {
        app = app.windowless().args([]);
    }
    HANDLE.set(app.handle()).ok();
    app.run();
}
