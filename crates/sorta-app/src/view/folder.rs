use sorta_core::t;
use std::borrow::Cow;

use rune::{
    Anim, Cursor, Curve, Easing, El, GrowthSpec, Icon, PointerEvent, ScrollSpec, Transition, Tx, col, icon, row, text,
};
use rune_kit::{
    Button, ButtonVariant, Checkbox, IconButton, IconButtonVariant, Kit, Progress, Spinner, Switch, glyphs,
};
use sorta_core::Mode;

use super::{
    ChildIf, SEARCH, centered_under, drawings, files, label, messages, muted, objects, pages, rename, show, small,
    trouble, ways,
};
use crate::rows::{GroupIcon, Row, describe, file_name, group_target, names, target};
use crate::shortcuts::Command;
use crate::show::ROW_HEIGHT;
use crate::state::{App, Work};
use crate::system::Trouble;

/// As tall as with its buttons, which come and go.
pub const BAR: f32 = 52.0;
/// How wide the folder of a group is, as wide as the picture of a file.
const FOLDER: f32 = 28.0;
pub fn reveal_button(app: &App, k: &Kit) -> El {
    let path = app.folder.path.clone();
    IconButton::new(&glyphs::FOLDER_OPEN)
        .variant(IconButtonVariant::GhostMuted)
        .help(t!("Show this folder"))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            if let Err(e) = tx.open_path(&path) {
                app.notice = Some(t!("Couldn't open the folder: {error}", error = e));
            }
        })
        .build(k)
        .key("reveal")
}

/// To the rules that this folder follows.
pub fn rules_button(app: &App, k: &Kit) -> El {
    let path = app.folder.path.clone();
    Button::new(t!("Rules"))
        .variant(ButtonVariant::GhostMuted)
        .on_press(move |app: &mut App| app.open_rules(Some(path.clone())))
        .build(k)
        .key("folder-rules")
        .help(t!("The rules for this folder"))
}

pub fn page(app: &App, k: &Kit) -> El {
    let folder = &app.folder;
    // Each folder has its own rows and scroll position. Swap the whole panel in one frame.
    let panel = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .key(format!("files:{:?}", folder.path))
        .transition(Transition::none())
        .mount_whole();
    // The list waits behind the show, and comes in under the last of it.
    let show = folder.show.as_ref().filter(|show| show.is_on());
    let hidden = show.is_some_and(|show| !show.is_handing_over());
    let content = content(app, k).grow(1.0).min_h(0.0).opacity(if hidden { 0.0 } else { 1.0 });
    let content =
        content.opacity_motion(if hidden { Anim::INSTANT } else { Curve::tween(0.08, Easing::LINEAR).into() });
    let panel = panel.child(content).child_if(show.map(|show| show::stage(app, show, k))).on_layout_tx(
        |app: &mut App, place, tx| {
            app.stage = place;
            tx.live_only();
        },
    );
    // A folder that Sorta can't or won't look into has nothing to find.
    let find = folder.closed.is_none() && folder.unreadable().is_none() && !folder.asks;
    let picked = find.then(|| ways::picked(app, k)).flatten();
    col()
        .w_full()
        .child_if(find.then(|| find_bar(k, t!("Find files to move, rename or clear out"))))
        .child_if(picked)
        .child(panel)
}

/// The way in to everything else that someone can do here.
pub fn find_bar(k: &Kit, words: &str) -> El {
    let find = row()
        .grow(1.0)
        .min_w(0.0)
        .h(SEARCH)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(k.radius.md)
        .fill(k.c.bg_base)
        .cursor(Cursor::Text)
        .role("button")
        .focusable(true)
        .label(words.to_owned())
        .on_press(|app: &mut App, tx: &mut Tx| {
            app.start_search();
            tx.focus("rule-search", false);
        })
        .key("find-files")
        .child(icon(&glyphs::SEARCH, 16.0).color(k.c.icon_muted))
        .child(muted(k, words.to_owned()).truncate().shrink());
    let find = k.elevate(find, k.elevation.input());
    row().w_full().px(24.0).py(12.0).child(find)
}

