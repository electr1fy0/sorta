//! The icon in the menu bar or system tray. It keeps Sorta within reach after its window is closed.
//! A click with either button opens a window with today's files and a switch for watching. On a Mac, files that
//! are dropped on it are sorted. Windows tells nobody about that, so there a pin keeps the window open, and the
//! files are dropped on the window.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rune::{
    AppHandle, Display, Key, KeyEvent, SharedWindowSpec, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx,
    WindowHandle, WindowOptions,
};

use crate::rows::{file_name, folders};
use crate::state::App;
use crate::system::APP_ID;
use crate::view::arrivals;

pub static HANDLE: OnceLock<AppHandle<App>> = OnceLock::new();

const TODAY: &str = "today";
const OPEN: &str = "open";
const QUIT: &str = "quit";

#[derive(Default)]
pub struct MenuBar {
    icon: Option<Tray>,
    /// It couldn't be made, so don't try again on every change.
    failed: bool,
    tooltip: String,
    /// The window with today's files.
    today: Option<WindowHandle>,
    /// Its menu of what is rarely needed is open.
    pub more: bool,
    /// It stays when something else is clicked, so that files can be dragged to it.
    pub pinned: bool,
    /// Where the icon was when the window opened, and how high the window is.
    placed: Option<([i32; 4], f32)>,
    /// When a click elsewhere closed it.
    left: Option<Instant>,
    /// When the icon started to bounce.
    bounce: Option<Instant>,
    /// When a file was last sorted by itself.
    sorted: Option<Instant>,
    /// What the icon looks like now.
    look: Look,
}

/// How the icon differs from how it usually looks.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Look {
    /// How far each row is off the ground, in pixels.
    lifts: [f32; ROWS.len()],
    /// How much is done of something that takes a while, in percent.
    done: Option<u8>,
}

impl MenuBar {
    /// Whether the user can see it. Some Linux desktops show no such icons.
    pub fn is_shown(&self) -> bool {
        self.icon.as_ref().is_some_and(|icon| icon.host_shown() != Some(false))
    }
}

/// Only for Linux, where some desktops open nothing but a menu. Elsewhere either click opens the window.
fn menu() -> Vec<TrayItem> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let action = |id: &str, label: &str| TrayItem::Action { id: id.into(), label: label.into(), enabled: true };
    vec![action(TODAY, "Today's Files"), action(OPEN, "Open Sorta"), TrayItem::Separator, action(QUIT, "Quit Sorta")]
}

fn tooltip(app: &App) -> String {
    if app.drops.progress().is_some() {
        return "Sorta is sorting your files".into();
    }
    if let Some(path) = app.troubles.keys().next() {
        return format!("Sorta can't watch {}", file_name(&path.to_string_lossy()));
    }
    let watched = app.settings.watched();
    if watched.is_empty() { "Sorta".into() } else { format!("Sorta is watching {}", folders(&watched)) }
}

/// Makes the icon match the settings. It must run on the window's thread.
pub fn sync(app: &mut App) {
    if app.menu_bar.failed || rune::is_headless() {
        return;
    }
    draw(app);
    fit(app);
    let tooltip = tooltip(app);
    if app.menu_bar.tooltip == tooltip {
        return;
    }
    if let Some(icon) = &app.menu_bar.icon {
        icon.set_tooltip(tooltip.clone());
    } else {
        let spec = TraySpec::new(APP_ID, "Sorta", picture(Look::default()))
            .tooltip(tooltip.clone())
            .menu(menu())
            .accept_file_drops(true);
        match Tray::new(spec, answer) {
            Ok(icon) => app.menu_bar.icon = Some(icon),
            Err(_) => app.menu_bar.failed = true,
        }
    }
    app.menu_bar.tooltip = tooltip;
}

fn answer(event: TrayEvent) {
    let Some(handle) = HANDLE.get() else { return };
    match event {
        TrayEvent::Activate { .. } => handle.update(|app, _| toggle_today(app)),
        // The list says how far it is, and what became of the files.
        TrayEvent::FilesDropped(paths) => handle.update(|app, _| {
            app.drop_files(paths);
            show_today(app);
        }),
        TrayEvent::Menu(id) if id == TODAY => handle.update(|app, _| toggle_today(app)),
        TrayEvent::Menu(id) if id == OPEN => show(),
        TrayEvent::Menu(id) if id == QUIT => handle.quit(),
        // The other mouse button. On Linux it has just opened the menu.
        TrayEvent::MenuOpened if !cfg!(target_os = "linux") => handle.update(|app, _| toggle_today(app)),
        _ => {}
    }
}

