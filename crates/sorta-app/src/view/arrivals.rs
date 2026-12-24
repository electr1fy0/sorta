//! The small window at the menu bar icon: what arrived today, where it is now, a way back, and a switch
//! for watching. It has to stay small, so the folders have their switches in the app.

use std::path::Path;

use jiff::tz::TimeZone;
use rune::{Cx, El, PopupItem, PopupMenu, ScrollSpec, SurfaceFit, SystemMaterial, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonSkin, IconButton, IconButtonVariant, Kit, Menu, MenuItem, Switch, glyphs};
use sorta_core::Past;

use super::files::kind;
use super::{ChildIf, divider, muted, small, theme, trouble};
use crate::rows::{file_name, folder_of, whereabouts};
use crate::state::{App, Arrival, Today};
use crate::tray;

pub const WIDTH: f32 = 360.0;
const BAR: f32 = 38.0;
const LINE: f32 = 30.0;
/// The space above and below the list.
const PAD: f32 = 4.0;
/// A message of up to two lines.
const NOTE: f32 = 48.0;
/// The most files in sight before the list scrolls.
const MOST: usize = 10;
/// The size of the picture of a file.
const PICTURE: f32 = 20.0;
/// How wide the end of a line is: the folder, or what points at the line shows instead.
const END: f32 = 92.0;
/// The same for a line that says what became of the file.
const LONG_END: f32 = 148.0;
/// The corners of the window, which the glass follows. Only a Mac's window is see-through there. Elsewhere
/// what is outside a rounded fill shows as black, so the fill is square and the system shapes the window.
pub const RADIUS: f32 = if GLASS { 12.0 } else { 0.0 };

/// A Mac draws the window as glass, and a solid button sits on that like a hole. There a button is a light
/// tint that lets the glass through, and the menu is the system's own.
const GLASS: bool = cfg!(target_os = "macos");

/// Windows tells nobody about files that are dropped on the icon, and the window closes when another one is
/// clicked. So there it can be kept open.
const PINS: bool = cfg!(windows);

static PIN: rune::Icon = rune::Icon {
    name: "sorta-pin",
    view: 16.0,
    body: r#"<path d="M5.5 2.5H10.5M6.5 2.5V7L4.5 9.5H11.5L9.5 7V2.5M8 9.5V14" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

fn button(k: &Kit, label: &'static str) -> Button {
    let button = Button::new(label);
    if !GLASS {
        return button;
    }
    // Of the colour of the words, so it shows over any wallpaper in both themes.
    let tint = k.c.text_base.alpha(0.1);
    button.skin_with(move |skin| ButtonSkin { fill: tint, sheen: None, shadows: Vec::new(), ring: None, ..skin })
}

/// Tall enough for the files of an ordinary day. The rest scroll.
pub fn height(app: &App) -> f32 {
    let trouble = if app.troubles.is_empty() { 0.0 } else { NOTE };
    // What was just dropped comes on top of the others.
    let more = if app.drops.is_busy() { 2 } else { 0 };
    let note = if app.drops.is_busy() || app.drops.note.is_some() { NOTE } else { 0.0 };
    // With one file there is still room for the menu of the bar.
    // With one file there is still room for the menu of the bar.
    BAR + 1.0 + 2.0 * PAD + trouble + note + LINE * (app.today().len() + more).clamp(2, MOST) as f32
}

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    tray::set_still(cx.system_reduced_motion());
    let mut k = theme(app.settings.theme.dark(cx.system_dark()));
    // Switches that are off, which the kit draws white on white.
    k.c.layer_04 = k.c.text_muted.alpha(0.4);
    let arrivals = app.arrivals();
    let list = if arrivals.is_empty() {
        nothing(app, &k)
    } else {
        let busy = app.is_applying() || app.drops.is_busy();
        let mut list = col().w_full().px(6.0).py(PAD).role("list").focus_group();
        // The folder says little when every file arrived in the same one.
        let several = arrivals.iter().any(|arrival| arrival.record.folder() != arrivals[0].record.folder());
        for today in app.today() {
            list = list.child(match today {
                Today::File(arrival) => line(app, &arrival, several, busy, &k),
                Today::Many { past, .. } => many(past, busy, &k),
            });
        }
        col().key("arrivals").w_full().scroll(ScrollSpec { stick_bottom: false }).child(list)
    };
    let said = |key: &'static str, note: &String| {
        row().key(key).w_full().px(14.0).py(8.0).child(small(&k, note.clone()).wrap().shrink())
    };
    let note = app.history_note.as_ref().map(|note| said("arrivals-note", note));
    let stayed = app.drops.note.as_ref().map(|note| said("drop-note", note).role("status"));
    let trouble = app.troubles.keys().next().and_then(|path| {
        let (title, _) = trouble(app, path)?;
        let path = path.clone();
        let show = button(&k, "Show").on_press(move |app: &mut App, tx: &mut Tx| {
            app.open_folder(path.clone());
            tx.close_window();
            tray::show();
        });
        let title = small(&k, title).color(k.c.text_base).wrap().grow(1.0).min_w(0.0);
        let line = row().key("trouble").w_full().px(14.0).py(8.0).gap(10.0).center_y();
        Some(line.child(title).child(show.build(&k).key("show-trouble")))
    });
    let mut layer = Vec::new();
    let bar = bar(app, &k, &mut layer);
    // Only a see-through window shows the glass, in place of the fill. That is the one on a Mac.
    let body = col()
        .w_full()
        .h_full()
        .radius(RADIUS)
        .fill(k.c.bg_base)
        .system_material(SystemMaterial::Glass)
        .child_if(trouble)
        .child_if(sorting(app, &k))
        .child_if(stayed)
        .child(list.grow(1.0).min_h(0.0))
        .child_if(note)
        .child(divider(&k))
        .child(bar);
    rune_kit::root(body, layer).on_drop_files(|app: &mut App, paths, _| app.drop_files(paths.to_vec()))
}

