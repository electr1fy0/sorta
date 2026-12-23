//! The small window at the menu bar icon: what arrived today, where it is now, a way back, and a switch
//! for watching. It has to stay small, so the folders have their switches in the app.

use jiff::tz::TimeZone;
use rune::{Cx, El, Icon, ScrollSpec, SystemMaterial, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Switch, glyphs};
use sorta_core::Past;

use super::{ChildIf, divider, muted, small, theme, trouble};
use crate::rows::{file_name, files, folder_of, folders, whereabouts};
use crate::state::{App, Arrival, Today};
use crate::tray;

pub const WIDTH: f32 = 360.0;
const BAR: f32 = 44.0;
const LINE: f32 = 52.0;
/// The corners of the window, which the glass follows.
pub const RADIUS: f32 = 12.0;

/// Tall enough for a handful of files. The rest scroll.
pub fn height(app: &App) -> f32 {
    let trouble = if app.troubles.is_empty() { 0.0 } else { LINE };
    // What was just dropped comes on top of the others.
    let more = if app.drops.is_busy() { 2 } else { 0 };
    let note = if app.drops.is_busy() || app.drops.note.is_some() { LINE } else { 0.0 };
    3.0 * BAR + trouble + note + LINE * (app.today().len() + more).clamp(2, 6) as f32
}

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    tray::set_still(cx.system_reduced_motion());
    let mut k = theme(cx.system_dark());
    // Switches that are off, which the kit draws white on white.
    k.c.layer_04 = k.c.text_muted.alpha(0.4);
    let arrivals = app.arrivals();
    let count = (!arrivals.is_empty()).then(|| small(&k, files(arrivals.len())));
    let header = row()
        .w_full()
        .h(BAR)
        .px(14.0)
        .gap(8.0)
        .center_y()
        .child(text("Today").font(k.ty.ui_medium).color(k.c.text_base).role("heading"))
        .child(row().grow(1.0))
        .child_if(count);
    let list = if arrivals.is_empty() {
        nothing(app, &k)
    } else {
        let busy = app.is_applying() || app.drops.is_busy();
        let mut list = col().w_full();
        // The folder says little when every file arrived in the same one.
        let several = arrivals.iter().any(|arrival| arrival.record.folder() != arrivals[0].record.folder());
        for today in app.today() {
            list = list.child(match today {
                Today::File(arrival) => line(&arrival, several, busy, &k),
                Today::Many { past, count } => many(past, count, busy, &k),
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
        let show = Button::new("Show").on_press(move |app: &mut App, tx: &mut Tx| {
            app.open_folder(path.clone());
            tx.close_window();
            tray::show();
        });
        let title = small(&k, title).color(k.c.text_base).wrap().grow(1.0).min_w(0.0);
        let line = row().key("trouble").w_full().px(14.0).py(8.0).gap(10.0).center_y();
        Some(line.child(title).child(show.build(&k).key("show-trouble")))
    });
    // Only a see-through window shows the glass, in place of the fill. That is the one on a Mac.
    col()
        .w_full()
        .h_full()
        .radius(RADIUS)
        .fill(k.c.bg_base)
        .system_material(SystemMaterial::Glass)
        .child(header)
        .child(divider(&k))
        .child_if(trouble)
        .child_if(sorting(app, &k))
        .child_if(stayed)
        .child(list.grow(1.0).min_h(0.0))
        .child_if(note)
        .child(divider(&k))
        .child(watching(app, &k))
        .child(divider(&k))
        .child(footer(app, &k))
        .on_drop_files(|app: &mut App, paths, _| app.drop_files(paths.to_vec()))
}

/// How far a drop is that takes a while.
fn sorting(app: &App, k: &Kit) -> Option<El> {
    let work = app.drops.work.as_ref().filter(|work| work.is_slow())?;
    let far = match work.total {
        0 => work.label.clone(),
        total => format!("{} {} of {total}", work.label, work.completed),
    };
    let stop = Button::new("Stop").on_press(|app: &mut App| app.stop_dropped()).build(k).key("stop-dropped");
    let line = row().key("sorting").w_full().px(14.0).py(8.0).gap(10.0).center_y();
    Some(line.child(small(k, far).color(k.c.text_base).grow(1.0).min_w(0.0)).child(stop))
}

fn nothing(app: &App, k: &Kit) -> El {
    let watched = app.settings.watched();
    const DROP: &str = if cfg!(target_os = "macos") {
        " You can also drop files on the icon."
    } else if cfg!(target_os = "linux") {
        " You can also drop files here."
    } else {
        ""
    };
    let (title, detail) = if !watched.is_empty() {
        ("Nothing new today", format!("Files that arrive in {} are sorted and listed here.", folders(&watched)))
    } else if app.settings.paused {
        ("Watching is off", "Files that arrive now stay where they are.".to_owned())
    } else {
        ("No folder is watched", "Open one in Sorta and turn on Watch for new files.".to_owned())
    };
    col()
        .key("arrivals-empty")
        .w_full()
        .items_center()
        .justify_center()
        .gap(4.0)
        .px(28.0)
        .child(text(title).font(k.ty.ui_medium).color(k.c.text_base))
        .child(muted(k, detail + DROP).wrap().align(rune::Align::Center))
}

/// A change of many files, which has its files in the history.
fn many(past: &Past, count: usize, busy: bool, k: &Kit) -> El {
    let record = &past.record;
    let time = record.created_at.to_zoned(TimeZone::system()).strftime("%H:%M");
    let (name, id) = (files(count), record.id.clone());
    let detail = format!("{time}  {}", file_name(&record.folder()));
    let undo = past.can_undo().then(|| {
        let id = record.id.clone();
        let undo = Button::new("Undo").disabled(busy).on_press(move |app: &mut App| app.undo(&id));
        undo.build(k).key(format!("undo:{}", record.id)).label(format!("Undo {name}"))
    });
    let show = file_line(k, &glyphs::COPY, name.clone(), detail.clone())
        .role("button")
        .label(format!("Show {name}, {detail}"))
        .help("Show these files in History")
        .key(format!("show:{}", record.id))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.open_history();
            if !app.opened.contains(&id) {
                app.toggle_change(&id);
            }
            tx.close_window();
            tray::show();
        });
    row().w_full().h(LINE).px(14.0).gap(10.0).center_y().hover_fill(k.c.hover).child(show).child_if(undo)
}

