//! All folders in one list: each with what is waiting in it, as on its own page.

use sorta_core::{full_path, t};
use std::borrow::Cow;

use rune::{El, GrowthSpec, Icon, PointerPress, ScrollSpec, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Kit, Progress, Spinner, glyphs};

use super::folder::{BAR, find_bar, folder_in, group_name, symbol};
use super::{ChildIf, centered_under, drawings, files, label, muted, objects, small};
use crate::all::{AllRow, Found, Part};
use crate::rows::{GroupIcon, Row, file_name, names};
use crate::shortcuts::Command;
use crate::show::ROW_HEIGHT;
use crate::state::{App, Work};

/// Two folders, one behind the other.
pub static FOLDERS: Icon = Icon {
    name: "sorta-folders",
    view: 16.0,
    body: r#"<path d="M4.5 3.5V2.5H7L8.25 3.75H14.5V10.5H13M1.5 5.5H5.5L6.75 6.75H12.5V13.5H1.5V5.5Z" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub fn page(app: &App, k: &Kit) -> El {
    let all = &app.all;
    let bar = find_bar(k, t!("Find files in all your folders"));
    let reading = app.folder.work.is_some();
    let content = if all.is_all_sorted() && !reading {
        let drawing = drawings::playground(&app.toy).key("toy").mb(-20.0);
        centered_under(k, drawing, t!("All sorted"), t!("Every file in your folders is where your rules want it."))
            .key("empty")
    } else {
        list(app, k)
    };
    col().w_full().child(bar).child(content.grow(1.0).min_h(0.0))
}

fn list(app: &App, k: &Kit) -> El {
    let kit = k.clone();
    let list = col()
        .key("changes")
        .w_full()
        .growth(GrowthSpec::default())
        .focus_group()
        .virtual_rows(
            app.all.rows.len(),
            ROW_HEIGHT,
            |app: &App, i| Cow::Owned(app.all.rows.get(i).map(|row| app.all.key(*row)).unwrap_or_default()),
            move |app: &App, i| match app.all.rows.get(i) {
                Some(AllRow::Head(at)) => head(app, *at, &kit),
                Some(AllRow::Line(at, i)) => line(app, *at, *i, &kit),
                None => row().h(ROW_HEIGHT),
            },
        )
        .virtual_rows_version(app.all.version);
    col().w_full().key("list").px(16.0).scroll(ScrollSpec { stick_bottom: false }).child(list)
}

fn base(k: &Kit) -> El {
    row().w_full().h(ROW_HEIGHT).px(8.0).gap(8.0).center_y().radius(k.radius.md)
}

/// How wide the drawing of a folder is at the start of its lines.
const FOLDER: f32 = 24.0;

