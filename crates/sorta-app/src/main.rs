//! The desktop app. Choose a folder, look at what would change, press one button.
//!
//! `cargo run -p sorta-app` opens the window. `-- --snap out.png --settle --scene sort` draws it
//! to a picture without one.

#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod all;
mod app_icon;
mod back;
mod builder;
mod dropped;
mod finished;
mod global;
mod history;
mod ideas;
mod jump;
mod lesson;
mod parts;
mod pictures;
mod rename;
mod right_click;
mod rows;
mod rule;
#[cfg(any(test, debug_assertions))]
mod scenes;
mod scrub;
mod settings;
mod settings_window;
mod shortcuts;
mod show;
mod skill;
mod state;
mod system;
mod templates;
#[cfg(test)]
mod tests;
mod toy;
mod tray;
mod typed;
mod update;
mod view;
mod watch_command;
mod ways;

use std::sync::Arc;

use rune::{AppSpec, Chrome, Tx};
use sorta_core::Sorta;
use sorta_core::i18n::{Lang, set_language};

use crate::state::App;
use crate::tray::HANDLE;

fn sorta() -> Sorta {
    Sorta::from_env().unwrap_or_else(|_| Sorta::new(std::env::temp_dir().join("sorta")))
}

fn init() -> App {
    App::new(sorta(), std::env::home_dir())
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
    if let Some(handle) = HANDLE.get() {
        handle.set_color_scheme(app.settings.theme.scheme());
    }
    app.load_history();
    app.note_program();
    app.show_added();
    system::refresh_command(app.settings.command.clone(), app.link.clone());
    update::look_for_updates(app);
    app.watched.start(app.sorta.clone(), app.link.clone());
    // Keys can only be taken once the app is running, which it isn't yet here.
    app.link.send(App::start_hotkey);
    if !app.settings.no_right_click {
        // Again on each start, because the app may have moved. It still opens folders without this.
        right_click::add().ok();
    }
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let cwd = std::env::current_dir().ok();
    if let Some(folder) = right_click::wanted(&args, cwd.as_deref()) {
        app.sort_from_outside(&[folder]);
    }
    watch_command::run(app, &args, cwd.as_deref());
}

/// The serif of the website, for the large titles. The rest keeps the font of the kit.
const FRAUNCES: &[u8] = include_bytes!("../../../assets/fraunces.ttf");

fn poll(app: &mut App, _: f64, tx: &mut Tx) -> bool {
    if !std::mem::replace(&mut app.has_fonts, true) {
        tx.add_font(FRAUNCES);
    }
    let changed = app.receive() | app.tick(tx);
    tray::sync(app);
    changed
}

/// The app stays in the menu bar, unless that would leave nothing to see and nothing to do.
fn closed(app: &mut App, tx: &mut Tx) {
    if !app.menu_bar.is_shown() && app.settings.watched().is_empty() && !app.is_applying() {
        tx.quit();
    } else if let Some(handle) = HANDLE.get().filter(|_| app.menu_bar.is_shown()) {
        // With Settings still open, the Dock and the menus stay.
        if !app.settings_window.is_open() {
            handle.set_dock_icon(false);
        }
    }
}

fn main() {
    // The setup program is this program with the app attached, and it also uninstalls.
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some("--uninstall-cleanup") {
        right_click::remove().ok();
    }
    #[cfg(windows)]
    rune_update::win_install::cli::run_if_asked_with_product(|| None, || None);
    rune::set_app_id(system::APP_ID);
    if !rune::is_headless() && (!rune::single_instance(system::APP_ID) || update::switch()) {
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
    // Before the menus, which are made once. `SORTA_LANG` is for pictures of the app in another language.
    let settings = settings::Settings::load(sorta().data_dir(), None);
    let asked = std::env::var("SORTA_LANG").ok().and_then(|code| Lang::of(&code));
    set_language(asked.unwrap_or_else(|| settings.language()));
    // On a Mac, the window's buttons are in the middle of the toolbar, which is 48 points tall.
    let chrome = Chrome { full_size_content: true, traffic_lights: Some((16.0, 17.0)), drag_regions: true };
    if settings.app_icon.is_some() {
        app_icon::show(settings.app_icon.as_deref());
    }
    let mut app = rune::App::new(spec)
        .chrome(chrome)
        .on_key_capture(shortcuts::on_key)
        .keep_running()
        .on_close(closed)
        .on_reopen(|_, _, _| {
            tray::show();
            true
        })
        .on_open_files(|app: &mut App, paths, _| {
            if let Some(path) = paths.first() {
                app.open_folder(path.clone());
            }
        })
        // Another start of the app, with its arguments. Only one stays open.
        .on_open_args(|app: &mut App, launch, _| {
            // `sorta watch` works in the background.
            if watch_command::run(app, &launch.args, launch.cwd.as_deref()) {
                return;
            }
            match right_click::wanted(&launch.args, launch.cwd.as_deref()) {
                Some(folder) => right_click::open(app, &[folder]),
                None => tray::show(),
            }
        })
        .on_service(right_click::SERVICE, |app: &mut App, input, _| right_click::open(app, &input.files));
    // Windows: one bar in the app's own color, where the system's title bar and a strip of menus were. Rune draws the
    // window's buttons at its end. What the menus did has its keys and its place in the window.
    if cfg!(windows) {
        app = app.titlebar(rune::Titlebar::new(view::TITLE_BAR));
    }
    for item in shortcuts::menu(false) {
        app = app.menu_item(item);
    }
    let has = |flag: &str| std::env::args_os().any(|arg| arg == flag);
    if has(right_click::SORT) {
        app = app.args([]);
    } else if has(system::BACKGROUND) {
        app = app.windowless().args([]);
    }
    HANDLE.set(app.handle()).ok();
    app.run();
}
