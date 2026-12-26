//! What Sorta did, day by day. A line opens to show its files below the folders they went to, and a field
//! at the top finds a file by its name and says where it is now.

use sorta_core::t;
use std::borrow::Cow;

use rune::{El, GrowthSpec, Key, KeyEvent, Mods, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Kit, TextInput, glyphs};
use sorta_core::{Operation, Record};

use super::files::small_picture;
use super::folder::{group_name, symbol};
use super::pages::{scrolling, sheet};
use super::{ChildIf, Quiet, SEARCH, accent, centered_under, drawings, label, objects, small};
use crate::history::{At, Entry, Group, Line, day, day_name, note, now};
use crate::rows::{GroupIcon, file_name, files};
use crate::rule::{files_in_list, title_of};
use crate::state::App;

const LINE: f32 = 36.0;
const DAY: f32 = 44.0;
/// The arrow of an entry, or the picture of a file.
const MARK: f32 = 28.0;
/// As wide as t!("Sort again"), so that everything before it lines up.
const SIDE: f32 = 84.0;
/// A rule without a name says which files it takes, which can be long.
const RULE: f32 = 240.0;

pub fn page(app: &App, k: &Kit) -> El {
    let Some(past) = &app.history else { return col() };
    if past.is_empty() {
        return centered_under(
            k,
            drawings::clock(92.0).mb(4.0),
            t!("Nothing yet"),
            t!("Everything Sorta does is listed here, so you can undo it."),
        );
    }
    let find = TextInput::new(&app.finding);
    let find = if app.finding.text.is_empty() { find } else { find.clear_button() };
    let find = find
        .label(t!("Find a file"))
        .placeholder(t!("Find a file"))
        .leading_icon(&glyphs::SEARCH)
        .height(SEARCH)
        .width(None)
        .on_edit(|app: &mut App| &mut app.finding)
        .on_change(|app: &mut App, _| app.find_files())
        .on_action(|app: &mut App, tx: &mut Tx| {
            app.finding = Default::default();
            app.find_files();
            tx.focus("find-file", false);
        })
        .on_key_preview(|app: &mut App, event: &KeyEvent, _| {
            let clears = event.key == Key::Escape && event.mods == Mods::NONE && !app.finding.text.is_empty();
            if clears {
                app.finding = Default::default();
                app.find_files();
            }
            clears
        })
        .quiet(k)
        .key("find-file");
    let find = row().grow(1.0).min_w(0.0).child(find);
    let work = app.folder.work.as_ref().filter(|work| app.is_applying() && work.is_slow()).map(|work| {
        let stop = Button::new(t!("Stop")).on_press(|app: &mut App| app.cancel()).build(k).key("stop");
        row().gap(12.0).center_y().child(small(k, work.label.clone()).key("working").role("status")).child(stop)
    });
    let top = row().w_full().max_w(720.0).px(24.0).pt(12.0).pb(8.0).gap(16.0).center_y();
    let top = top.child(find).child_if(work);
    if app.history_lines.is_empty() {
        let words = app.finding.text.trim();
        let (title, detail) = if words.is_empty() {
            (t!("Nothing to undo"), t!("What Sorta does from now on is listed here.").to_owned())
        } else {
            (
                t!("Nothing found"),
                t!("Sorta didn't move a file with \u{201c}{words}\u{201d} in its name.", words = words),
            )
        };
        let drawing = if words.is_empty() { drawings::clock(92.0) } else { drawings::magnifier(92.0) };
        let nothing = centered_under(k, drawing.mb(4.0), title, detail).key("nothing-found").role("status");
        return col().w_full().child(top).child(nothing.grow(1.0).min_h(0.0));
    }
    let kit = k.clone();
    let list = col()
        .key("changes")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            app.history_lines.len(),
            LINE,
            |app: &App, i| Cow::Owned(app.history_lines.get(i).map(|line| key(app, line)).unwrap_or_default()),
            move |app: &App, i| app.history_lines.get(i).map(|line| draw(app, line, &kit)).unwrap_or_else(row),
        )
        .virtual_rows_version(app.history_version);
    // Looking for something else starts at the top again.
    let place = if app.finding.text.trim().is_empty() { "history-list" } else { "history-found" };
    let list = scrolling(sheet("history-page").pt(0.0).child(list)).key(place);
    col().w_full().child(top).child(list.grow(1.0).min_h(0.0))
}