/// The line that a folder starts with: all of its ticks in one, and what to say about it.
fn head(app: &App, at: usize, k: &Kit) -> El {
    let Some(part) = app.all.parts.get(at) else { return row().h(ROW_HEIGHT) };
    let path = part.path.clone();
    let name = file_name(&part.path.to_string_lossy()).to_owned();
    let saved = app.settings.folder(&part.path);
    let drawing = objects::of(&name, saved.and_then(|folder| folder.icon.as_deref()));
    let tint = saved.and_then(|folder| objects::color(folder.color.as_deref()));
    let operations: Vec<usize> = part.list.plan.iter().flat_map(|plan| 0..plan.operations.len()).collect();
    let waiting = part.list.plan.iter().flat_map(|plan| &plan.operations);
    let count = waiting.clone().count();
    let detail = match &part.found {
        Found::Reading => t!("Reading…").to_owned(),
        Found::Asks => t!("No rules yet").to_owned(),
        Found::Not(why) => why.clone(),
        Found::Ready if part.list.ruleless && part.list.rows.is_empty() => t!("No rules yet").to_owned(),
        Found::Ready if operations.is_empty() && part.list.rows.is_empty() => t!("All sorted").to_owned(),
        Found::Ready if operations.is_empty() => t!("Nothing to move").to_owned(),
        Found::Ready => crate::rows::items(waiting),
    };
    let check = if part.found != Found::Ready || operations.is_empty() {
        row().w(16.0).min_w(16.0)
    } else {
        let chosen = operations.len() - part.list.unchecked.len();
        Checkbox::new(chosen == operations.len())
            .indeterminate(chosen > 0 && chosen < operations.len())
            .label(name.clone())
            .hide_label()
            .on_toggle(move |app: &mut App| app.check_part(at, &operations))
            .build(k)
            .key(format!("all-check:{}", path.display()))
            .focus_group_item(false)
    };
    let opens = part.found == Found::Ready && !part.list.rows.is_empty();
    let open = opens && !part.closed_up;
    let mut title = row().grow(1.0).min_w(0.0).h_full().gap(8.0).center_y();
    let mut mark = row().w(16.0).min_w(16.0);
    if opens {
        mark = mark
            .child(icon(if open { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_RIGHT }, 16.0).color(k.c.icon_muted));
        title = title
            .role("button")
            .focusable(true)
            .expanded(open)
            .label(format!("{name}, {detail}"))
            .on_press(move |app: &mut App| app.toggle_part(at))
            .key(format!("all-open:{}", path.display()));
    }
    let title = title
        .child(mark)
        .child(row().w(28.0).min_w(28.0).justify_center().child(drawings::added_folder(FOLDER, count, drawing, tint)))
        .child(text(name.clone()).font(k.ty.ui_medium).color(k.c.text_base).truncate().shrink().min_w(0.0))
        .child(small(k, detail).truncate().shrink().min_w(0.0));
    let button = match &part.found {
        Found::Reading => None,
        Found::Asks => Some((t!("Choose how to sort…"), ButtonVariant::default())),
        _ => Some((t!("Open"), ButtonVariant::GhostMuted)),
    };
    let button = button.map(|(words, variant)| {
        let go = path.clone();
        let button = Button::new(words)
            .variant(variant)
            .disabled(app.is_applying())
            .on_press(move |app: &mut App| app.open_folder(go.clone()))
            .build(k)
            .key(format!("all-go:{}", path.display()))
            .label(format!("{words}: {name}"));
        // Only the question needs to be seen all the time.
        if part.found == Found::Asks { button } else { button.group_opacity(0.0, 1.0) }
    });
    // There is no toolbar button for them here, so each folder's line has its own.
    let go = path.clone();
    let rules = Button::new(t!("Rules"))
        .variant(ButtonVariant::GhostMuted)
        .disabled(app.is_applying())
        .on_press(move |app: &mut App| app.open_rules(Some(go.clone())))
        .build(k)
        .key(format!("all-rules:{}", path.display()))
        .label(format!("{}: {name}", t!("Rules")))
        .group_opacity(0.0, 1.0);
    base(k).hover_group().hover_fill(k.c.hover).child(check).child(title).child(rules).child_if(button)
}

/// A line of one folder's list, set in below its name.
fn line(app: &App, at: usize, i: usize, k: &Kit) -> El {
    let Some(part) = app.all.parts.get(at) else { return row().h(ROW_HEIGHT) };
    let (Some(plan), Some(line)) = (&part.list.plan, part.list.rows.get(i)) else { return row().h(ROW_HEIGHT) };
    let key = app.all.key(AllRow::Line(at, i));
    let indent = || row().w(24.0).min_w(24.0);
    let list = &part.list;
    let file = |content: El, rel: &str| file_line(app, k, &key, &full_path(&plan.root, rel), content);
    let plain = |rel: &str, extra: Option<El>| {
        let picture = files::thumbnail(app, k, &full_path(&plan.root, rel));
        let name = label(k, file_name(rel).to_owned()).truncate_middle().shrink();
        let content = base(k).child(indent()).child(indent()).child(picture).child(name).child_if(extra);
        file(content.child(folder_in(k, rel)), rel)
    };
    match line {
        Row::Group { key: group, title, detail, operations, hint, icon: mark } => {
            let chosen = operations.iter().filter(|i| !list.unchecked.contains(&plan.operations[**i].id)).count();
            let open = list.toggled.contains(group);
            let check = if operations.is_empty() {
                row().w(16.0).min_w(16.0)
            } else {
                let operations = operations.clone();
                Checkbox::new(chosen == operations.len())
                    .indeterminate(chosen > 0 && chosen < operations.len())
                    .label(title.clone())
                    .hide_label()
                    .on_toggle(move |app: &mut App| app.check_part(at, &operations))
                    .build(k)
                    .key(format!("check:{key}"))
                    .focus_group_item(false)
            };
            let toggle = group.clone();
            // An arrow marks the places that files go to, as one may have the name of a folder above it.
            let goes = matches!(mark, GroupIcon::Folder | GroupIcon::Trash);
            let arrow = row().w(16.0).min_w(16.0).justify_center();
            let arrow = arrow.child_if(goes.then(|| icon(&glyphs::ARROW_RIGHT, 14.0).color(k.c.icon_muted)));
            let open_line = row()
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .gap(8.0)
                .center_y()
                .role("button")
                .focusable(true)
                .expanded(open)
                .label(format!("{title}, {detail}"))
                .on_press(move |app: &mut App| app.toggle_part_group(at, &toggle))
                .key(format!("open:{key}"))
                .child(
                    icon(if open { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_RIGHT }, 16.0).color(k.c.icon_muted),
                )
                .child(arrow)
                .child(symbol(k, *mark, operations.len(), open, false))
                .child(group_name(title, k))
                .child(small(k, detail.clone()))
                .child_if(
                    (!open && !hint.is_empty()).then(|| {
                        text(hint.clone()).font(k.ty.small).color(k.c.text_faint).truncate().shrink().min_w(0.0)
                    }),
                );
            base(k).hover_group().hover_fill(k.c.hover).child(indent()).child(check).child(open_line)
        }
        Row::Change(i) => {
            let (i, op) = (*i, &plan.operations[*i]);
            let ticked = !list.unchecked.contains(&op.id);
            let check = Checkbox::new(ticked)
                .label(crate::rows::describe(op))
                .hide_label()
                .on_toggle(move |app: &mut App| app.check_part(at, &[i]))
                .build(k)
                .key(format!("check:{key}"))
                .tab_index(-1);
            let name = label(k, names(op)).truncate_middle().shrink();
            let name = if ticked { name } else { name.color(k.c.text_faint) };
            let content = base(k)
                .child(indent())
                .child(indent())
                .child(check)
                .child(files::thumbnail(app, k, &full_path(&plan.root, &op.source)))
                .child(name)
                .child(folder_in(k, &op.source));
            file(content, &op.source).on_key(files::on_return(move |app: &mut App| app.check_part(at, &[i])))
        }
        Row::Unmatched(i) => plain(&plan.unmatched[*i], None),
        Row::Pending(i) => plain(&plan.pending[*i], None),
        Row::Skipped(i) => {
            let skipped = &plan.skipped[*i];
            plain(&skipped.path, Some(small(k, skipped.reason.clone()).truncate().shrink()))
        }
        // Sorting finds no copies.
        Row::Copy(..) => row().h(ROW_HEIGHT),
    }
}