/// A window that stays open gets as high as what is in it now, and stays by the icon.
fn fit(app: &mut App) {
    if !app.menu_bar.pinned {
        return;
    }
    let height = arrivals::height(app);
    let bar = &mut app.menu_bar;
    let Some((window, (icon, was))) = bar.today.as_ref().zip(bar.placed.as_mut()) else { return };
    if height == *was {
        return;
    }
    *was = height;
    let size = (arrivals::WIDTH, height);
    window.resize_instant(size);
    if let Some(position) = beside(*icon, size, &rune::displays()) {
        window.set_position(position);
    }
}

/// Whether the system asks for less motion, which only a window hears.
static STILL: AtomicBool = AtomicBool::new(false);

pub fn set_still(still: bool) {
    STILL.store(still, Ordering::Relaxed);
}

/// Lets the icon hop once, because files were sorted. Files that arrive one after the other are one reason for
/// it, not many. Someone who just dropped some always sees it.
pub fn bounce(app: &mut App, dropped: bool) {
    const FRAME: Duration = Duration::from_millis(if cfg!(windows) { 33 } else { 16 });
    let bar = &mut app.menu_bar;
    let recent = bar.sorted.replace(Instant::now()).is_some_and(|last| last.elapsed() < Duration::from_secs(10));
    // Linux sends every picture to another program, which is too slow for this.
    let still = STILL.load(Ordering::Relaxed) || cfg!(target_os = "linux");
    if recent && !dropped || still || bar.icon.is_none() || bar.bounce.is_some() {
        return;
    }
    bar.bounce = Some(Instant::now());
    let frames = || {
        let start = Instant::now();
        while start.elapsed() < BOUNCE + 2 * FRAME {
            std::thread::sleep(FRAME);
            let Some(handle) = HANDLE.get() else { return };
            // No window has to be drawn again for it.
            handle.update_if(|app, _| {
                draw(app);
                false
            });
        }
    };
    if rune::task::spawn("sorta-bounce", frames).is_err() {
        bar.bounce = None;
    }
}

const BOUNCE: Duration = Duration::from_millis(560);

/// How high the rows are after this long: a hop and a small one after it. The top row leaves first, and the
/// others follow.
fn lifts(after: Duration) -> [f32; ROWS.len()] {
    const HOPS: [(f32, f32, f32); 2] = [(0.0, 0.3, 4.0), (0.3, 0.18, 1.5)];
    std::array::from_fn(|row| {
        let time = after.as_secs_f32() - row as f32 * 0.02;
        let hop = HOPS.iter().find(|(from, long, _)| time > *from && time < from + long);
        hop.map_or(0.0, |(from, long, high)| {
            let part = (time - from) / long;
            4.0 * high * part * (1.0 - part)
        })
    })
}

/// Makes the icon look like what is going on.
fn draw(app: &mut App) {
    let done = app.drops.progress().map(|done| (done * 100.0) as u8);
    let bar = &mut app.menu_bar;
    if bar.bounce.is_some_and(|start| start.elapsed() >= BOUNCE) {
        bar.bounce = None;
    }
    let look = Look { lifts: bar.bounce.map(|start| lifts(start.elapsed())).unwrap_or_default(), done };
    if let Some(icon) = bar.icon.as_ref().filter(|_| bar.look != look)
        && icon.set_icon(picture(look)).is_ok()
    {
        bar.look = look;
    }
}

pub fn show() {
    if let Some(handle) = HANDLE.get() {
        handle.set_dock_icon(true);
        handle.open();
    }
}

/// Leaves only the icon. Without one there would be no way back, so then Sorta quits.
pub fn close_windows(app: &mut App, tx: &mut Tx) {
    let Some(handle) = HANDLE.get().filter(|_| app.menu_bar.is_shown()) else { return tx.quit() };
    if let Some(window) = app.menu_bar.today.take() {
        window.close();
    }
    handle.close();
}