/// The items of the menu behind the three dots, each with its name and what it says.
const FOLDERS: (&str, &str) = ("choose-watched", "Folders…");
const QUIT: (&str, &str) = ("quit", "Quit");

/// How far a drop is that takes a while.
fn sorting(app: &App, k: &Kit) -> Option<El> {
    let work = app.drops.work.as_ref().filter(|work| work.is_slow())?;
    let far = match work.total {
        0 => work.label.clone(),
        total => format!("{} {} of {total}", work.label, work.completed),
    };
    let stop = button(k, "Stop").on_press(|app: &mut App| app.stop_dropped()).build(k).key("stop-dropped");
    let line = row().key("sorting").w_full().px(14.0).py(8.0).gap(10.0).center_y();
    Some(line.child(small(k, far).color(k.c.text_base).grow(1.0).min_w(0.0)).child(stop))
}

fn nothing(app: &App, k: &Kit) -> El {
    let title = if !app.settings.watched().is_empty() {
        "Nothing new today"
    } else if app.settings.paused {
        "Watching is off"
    } else {
        "No folder is watched"
    };
    // There is no icon to drop files on there.
    // A window that stays open can take them.
    let takes = cfg!(target_os = "linux") || app.menu_bar.pinned;
    let title = if takes { format!("{title}. Drop files here to sort them.") } else { title.into() };
    col().key("arrivals-empty").w_full().items_center().justify_center().px(14.0).child(muted(k, title).truncate())
}

/// A change of many files, which has its files in the history.
fn many(past: &Past, busy: bool, k: &Kit) -> El {
    let record = &past.record;
    let time = record.created_at.to_zoned(TimeZone::system()).strftime("%H:%M").to_string();
    let (name, id) = (crate::rows::items(record.operations.iter()), record.id.clone());
    let place = file_name(&record.folder()).to_owned();
    let undo = past.can_undo().then(|| {
        let id = record.id.clone();
        let undo = button(k, "Undo").disabled(busy).on_press(move |app: &mut App| app.undo(&id));
        let undo = undo.build(k).focus_group_item(false);
        undo.key(format!("undo:{}", record.id)).label(format!("Undo {name}"))
    });
    let picture = picture_box().child(icon(&glyphs::COPY, 16.0).color(k.c.icon_base));
    let show = file_line(k, picture, name.clone())
        .role("button")
        .label(format!("Show {name}, {place}, {time}"))
        .help("Show these files in History")
        .key(format!("show:{}", record.id))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.show_change(&id);
            tx.close_window();
            tray::show();
        });
    entry(k, show, place, time, END, undo)
}