/// Lets a line have the keyboard's attention and a menu.
fn file_line(app: &App, k: &Kit, key: &str, file: &str, content: El) -> El {
    let current = app.all.current.as_deref() == Some(key);
    let content = if current { content.fill(k.c.hover) } else { content.hover_fill(k.c.hover) };
    let (line, file) = (key.to_owned(), file.to_owned());
    content
        .focusable(true)
        .role("listitem")
        .label(file_name(&file).to_owned())
        .key(key.to_owned())
        .on_focus_within_change(move |app: &mut App, focused, _: &mut Tx| app.all.focus(&line, focused))
        .on_secondary_press(move |app: &mut App, at: PointerPress, _| app.open_file_menu(&file, at))
}

/// Below the list: the button that moves the files, or how far it is.
pub fn footer(app: &App, k: &Kit) -> Option<El> {
    let bar = row().w_full().min_h(BAR).px(24.0).py(12.0).gap(16.0).center_y();
    let shown = |work: &&Work| app.is_applying() || work.is_slow();
    let go = (app.all.selected() > 0).then(|| {
        Button::new(app.all.action())
            .variant(ButtonVariant::Contrast)
            .shortcut(Command::Apply.keys())
            .disabled(!app.is_all_ready())
            .on_press(|app: &mut App| app.apply_all())
            .build(k)
            .key("apply")
    });
    if let Some(work) = app.folder.work.as_ref().filter(shown) {
        let part = (work.total > 0).then(|| work.completed as f32 / work.total as f32);
        let stop = Button::new(t!("Stop")).on_press(|app: &mut App| app.cancel()).build(k).key("stop");
        let bar = bar
            .child(Spinner::new().build(k))
            .child(muted(k, work.label.clone()).key("working").role("status"))
            .child(Progress::new(part).label(work.label.clone()).build(k).grow(1.0))
            .child(stop);
        return Some(bar.child_if(go.filter(|_| !app.is_applying())));
    }
    let count = app.all.parts.iter().filter(|part| is_waiting(part)).count();
    let note = (count > 1).then(|| muted(k, t!("Each folder goes by its own rules.")));
    go.map(|go| bar.child(row().grow(1.0).min_w(0.0).child_if(note)).child(go))
}

fn is_waiting(part: &Part) -> bool {
    part.list.plan.as_ref().is_some_and(|plan| !plan.operations.is_empty())
}