/// Opens the list of today's files, or closes it.
fn toggle_today(app: &mut App) {
    if let Some(window) = app.menu_bar.today.take().filter(|window| !window.is_closed()) {
        window.close();
        return;
    }
    // A click on the icon takes the focus away from the list first, which has just closed it.
    if app.menu_bar.left.take().is_some_and(|left| left.elapsed() < Duration::from_millis(400)) {
        return;
    }
    app.history_note = None;
    show_today(app);
}

/// Opens the list of today's files, if it isn't open.
fn show_today(app: &mut App) {
    let Some(handle) = HANDLE.get() else { return };
    if app.menu_bar.today.as_ref().is_some_and(|window| !window.is_closed()) {
        return;
    }
    app.load_history();
    app.menu_bar.more = false;
    app.menu_bar.pinned = false;
    let size = (arrivals::WIDTH, arrivals::height(app));
    let icon = app.menu_bar.icon.as_ref();
    let rect = icon.and_then(Tray::rect);
    app.menu_bar.placed = rect.map(|rect| (rect, size.1));
    let position = rect.and_then(|icon| beside(icon, size, &rune::displays()));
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
        .on_key(|app: &mut App, key: &KeyEvent, tx: &mut Tx| {
            // With the menu open, it closes first.
            let escape = key.key == Key::Escape && !app.menu_bar.more;
            if escape {
                tx.close_window();
            }
            escape
        })
        .on_close(|app, _| {
            app.menu_bar.today = None;
            app.menu_bar.more = false;
            app.menu_bar.pinned = false;
            // It has been read, unless it is about files that are still on their way.
            if !app.drops.is_busy() {
                app.drops.note = None;
            }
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
        .macos(|mac| mac.level(MENU_LEVEL).shadow(true).corner_radius(arrivals::RADIUS))
        .windows(|windows| windows.tool_window(true).undecorated_shadow(true));
    spec.options(options).on_focus(|app, focused, tx| {
        if !focused && !app.menu_bar.pinned {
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

/// The rows of the S: where each starts and ends.
const ROWS: [(usize, usize); 5] = [(6, 30), (6, 16), (6, 30), (20, 30), (6, 30)];

/// The S of the app icon, made of five rows, in one colour that the system tints. Every edge is on
/// an even pixel, so the rows stay sharp on screens that show it at half this size.
///
/// While something takes a while, the rows are faint and fill up one by one.
fn picture(look: Look) -> TrayIcon {
    const SIZE: usize = 36;
    const FAINT: f32 = 0.35;
    let mut pixels = vec![0; SIZE * SIZE * 4];
    for (row, (left, right)) in ROWS.into_iter().enumerate() {
        let top = (4 + row * 6) as f32 - look.lifts[row];
        let full =
            look.done.map_or(1.0, |done| (f32::from(done) / 100.0 * ROWS.len() as f32 - row as f32).clamp(0.0, 1.0));
        for line in 0..4 {
            // Between two pixels, both get a part of it.
            let y = (top + line as f32).max(0.0);
            let part = y.fract();
            for (y, share) in [(y as usize, 1.0 - part), (y as usize + 1, part)] {
                for x in left..right {
                    let corner = (x == left || x == right - 1) && (line == 0 || line == 3);
                    let filled = (x - left) as f32 + 0.5 < (right - left) as f32 * full;
                    let ink = if corner { 110.0 } else { 255.0 } * share * if filled { 1.0 } else { FAINT };
                    let alpha: &mut u8 = &mut pixels[(y * SIZE + x) * 4 + 3];
                    *alpha = alpha.saturating_add(ink.round() as u8);
                }
            }
        }
    }
    TrayIcon::rgba(SIZE as u32, SIZE as u32, pixels).point_size(18.0, 18.0).template(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_hops_and_lands_where_it_was() {
        let at = |ms| lifts(Duration::from_millis(ms));
        assert!(at(0) == [0.0; 5] && at(BOUNCE.as_millis() as u64) == [0.0; 5]);
        let highest = (0..560).map(|ms| at(ms)[4]).fold(0.0, f32::max);
        assert!((3.9..=4.0).contains(&highest), "it stays inside the picture");
        // Nothing moves and nothing is faint, so every pixel is as it was drawn.
        assert_eq!(Look::default(), Look { lifts: at(560), done: None });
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
}