fn content(app: &App, k: &Kit) -> El {
    let folder = &app.folder;
    if let Some((reason, can_insist)) = &folder.closed {
        let insist =
            Button::new(t!("Sort it anyway")).on_press(|app: &mut App| app.sort_anyway()).build(k).key("anyway");
        return centered_under(
            k,
            drawings::padlock(92.0).mb(4.0),
            t!("Sorta leaves this folder alone"),
            reason.clone(),
        )
        .child_if(can_insist.then(|| row().mt(12.0).child(insist)))
        .key("closed");
    }
    if let Some(error) = folder.unreadable() {
        return unreadable(app, k, error);
    }
    if folder.asks {
        return ways::question(app, k);
    }
    let Some(plan) = &folder.plan else {
        return match &folder.work {
            Some(work) => col()
                .w_full()
                .h_full()
                .items_center()
                .justify_center()
                .gap(12.0)
                .child(Spinner::new().build(k))
                .child(muted(k, work.label.clone()).key("working").role("status")),
            _ => col(),
        };
    };
    if folder.rows.is_empty() {
        match plan.mode {
            // The change that the rule builder made, just before the folder is read again.
            Mode::Duplicates | Mode::Rename => return col(),
            _ => {}
        }
        if folder.ruleless {
            return ways::no_rules(app, k);
        }
        let drawing = drawings::playground(&app.toy)
            .label(t!("Shake the papers"))
            .role("button")
            .tab_index(-1)
            .on_pointer_move_local(|app: &mut App, at: PointerEvent, tx: &mut Tx| {
                if !app.still.get() {
                    app.toy.brush(at.x, at.y);
                    tx.wake_at(tx.clock());
                }
            })
            .on_hover_change(|app: &mut App, over, _| {
                if !over {
                    app.toy.leave();
                }
            })
            .on_press(|app: &mut App, tx: &mut Tx| {
                if !app.still.get() {
                    app.toy.shake();
                    tx.wake_at(tx.clock());
                }
            })
            .key("toy")
            .mb(-20.0);
        return centered_under(k, drawing, t!("All sorted"), t!("Every file here is where your rules want it."))
            .key("empty");
    }
    let kit = k.clone();
    let list = col()
        .key("changes")
        .w_full()
        .growth(GrowthSpec::default())
        // The arrow keys go from line to line.
        .focus_group()
        .virtual_rows(
            folder.rows.len(),
            ROW_HEIGHT,
            |app: &App, i| {
                let key = app.folder.plan.as_ref().zip(app.folder.rows.get(i)).map(|(plan, row)| row.key(plan));
                Cow::Owned(key.unwrap_or_default())
            },
            move |app: &App, i| line(app, i, &kit),
        )
        .virtual_rows_version(folder.version)
        .drawn_rect_into(&app.list_at);
    let nothing = plan.operations.is_empty().then(|| {
        let why = t!("Nothing to move. These files stay where they are.");
        row().w_full().px(24.0).pb(8.0).child(muted(k, why).key("empty"))
    });
    let scroll =
        col().key("list").w_full().grow(1.0).min_h(0.0).px(16.0).scroll(ScrollSpec { stick_bottom: false }).child(list);
    col().w_full().child_if(nothing).child(scroll)
}

/// There is no list, so the page says why, with what helps.
fn unreadable(app: &App, k: &Kit, error: &str) -> El {
    let path = &app.folder.path;
    let known = matches!(app.troubles.get(path), Some(Trouble::Missing | Trouble::NotAllowed));
    let (title, detail, buttons) = match trouble(app, path).filter(|_| known) {
        Some((title, detail)) => (title, detail, messages::trouble_buttons(app, k)),
        None => {
            let again = Button::new(t!("Try again")).on_press(|app: &mut App| app.preview()).build(k).key("try-again");
            (t!("Sorta can't open {name}", name = file_name(&path.to_string_lossy())), error.to_owned(), again)
        }
    };
    centered_under(k, drawings::lost_folder(92.0).mb(4.0), title, detail)
        .child(row().mt(12.0).child(buttons))
        .role("alert")
        .key("error")
}