fn picture_box() -> El {
    row().w(PICTURE).min_w(PICTURE).h(PICTURE).center_y().justify_center()
}

/// A picture of the file, or what kind of file it is.
fn picture(app: &App, k: &Kit, name: &str, path: Option<&Path>) -> El {
    let pixels = path.and_then(|path| app.pictures.get(path, &app.link));
    let picture = match pixels {
        Some(pixels) => {
            let (width, height) = pixels.size();
            let scale = PICTURE / width.max(height).max(1) as f32;
            let (width, height) = ((width as f32 * scale).max(2.0), (height as f32 * scale).max(2.0));
            row().w(width).h(height).radius(3.0).pixels_fit(&pixels, SurfaceFit::Fill).border(1.0, k.c.border_muted)
        }
        None => icon(kind(app, name), PICTURE),
    };
    picture_box().child(picture)
}

/// The picture and the name. A long name is cut in the middle, so its end still shows.
fn file_line(k: &Kit, picture: El, name: String) -> El {
    let line = row().grow(1.0).min_w(0.0).h_full().gap(8.0).center_y();
    line.child(picture).child(text(name).font(k.ty.ui).color(k.c.text_base).truncate_middle().shrink().min_w(0.0))
}

/// A line of the list. At its end is where the file is. Pointing at the line, or reaching it with the
/// keyboard, shows when it arrived there instead, and the way back.
fn entry(k: &Kit, show: El, place: String, time: String, width: f32, button: Option<El>) -> El {
    let end = || row().w(width).min_w(width).h(LINE).gap(6.0).center_y().justify_end();
    let place = end().group_opacity(1.0, 0.0).child(small(k, place).truncate_middle().shrink().min_w(0.0));
    let over = end().absolute(0.0, 0.0).group_opacity(0.0, 1.0).child(small(k, time)).child_if(button);
    let end = row().w(width).min_w(width).h(LINE).child(place).child(over);
    let line = row().w_full().h(LINE).px(8.0).gap(8.0).center_y().radius(k.radius.md);
    line.hover_fill(k.c.hover).hover_group().child(show).child(end)
}

fn line(app: &App, arrival: &Arrival, several: bool, busy: bool, k: &Kit) -> El {
    let (record, op, file) = (arrival.record, arrival.operation, arrival.file);
    let (id, destination) = (record.id.clone(), op.destination.clone());
    let root = record.folder();
    let root = file_name(&root);
    let time = record.created_at.to_zoned(TimeZone::system()).strftime("%H:%M").to_string();
    let folder = |rel: &str| match record.inside(rel) {
        Some(inside) if several && inside.contains('/') => format!("{root}/{}", folder_of(record, rel)),
        _ => folder_of(record, rel),
    };
    let old = file_name(&op.source);
    let (name, became) = whereabouts(arrival.past, arrival.index, folder);
    let width = if became.is_some() { LONG_END } else { END };
    // What it was called before is too much for the line.
    let was = if became.is_some() || old == name { String::new() } else { format!(", was {old}") };
    let place = became.unwrap_or_else(|| folder(&op.destination));
    let side = if file.can_undo() {
        let undo = button(k, "Undo").on_press(move |app: &mut App| app.undo_file(&id, &destination));
        Some((undo, "undo", format!("Undo {name}")))
    } else {
        let again = button(k, "Sort again").on_press(move |app: &mut App| app.sort_file_again(&id, &destination));
        file.can_sort.then(|| (again, "sort-again", format!("Sort {name} again")))
    };
    let side = side.map(|(button, key, label)| {
        let button = button.disabled(busy).build(k).focus_group_item(false);
        button.key(format!("{key}:{}:{}", record.id, op.destination)).label(label)
    });
    // Only what the line may not have room for, because the tip covers the lines below.
    let cut = name.chars().count() > 24 || !was.is_empty();
    let mut show = file_line(k, picture(app, k, name, file.path.as_deref()), name.to_owned());
    if let Some(path) = file.path.clone() {
        show = show
            .role("button")
            .label(format!("Show {name}, {place}{was}, {time}"))
            .key(format!("show:{}:{}", record.id, op.destination))
            .on_press(move |app: &mut App, tx: &mut Tx| {
                if let Err(e) = tx.reveal_path(&path) {
                    app.history_note = Some(format!("Couldn't show the file: {e}"));
                }
            });
    }
    if cut {
        show = show.help(format!("{name}\n{place}{was}"));
    }
    entry(k, show, place, time, width, side)
}