fn past(app: &App) -> &[sorta_core::Past] {
    app.history.as_deref().unwrap_or_default()
}

fn key(app: &App, line: &Line) -> String {
    match line {
        Line::Day(day) => format!("day:{day}"),
        Line::Entry(entry) => app.entries[*entry].key.clone(),
        Line::Root(entry, path) => format!("root:{}:{path}", app.entries[*entry].key),
        Line::Folder(group) => group.key.clone(),
        Line::File((change, file), _) | Line::Found((change, file)) => {
            let record = &past(app)[*change].record;
            format!("file:{}:{}", record.id, record.operations[*file].destination)
        }
        Line::More(_) => "more".into(),
    }
}

fn draw(app: &App, line: &Line, k: &Kit) -> El {
    match line {
        Line::Day(day) => {
            let name = text(day_name(*day)).font(k.ty.ui_medium).color(k.c.text_base).role("heading");
            row().w_full().h(DAY).px(8.0).pb(6.0).items_end().child(name)
        }
        Line::Entry(i) => entry(app, &app.entries[*i], k),
        Line::Root(_, path) => base().pl(8.0 + MARK).items_end().pb(6.0).child(small(k, file_name(path).to_owned())),
        Line::Folder(group) => folder(app, group, k),
        Line::File(at, says_rule) => {
            let (name, note) = note(&past(app)[at.0], at.1);
            file(app, *at, name, note, 8.0 + 2.0 * MARK, *says_rule, k)
        }
        Line::Found(at) => {
            let past = &past(app)[at.0];
            let (name, place) = now(past, at.1);
            let day = day_name(day(&past.record));
            file(app, *at, name, Some(format!("{place}  {day}")), 0.0, true, k)
        }
        Line::More(count) => {
            let more = t!("And {files} more. Type more of the name to find the right one.", files = files(*count));
            base().child(small(k, more).key("more-found"))
        }
    }
}

/// A folder that files went to, which opens to show them.
fn folder(app: &App, group: &Group, k: &Kit) -> El {
    // The Trash is named for a sentence, such as "moved to the Trash". As a heading it has no article.
    let name = if group.name == t!("the Trash") { t!("Trash") } else { &group.name };
    let arrow = if group.open { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_RIGHT };
    let drawing = if group.trash { GroupIcon::Trash } else { GroupIcon::Folder };
    let key = group.key.clone();
    let rule = group.rule.and_then(|at| by(app, at, k));
    let toggle = row().grow(1.0).min_w(0.0).h_full().gap(8.0).center_y();
    let toggle = toggle
        .role("button")
        .focusable(true)
        .expanded(group.open)
        .label(format!("{name}, {}", files(group.files)))
        .on_press(move |app: &mut App| app.toggle_folder(&key))
        .child(row().w(MARK).min_w(MARK).justify_center().child(icon(arrow, 16.0).color(k.c.icon_muted)))
        .child(symbol(k, drawing, group.files, group.open, false))
        .child(group_name(name, k).truncate_middle().shrink().min_w(0.0))
        .child(small(k, files(group.files)));
    let line = base().pl(8.0 + MARK).gap(12.0).radius(k.radius.md).hover_fill(k.c.hover);
    line.child(toggle).child_if(rule).child(side(None))
}

fn base() -> El {
    row().w_full().h(LINE).px(8.0).gap(8.0).center_y()
}

fn side(button: Option<El>) -> El {
    row().w(SIDE).min_w(SIDE).justify_end().child_if(button)
}