/// What stands before the name of a group: a folder with its files in it, or a symbol.
pub fn symbol(k: &Kit, symbol: GroupIcon, files: usize, open: bool, over: bool) -> El {
    if matches!(symbol, GroupIcon::Folder | GroupIcon::CopiedFolder) {
        // Open while its files are listed. Under a file that is held over it, it also comes a little closer.
        // Smaller than its place, so that it looks no larger than the pictures of the files.
        let drawn = drawings::folder(FOLDER - 5.0, files, open || over).scale(if over { 1.18 } else { 1.0 });
        return row().w(FOLDER).min_w(FOLDER).justify_center().child(drawn);
    }
    // Files that no rule takes are a blank page, drawn like the folders.
    if symbol == GroupIcon::Stays {
        return row().w(FOLDER).min_w(FOLDER).justify_center().child(drawings::file_kind("", FOLDER - 4.0));
    }
    // The bin and the new names are drawn, like the folders.
    let drawn = matches!(symbol, GroupIcon::Trash | GroupIcon::Rename);
    let mark = icon(glyph(symbol), if drawn { FOLDER } else { 16.0 }).color(k.c.icon_base);
    row().w(FOLDER).min_w(FOLDER).justify_center().child(mark)
}

fn glyph(icon: GroupIcon) -> &'static Icon {
    match icon {
        GroupIcon::Folder | GroupIcon::CopiedFolder => &glyphs::FOLDER,
        GroupIcon::Copies => &glyphs::COPY,
        GroupIcon::Rename => &objects::TAG,
        GroupIcon::Trash => &objects::BIN,
        GroupIcon::Stays => &objects::PAGE,
    }
}

/// The folder that a file is in, set apart at the end of its line. Just the room for it, for a file at the top.
pub fn folder_in(k: &Kit, path: &str) -> El {
    let end = row().grow(1.0).min_w(0.0).justify_end().pl(8.0);
    let Some((folder, _)) = path.rsplit_once('/') else { return end };
    let name = text(sorta_core::shown(folder)).font(k.ty.small).color(k.c.text_faint);
    end.child(name.truncate_middle().max_w(280.0).shrink().min_w(0.0))
}

/// Only a long name may give way to the names after it.
pub fn group_name(title: &str, k: &Kit) -> El {
    let name = text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_base);
    if title.chars().count() > 36 { name.w(260.0).truncate_middle() } else { name }
}

pub fn kept(k: &Kit) -> El {
    let check = icon(&glyphs::CHECK, 14.0).color(k.c.icon_muted);
    row().gap(4.0).center_y().mr(12.0).child(check).child(small(k, t!("Kept")))
}