/// An icon with a name and what there is to know about it.
fn file_line(k: &Kit, symbol: &'static Icon, name: String, detail: String) -> El {
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(text(name).font(k.ty.ui).color(k.c.text_base).truncate())
        .child(small(k, detail).truncate());
    let line = row().grow(1.0).min_w(0.0).h_full().gap(10.0).center_y();
    line.child(icon(symbol, 16.0).color(k.c.icon_base)).child(words)
}

fn line(arrival: &Arrival, several: bool, busy: bool, k: &Kit) -> El {
    let (record, op, file) = (arrival.record, arrival.operation, arrival.file);
    let (id, destination) = (record.id.clone(), op.destination.clone());
    let root = record.folder();
    let root = file_name(&root);
    let time = record.created_at.to_zoned(TimeZone::system()).strftime("%H:%M");
    let folder = |rel: &str| match record.inside(rel) {
        Some(inside) if several && inside.contains('/') => format!("{root}/{}", folder_of(record, rel)),
        _ => folder_of(record, rel),
    };
    let (old, new) = (file_name(&op.source), file_name(&op.destination));
    let (name, became) = whereabouts(arrival.past, arrival.index, folder);
    let place = became.unwrap_or_else(|| match folder(&op.destination) {
        place if old == new => place,
        place => format!("{place}, was {old}"),
    });
    let side = if file.can_undo() {
        let undo = Button::new("Undo").on_press(move |app: &mut App| app.undo_file(&id, &destination));
        Some((undo, "undo", format!("Undo {name}")))
    } else {
        let again = Button::new("Sort again").on_press(move |app: &mut App| app.sort_again(&id, Some(&destination)));
        file.can_sort.then(|| (again, "sort-again", format!("Sort {name} again")))
    };
    let side = side.map(|(button, key, label)| {
        button.disabled(busy).build(k).key(format!("{key}:{}:{}", record.id, op.destination)).label(label)
    });
    let mut show = file_line(k, &glyphs::FILE, name.to_owned(), format!("{time}  {place}"));
    if let Some(path) = file.path.clone() {
        show = show
            .role("button")
            .label(format!("Show {name}, {place}, {time}"))
            .help("Show this file")
            .key(format!("show:{}:{}", record.id, op.destination))
            .on_press(move |app: &mut App, tx: &mut Tx| {
                if let Err(e) = tx.reveal_path(&path) {
                    app.history_note = Some(format!("Couldn't show the file: {e}"));
                }
            });
    }
    row().w_full().h(LINE).px(14.0).gap(10.0).center_y().hover_fill(k.c.hover).child(show).child_if(side)
}

/// The switch for everything, and the way to the ones for each folder.
fn watching(app: &App, k: &Kit) -> El {
    let on = !app.settings.watched().is_empty();
    let switch = Switch::new(on)
        .label("Watch your folders")
        .hide_label()
        .disabled(!app.settings.can_watch())
        .on_toggle(move |app: &mut App| app.set_paused(on))
        .build(k)
        .key("watch");
    let choose = Button::new("Folders…")
        .variant(ButtonVariant::Ghost)
        .on_press(|app: &mut App, tx: &mut Tx| {
            app.open_settings();
            tx.close_window();
            tray::show();
        })
        .build(k)
        .key("choose-watched");
    let title = text("Watch for new files").font(k.ty.ui_medium).color(k.c.text_base);
    let title = title.grow(1.0).min_w(0.0);
    row().w_full().h(BAR).px(14.0).gap(10.0).center_y().child(title).child(choose).child(switch)
}

fn footer(app: &App, k: &Kit) -> El {
    let restart = app.updates.is_ready().then(|| {
        let restart = Button::new("Restart to update").on_press(|app: &mut App| app.restart_to_update());
        restart.build(k).key("restart-to-update").mr(8.0)
    });
    let open = Button::new("Open Sorta")
        .on_press(|_: &mut App, tx: &mut Tx| {
            tx.close_window();
            tray::show();
        })
        .build(k)
        .key("open-sorta");
    let quit = Button::new("Quit")
        .variant(ButtonVariant::Ghost)
        .on_press(|_: &mut App, tx: &mut Tx| tx.quit())
        .build(k)
        .key("quit");
    row().w_full().h(BAR).pl(4.0).pr(14.0).center_y().child(quit).child(row().grow(1.0)).child_if(restart).child(open)
}
