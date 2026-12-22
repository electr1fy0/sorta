//! What Sorta did, newest first. A change opens to show its files: where each came from and went, what
//! became of it, and a way back for just that one.

use std::borrow::Cow;

use jiff::Zoned;
use jiff::tz::TimeZone;
use rune::{El, GrowthSpec, Tx, col, icon, row};
use rune_kit::{Button, ButtonVariant, Callout, Kit, glyphs};
use sorta_core::{Operation, Past, Place, Record, Status};

use super::pages::{scrolling, sheet};
use super::{ChildIf, centered, divider, label, small};
use crate::rows::{PastRow, file_name, files, journey, title, whereabouts};
use crate::state::App;

const CHANGE: f32 = 58.0;
const FILE: f32 = 34.0;
/// Room for "You moved or deleted this" in the smallest window.
const PLACE: f32 = 150.0;
/// As wide as "Sort again", so that everything before it lines up.
const SIDE: f32 = 84.0;

fn when(record: &Record) -> String {
    let then = record.created_at.to_zoned(TimeZone::system());
    let now = Zoned::now();
    let day = if then.date() == now.date() {
        "Today".to_owned()
    } else if now.yesterday().is_ok_and(|yesterday| yesterday.date() == then.date()) {
        "Yesterday".to_owned()
    } else if then.year() == now.year() {
        then.strftime("%-d %b").to_string()
    } else {
        then.strftime("%-d %b %Y").to_string()
    };
    let part = record.undone_by.is_none() && !record.put_back.is_empty();
    let put_back = if part { format!("  {} put back", record.put_back.len()) } else { String::new() };
    format!("{day}, {}{put_back}", then.strftime("%H:%M"))
}

/// Why there is nothing to undo.
fn what_became(past: &Past) -> &'static str {
    let any = |place: Place| past.files.iter().any(|file| file.place == place);
    let one = past.files.len() == 1;
    match past.record.status {
        _ if past.record.undone_by.is_some() => "Undone",
        Status::RolledBack => "Put back",
        Status::NeedsAttention => "Interrupted",
        _ if any(Place::MovedOn) => "Moved again later",
        _ if any(Place::PutBack) => "Undone",
        _ if !any(Place::Moved) => "",
        // Sorta only looks for files that it can sort again.
        _ if past.files.iter().any(|file| file.place == Place::Moved && file.path.is_some()) => {
            if one {
                "You moved this"
            } else {
                "You moved these"
            }
        }
        _ => {
            if one {
                "You moved or deleted this"
            } else {
                "You moved or deleted these"
            }
        }
    }
}

pub fn page(app: &App, k: &Kit) -> El {
    let Some(past) = &app.history else { return col() };
    if past.is_empty() {
        return centered(k, &glyphs::CLOCK, "Nothing yet", "Everything Sorta does is listed here, so you can undo it.");
    }
    let kit = k.clone();
    let build = move |app: &App, i: usize| {
        let past = app.history.as_deref().unwrap_or_default();
        let line = app.history_rows.get(i).and_then(|line| match *line {
            PastRow::Change(i) => Some(change(app, past.get(i)?, i == 0, &kit)),
            PastRow::File(i, file) => Some(one_file(app, past.get(i)?, file, &kit)),
        });
        line.unwrap_or_else(row)
    };
    let list = col()
        .key("changes")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(app.history_rows.len(), FILE, |app: &App, i| Cow::Owned(key(app, i).unwrap_or_default()), build)
        .virtual_rows_version(app.history_version);
    let note = app.history_note.as_ref().map(|note| {
        let callout = Callout::neutral().title(note.clone());
        callout.on_close(|app: &mut App| app.history_note = None).build(k).key("history-note").w_full()
    });
    scrolling(sheet("history-page").child_if(note).child(list))
}

fn key(app: &App, i: usize) -> Option<String> {
    let past = app.history.as_ref()?;
    Some(match *app.history_rows.get(i)? {
        PastRow::Change(i) => past.get(i)?.record.id.clone(),
        PastRow::File(i, file) => {
            let record = &past.get(i)?.record;
            format!("{}:{}", record.id, record.operations[file].destination)
        }
    })
}