fn line(app: &App, i: usize, k: &Kit) -> El {
    let folder = &app.folder;
    let (Some(plan), Some(line)) = (&folder.plan, folder.rows.get(i)) else { return row().h(ROW_HEIGHT) };
    let base = || row().w_full().h(ROW_HEIGHT).px(8.0).gap(8.0).center_y().radius(k.radius.md);
    let indent = || row().w(24.0);
    match line {
        Row::Group { key, title, detail, operations, hint, icon: symbol } => {
            let chosen = operations.iter().filter(|i| !folder.unchecked.contains(&plan.operations[**i].id)).count();
            let open = folder.toggled.contains(key) != (*symbol == GroupIcon::Copies);
            let check = if operations.is_empty() {
                row().w(16.0)
            } else {
                let operations = operations.clone();
                Checkbox::new(chosen == operations.len())
                    .indeterminate(chosen > 0 && chosen < operations.len())
                    .label(title.clone())
                    .hide_label()
                    .on_toggle(move |app: &mut App| app.check(&operations))
                    .build(k)
                    .key(format!("check:{key}"))
                    .focus_group_item(false)
            };
            let to = group_target(plan, operations).filter(|_| *symbol == GroupIcon::Folder);
            let over = to.is_some_and(|to| files::is_over(app, to));
            let symbol = self::symbol(k, *symbol, operations.len(), open, over);
            let name = group_name(title, k);
            let toggle = key.clone();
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
                .on_press(move |app: &mut App| app.toggle_group(&toggle))
                .key(format!("open:{key}"))
                .child(
                    icon(if open { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_RIGHT }, 16.0).color(k.c.icon_muted),
                )
                .child(symbol)
                .child(name)
                .child(small(k, detail.clone()))
                .child_if(
                    (!open && !hint.is_empty()).then(|| {
                        text(hint.clone()).font(k.ty.small).color(k.c.text_faint).truncate().shrink().min_w(0.0)
                    }),
                );
            let line = base().hover_group().hover_fill(k.c.hover).child(check).child(open_line);
            match to {
                Some(to) => files::takes(app, k, line, key, to),
                None => line,
            }
        }
        Row::Change(op) if plan.mode == Mode::Rename => {
            let i = *op;
            let op = &plan.operations[i];
            let check = Checkbox::new(!folder.unchecked.contains(&op.id))
                .label(describe(op))
                .hide_label()
                .on_toggle(move |app: &mut App| app.check(&[i]))
                .build(k)
                .key(format!("check:{}", op.source))
                .tab_index(-1);
            let picture = files::thumbnail(app, k, &op.source);
            files::line(app, k, &line.key(plan), &op.source, base().child(rename::line(k, op, picture, check)))
                .on_key(files::on_return(move |app: &mut App| app.check(&[i])))
        }
        Row::Change(op) => {
            let i = *op;
            let op = &plan.operations[i];
            let ticked = !folder.unchecked.contains(&op.id);
            let check = Checkbox::new(ticked)
                .label(describe(op))
                .hide_label()
                .on_toggle(move |app: &mut App| app.check(&[i]))
                .build(k)
                .key(format!("check:{}", op.source))
                .tab_index(-1);
            let name = label(k, names(op)).truncate_middle().shrink();
            let name = if ticked { name } else { name.color(k.c.text_faint) };
            let chosen = app.is_chosen(op).then(|| small(k, t!("You chose this folder")).key("chosen"));
            let content = base()
                .child(indent())
                .child(check)
                .child(files::thumbnail(app, k, &op.source))
                .child(name)
                .child_if(chosen)
                .child(folder_in(k, &op.source));
            let key = line.key(plan);
            let content = files::line(app, k, &key, &op.source, content)
                .on_key(files::on_return(move |app: &mut App| app.check(&[i])));
            let content = files::can_be_dragged(k, &op.source, content);
            match target(op) {
                Some(to) => files::takes(app, k, content, &key, to),
                None => content,
            }
        }
        Row::Copy(group, member) => {
            let group = &plan.duplicate_groups[*group];
            let member = &group.members[*member];
            let name = label(k, file_name(member).to_owned()).truncate_middle().shrink();
            let kept = (*member == group.keeper).then(|| kept(k));
            let picture = files::thumbnail(app, k, member);
            let content = base().child(indent()).child(picture).child(name).child(folder_in(k, member)).child_if(kept);
            files::line(app, k, &line.key(plan), member, content)
        }
        Row::Unmatched(i) => {
            let rel = plan.unmatched[*i].clone();
            let name = label(k, file_name(&rel).to_owned()).truncate_middle().shrink();
            let picture = files::thumbnail(app, k, &rel);
            let content = base().child(indent()).child(picture).child(name).child(folder_in(k, &rel));
            files::can_be_dragged(k, &rel, files::line(app, k, &line.key(plan), &rel, content))
        }
        Row::Pending(i) => {
            let rel = &plan.pending[*i];
            let name = label(k, file_name(rel).to_owned()).truncate_middle().shrink();
            let picture = files::thumbnail(app, k, rel);
            let content = base().child(indent()).child(picture).child(name).child(folder_in(k, rel));
            files::line(app, k, &line.key(plan), rel, content)
        }
        Row::Skipped(i) => {
            let skipped = &plan.skipped[*i];
            let name = label(k, file_name(&skipped.path).to_owned()).truncate_middle().shrink();
            let picture = files::thumbnail(app, k, &skipped.path);
            let reason = small(k, skipped.reason.clone()).truncate().shrink();
            let content = base().child(indent()).child(picture).child(name).child(reason);
            let content = content.child(folder_in(k, &skipped.path));
            files::can_be_dragged(k, &skipped.path, files::line(app, k, &line.key(plan), &skipped.path, content))
        }
    }
}