fn entry(app: &App, entry: &Entry, k: &Kit) -> El {
    let past = past(app);
    // Someone who wants a file finds it by its name, and by its picture.
    if let Some(at) = entry.only(past).filter(|_| entry.is_done(past)) {
        let record = &past[at.0].record;
        return line(
            app,
            at,
            &entry.title(past),
            when(app, entry.state(past), record),
            entry.is_undone(past),
            0.0,
            true,
            k,
        );
    }
    let (record, title, undone) = (&past[entry.changes[0]].record, entry.title(past), entry.is_undone(past));
    let mut when = when(app, entry.state(past), record);
    if entry.is_of_several(past) {
        let time = record.created_at.to_zoned(jiff::tz::TimeZone::system()).strftime("%H:%M").to_string();
        let place = format!("{}, {time}", t!("All folders"));
        when = entry.state(past).map(|state| format!("{state}  {place}")).unwrap_or(place);
    }
    let ids = entry.ids(past);
    let button = if entry.can_undo(past) {
        let undo = Button::new(t!("Undo")).on_press(move |app: &mut App| app.undo_changes(ids.clone()));
        Some((undo, "undo", t!("Undo: {title}", title = title)))
    } else {
        let again = Button::new(t!("Sort again")).on_press(move |app: &mut App| app.sort_changes_again(ids.clone()));
        entry.can_sort(past).then(|| (again, "sort-again", t!("Sort again: {title}", title = title)))
    };
    let button = button.map(|(button, what, label)| {
        let button = button.variant(ButtonVariant::GhostMuted).disabled(app.is_applying()).build(k);
        let button = button.key(format!("{what}:{}", entry.key)).label(label);
        if what == "undo" { button } else { button.group_opacity(0.0, 1.0) }
    });
    let (open, key) = (app.opened.contains(&entry.key), entry.key.clone());
    let mut left = row().grow(1.0).min_w(0.0).h_full().gap(8.0).center_y();
    let mut mark = row().w(MARK).min_w(MARK).justify_center();
    if entry.is_done(past) {
        let arrow = if open { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_RIGHT };
        mark = mark.child(icon(arrow, 16.0).color(k.c.icon_muted));
        left = left
            .role("button")
            .focusable(true)
            .expanded(open)
            .label(format!("{title}, {when}"))
            .key(format!("open:{key}"))
            .on_press(move |app: &mut App| app.toggle_entry(&key));
    }
    let title = label(k, title).color(if undone { k.c.text_muted } else { k.c.text_base });
    let left = left
        .child(mark)
        .child(title.truncate_middle().shrink().min_w(0.0))
        .child(row().grow(1.0).justify_end().child(small(k, when)));
    base().gap(12.0).radius(k.radius.md).hover_fill(k.c.hover).hover_group().child(left).child(side(button))
}

/// Such as "1 put back  Downloads, 19:36", without the folder if Sorta only worked in one.
fn when(app: &App, state: Option<String>, record: &Record) -> String {
    let time = record.created_at.to_zoned(jiff::tz::TimeZone::system()).strftime("%H:%M").to_string();
    let is_only = past(app).iter().all(|past| past.record.folder() == record.folder());
    let place = if is_only { time } else { format!("{}, {time}", file_name(&record.folder())) };
    state.map(|state| format!("{state}  {place}")).unwrap_or(place)
}

fn file(app: &App, at: At, name: &str, note: Option<String>, indent: f32, says_rule: bool, k: &Kit) -> El {
    let past = &past(app)[at.0];
    let undone = past.record.is_put_back(&past.record.operations[at.1].destination);
    line(app, at, name, note.unwrap_or_default(), undone, indent, says_rule, k)
}

/// The names of the files that go back together with this one.
fn others(record: &Record, op: &Operation) -> Vec<String> {
    let set = record.operations.iter().filter(|other| other.set(false) == op.set(false));
    set.filter(|other| other.destination != op.destination).map(|other| file_name(&other.destination).into()).collect()
}

/// The rule that moved a file. A press opens it.
fn by(app: &App, at: At, k: &Kit) -> Option<El> {
    let record = &past(app)[at.0].record;
    let op = &record.operations[at.1];
    let rule = sorta_core::rule_behind(&record.rules, &record.operations, op)?;
    let (id, destination) = (record.id.clone(), op.destination.clone());
    let words = rule.name.clone().unwrap_or_else(|| files_in_list(&rule));
    let label = t!("Change the {rule} rule: {words}", rule = title_of(&rule), words = files_in_list(&rule));
    let press = row()
        .max_w(RULE)
        .min_w(0.0)
        .px(6.0)
        .h(24.0)
        .gap(6.0)
        .center_y()
        .radius(k.radius.md)
        .hover_fill(k.c.hover)
        .role("button")
        .focusable(true)
        .label(label.clone())
        .help(label)
        .key(format!("rule:{}:{destination}", record.id))
        .on_press(move |app: &mut App| app.open_rule_behind(&id, &destination))
        .child(icon(&glyphs::FILE_TEXT, 14.0).color(k.c.icon_muted))
        .child(small(k, words).truncate().shrink().min_w(0.0));
    Some(press)
}