fn change(app: &App, past: &Past, first: bool, k: &Kit) -> El {
    let (record, busy) = (&past.record, app.is_applying());
    let side = if past.can_undo() {
        let id = record.id.clone();
        let undo = Button::new("Undo").disabled(busy).on_press(move |app: &mut App| app.undo(&id));
        undo.build(k).key(format!("undo:{}", record.id))
    } else {
        let again = past.can_sort().then(|| {
            let id = record.id.clone();
            let again = Button::new("Sort again").on_press(move |app: &mut App| app.sort_again(&id, None));
            again.disabled(busy).build(k).key(format!("sort-again:{}", record.id))
        });
        row().gap(12.0).center_y().child(small(k, what_became(past))).child_if(again)
    };
    let title = format!("{} in {}", title(record), file_name(&record.root));
    let when = when(record);
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(label(k, title.clone()).truncate_middle())
        .child(small(k, when.clone()));
    let mut left = row().grow(1.0).min_w(0.0).h_full().gap(8.0).center_y();
    // The files of an interrupted change can be anywhere.
    if record.status == Status::Done && !record.operations.is_empty() {
        let (open, id) = (app.opened.contains(&record.id), record.id.clone());
        let arrow = if open { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_RIGHT };
        left = left
            .role("button")
            .expanded(open)
            .label(format!("{title}, {when}"))
            .key(format!("open:{}", record.id))
            .on_press(move |app: &mut App| app.toggle_change(&id))
            .child(icon(arrow, 16.0).color(k.c.icon_muted));
    } else {
        left = left.child(row().w(16.0));
    }
    let line = row().w_full().h(CHANGE - 1.0).px(8.0).gap(12.0).center_y().child(left.child(words)).child(side);
    let line = line.radius(k.radius.md).hover_fill(k.c.hover);
    let top = if first { row().w_full().h(1.0) } else { divider(k) };
    col().w_full().child(top).child(line)
}

/// The names of the files that go back together with this one.
fn others(record: &Record, op: &Operation) -> Vec<String> {
    let set = record.operations.iter().filter(|other| other.set(false) == op.set(false));
    set.filter(|other| other.destination != op.destination).map(|other| file_name(&other.destination).into()).collect()
}

fn one_file(app: &App, past: &Past, index: usize, k: &Kit) -> El {
    let (record, op, file) = (&past.record, &past.record.operations[index], &past.files[index]);
    let folder = |rel: &str| rel.rsplit_once('/').map_or(file_name(&record.root), |(folder, _)| folder).to_owned();
    let (name, became) = whereabouts(past, index, folder);
    let place = became.unwrap_or_else(|| journey(record, op));
    let (id, destination) = (record.id.clone(), op.destination.clone());
    // Until Sorta has looked, there may be nothing to undo.
    let side = if past.is_complete && record.can_undo() && file.can_undo() {
        let undo = Button::new("Undo").on_press(move |app: &mut App| app.undo_file(&id, &destination));
        Some((undo, "undo", format!("Undo {name}")))
    } else {
        let again = Button::new("Sort again").on_press(move |app: &mut App| app.sort_again(&id, Some(&destination)));
        file.can_sort.then(|| (again, "sort-again", format!("Sort {name} again")))
    };
    let side = side.map(|(button, key, label)| {
        let button = button.variant(ButtonVariant::GhostMuted).disabled(app.is_applying()).build(k);
        let button = button.key(format!("{key}:{}:{}", record.id, op.destination)).label(label);
        match others(record, op).as_slice() {
            [] => button,
            [other] => button.help(format!("Together with {other}")),
            others => button.help(format!("Together with {} that belong to it", files(others.len()))),
        }
    });
    let mut show = row()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .gap(16.0)
        .center_y()
        .child(
            row()
                .grow(4.0)
                .flex_basis(0.0)
                .min_w(0.0)
                .child(label(k, name.to_owned()).truncate_middle().shrink().min_w(0.0)),
        )
        .child(
            row()
                .grow(1.0)
                .flex_basis(PLACE)
                .min_w(PLACE)
                .child(small(k, place.clone()).truncate().shrink().min_w(0.0)),
        );
    if let Some(path) = file.path.clone() {
        show = show
            .role("button")
            .label(format!("Show {name}, {place}"))
            .help("Show this file")
            .key(format!("show:{}:{}", record.id, op.destination))
            .on_press(move |app: &mut App, tx: &mut Tx| {
                if let Err(e) = tx.reveal_path(&path) {
                    app.history_note = Some(format!("Couldn't show the file: {e}"));
                }
            });
    }
    let line = row().w_full().h(FILE).pl(32.0).pr(8.0).gap(12.0).center_y().radius(k.radius.md).hover_fill(k.c.hover);
    line.child(show).child(row().w(SIDE).min_w(SIDE).justify_end().child_if(side))
}