/// Whether new files here are sorted, as a switch that says so.
fn options(app: &App, k: &Kit) -> El {
    let on = app.is_watched();
    let paused = app.settings.paused && app.settings.folder(&app.folder.path).is_some_and(|folder| folder.automatic);
    let words = if paused {
        t!("Watching is paused. New files stay here.")
    } else if !on {
        t!("Not watching. New files stay here.")
    } else if app.troubles.contains_key(&app.folder.path) {
        t!("Can't watch this folder now.")
    } else {
        t!("Watching. New files here get sorted.")
    };
    let toggle = move |app: &mut App| {
        let path = app.folder.path.clone();
        app.set_automatic(&path, !on);
    };
    let help = t!("New files here are sorted by your rules, also while this window is closed. You can undo each move.");
    let automatic = Switch::new(on)
        .label(words)
        .hide_label()
        .on_toggle(toggle)
        .build(&pages::switch_kit(k))
        .key("automatic")
        .help(help);
    // The words follow the switch, so that it stays put whatever they say.
    let words = small(k, words)
        .color(k.c.text_faint)
        .key("automatic-words")
        .shrink()
        .wrap()
        .a11y_hidden()
        .on_press(toggle)
        .help(help);
    row().gap(8.0).center_y().child(automatic).child(words)
}

/// Below the list: the choices for the folder and the button that changes files, or how far it is.
pub fn footer(app: &App, k: &Kit) -> Option<El> {
    let folder = &app.folder;
    if folder.closed.is_some() || folder.asks {
        return None;
    }
    let bar = row().w_full().min_h(BAR).px(24.0).py(12.0).gap(16.0).center_y();
    let shown = |work: &&Work| app.is_applying() || work.is_slow();
    let go = (app.selected() > 0).then(|| {
        Button::new(app.action())
            .variant(ButtonVariant::Contrast)
            .shortcut(Command::Apply.keys())
            .disabled(!app.is_ready())
            .on_press(|app: &mut App| app.apply())
            .build(k)
            .key("apply")
    });
    if let Some(work) = folder.work.as_ref().filter(|_| folder.plan.is_some()).filter(shown) {
        let part = (work.total > 0).then(|| work.completed as f32 / work.total as f32);
        let stop = Button::new(t!("Stop")).on_press(|app: &mut App| app.cancel()).build(k).key("stop");
        let bar = bar
            .child(muted(k, work.label.clone()).key("working").role("status"))
            .child(Progress::new(part).label(work.label.clone()).build(k).grow(1.0))
            .child(stop);
        // The files that are settled don't have to wait for the others.
        return Some(bar.child_if(go.filter(|_| app.is_reading())));
    }
    // In a narrow window the buttons go below the choices.
    // Nothing new arrives in the folder that someone practices on.
    let options = if app.lesson.is_some() { row() } else { options(app, k) };
    Some(bar.flex_wrap().child(options.grow(1.0)).child(row().gap(8.0).child_if(go).grow(1.0).justify_end()))
}