/// A line about one file: its picture, some words, a note, and the button when the pointer or the keyboard is there.
#[allow(clippy::too_many_arguments)]
fn line(app: &App, at: At, words: &str, note: String, undone: bool, indent: f32, says_rule: bool, k: &Kit) -> El {
    let past = &past(app)[at.0];
    let (record, op, now) = (&past.record, &past.record.operations[at.1], &past.files[at.1]);
    let (id, destination) = (record.id.clone(), op.destination.clone());
    let name = file_name(&op.destination);
    // Until Sorta has looked, there may be nothing to undo.
    let known = past.is_complete || past.files.len() == 1;
    let button = if known && record.can_undo() && now.can_undo() {
        let undo = Button::new(t!("Undo")).on_press(move |app: &mut App| app.undo_file(&id, &destination));
        Some((undo, "undo", t!("Undo {name}", name = name)))
    } else {
        let again = Button::new(t!("Sort again")).on_press(move |app: &mut App| app.sort_file_again(&id, &destination));
        now.can_sort.then(|| (again, "sort-again", t!("Sort {name} again", name = name)))
    };
    let whole = record.operations.len() == 1 && indent == 0.0 && app.finding.text.trim().is_empty();
    let button = button.map(|(button, what, label)| {
        let button = button.variant(ButtonVariant::GhostMuted).disabled(app.is_applying()).build(k);
        let button = button.key(format!("{what}:{}:{}", record.id, op.destination)).label(label);
        // The lines of whole changes always say that they can be undone.
        let button = if whole && what == "undo" { button } else { button.group_opacity(0.0, 1.0) };
        match others(record, op).as_slice() {
            [] => button,
            [other] => button.help(t!("Together with {name}", name = other)),
            others => button.help(t!("Together with {files} that belong to it", files = files(others.len()))),
        }
    });
    let picture = match &now.path {
        Some(path) => small_picture(app, k, &path.to_string_lossy()),
        None => {
            // The file isn't there to ask, and its path is not in the folder on screen.
            let ending = op.destination.rsplit_once('.').map_or("", |(_, ending)| ending).to_lowercase();
            let symbol = if op.folder { accent::tinted(&objects::FOLDER) } else { objects::file(&ending) };
            let symbol = icon(symbol, 24.0);
            row().w(MARK).min_w(MARK).h(MARK).center_y().justify_center().child(symbol)
        }
    };
    let title = label(k, words.to_owned()).color(if undone { k.c.text_muted } else { k.c.text_base });
    let note_text = small(k, note.clone()).truncate().shrink().min_w(0.0);
    let mut show = row()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .gap(8.0)
        .center_y()
        .child(picture)
        .child(title.truncate_middle().shrink().min_w(80.0))
        .child(row().grow(1.0).shrink().min_w(0.0).justify_end().child(note_text));
    if let Some(path) = now.path.clone() {
        show = show
            .role("button")
            .focusable(true)
            .label(if note.is_empty() {
                t!("Show {name}", name = words)
            } else {
                t!("Show {name}, {note}", name = words, note = note)
            })
            .help(t!("Show this file in its folder"))
            .key(format!("show:{}:{}", record.id, op.destination))
            .on_press(move |app: &mut App, tx: &mut Tx| {
                if let Err(e) = tx.reveal_path(&path) {
                    app.history_note = Some(t!("Couldn't show the file: {error}", error = e));
                }
            });
    }
    let rule = says_rule.then(|| by(app, at, k)).flatten();
    let line = base().pl(8.0 + indent).gap(12.0).radius(k.radius.md).hover_fill(k.c.hover).hover_group();
    line.child(show).child_if(rule).child(side(button))
}