/// The switch for everything, the way into Sorta, and what is rarely needed.
fn bar(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let on = !app.settings.watched().is_empty();
    let switch = Switch::new(on)
        .label("Watch your folders")
        .hide_label()
        .disabled(!app.settings.can_watch())
        .on_toggle(move |app: &mut App| app.set_paused(on))
        .build(k)
        .key("watch");
    let restart = app.updates.is_ready().then(|| {
        let restart = button(k, "Restart to update").on_press(|app: &mut App| app.restart_to_update());
        restart.build(k).key("restart-to-update")
    });
    // The button for an update needs the room of the word.
    let word = restart.is_none().then(|| small(k, if on { "Watching" } else { "Not watching" }));
    let open = button(k, "Open Sorta")
        .on_press(|_: &mut App, tx: &mut Tx| {
            tx.close_window();
            tray::show();
        })
        .build(k)
        .key("open-sorta");
    let more = more(app, k, layer);
    let line = row().w_full().h(BAR).pl(14.0).pr(8.0).gap(8.0).center_y().child(switch).child_if(word);
    let pin = PINS.then(|| pin(app, k));
    line.child(row().grow(1.0)).child_if(restart).child(open).child_if(pin).child(more)
}

/// Keeps the window open while files are dragged to it from another one.
fn pin(app: &App, k: &Kit) -> El {
    let pinned = app.menu_bar.pinned;
    let help = if pinned { "Close when you click elsewhere" } else { "Keep open, to drop files here" };
    let variant = if pinned { IconButtonVariant::Neutral } else { IconButtonVariant::GhostMuted };
    let pin = IconButton::new(&PIN).variant(variant).help(help);
    pin.on_press(move |app: &mut App| app.menu_bar.pinned = !pinned).build(k).key("pin").label(help)
}

/// What is rarely needed, behind three dots.
fn more(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let dots = IconButton::new(&super::MORE).variant(IconButtonVariant::GhostMuted).help("More");
    if GLASS && rune::popup_menu_supported() {
        let dots = dots.on_press(|_: &mut App, tx: &mut Tx| {
            let menu = PopupMenu::new().item(PopupItem::new(FOLDERS.0, FOLDERS.1)).item(PopupItem::new(QUIT.0, QUIT.1));
            tx.popup_menu(menu, "more", |app: &mut App, picked, tx| match picked {
                Some(id) if id == FOLDERS.0 => folders(app, tx),
                Some(id) if id == QUIT.0 => tx.quit(),
                _ => {}
            });
        });
        return dots.build(k).key("more");
    }
    let dots = dots.on_press(|app: &mut App| app.menu_bar.more = !app.menu_bar.more);
    Menu::new("more")
        .trigger(dots.build(k).key("more"))
        .open(app.menu_bar.more)
        .on_close(|app: &mut App| app.menu_bar.more = false)
        .item(MenuItem::new(FOLDERS.1).key(FOLDERS.0).on_select_tx(folders))
        .item(MenuItem::new(QUIT.1).key(QUIT.0).on_select_tx(|_: &mut App, tx| tx.quit()))
        .build(k, layer)
}

/// Opens the settings, where each folder has its switch.
fn folders(app: &mut App, tx: &mut Tx) {
    app.menu_bar.more = false;
    app.open_settings();
    tx.close_window();
    tray::show();
}
