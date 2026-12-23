use std::borrow::Cow;

use rune::{Anim, Color, Curve, Easing, El, GrowthSpec, Icon, ScrollSpec, Tx, col, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, Checkbox, IconButton, IconButtonVariant, Kit, Progress, SegmentedControl, SegmentedLook,
    Spinner, glyphs,
};
use sorta_core::Mode;

use super::{ChildIf, centered, centered_under, drawings, files, label, messages, muted, rename, show, small, trouble};
use crate::rename::{Kind, Way};
use crate::rows::{GroupIcon, Row, describe, file_name, group_target, target};
use crate::shortcuts::Command;
use crate::show::ROW_HEIGHT;
use crate::state::{App, Tab, Work};
use crate::system::Trouble;

/// As tall as with its buttons, which come and go.
const BAR: f32 = 52.0;
const TABS: [Tab; 3] = [Tab::Sort, Tab::Duplicates, Tab::Rename];
const LABELS: [&str; 3] = ["Sort", "Duplicates", "Rename"];

pub fn reveal_button(app: &App, k: &Kit) -> El {
    let path = app.folder.path.clone();
    IconButton::new(&glyphs::FOLDER_OPEN)
        .variant(IconButtonVariant::GhostMuted)
        .help("Show this folder")
        .on_press(move |app: &mut App, tx: &mut Tx| {
            if let Err(e) = tx.open_path(&path) {
                app.notice = Some(format!("Couldn't open the folder: {e}"));
            }
        })
        .build(k)
        .key("reveal")
}

/// To the rules that this folder follows.
pub fn rules_button(app: &App, k: &Kit) -> El {
    let path = app.folder.path.clone();
    Button::new("Rules")
        .variant(ButtonVariant::GhostMuted)
        .on_press(move |app: &mut App| app.open_rules(Some(path.clone())))
        .build(k)
        .key("folder-rules")
        .help("The rules for this folder")
}

pub fn page(app: &App, k: &Kit) -> El {
    let folder = &app.folder;
    let shown = TABS.iter().position(|tab| *tab == folder.tab);
    // Rune gives a tab under the pointer the same ink as the chosen one. Here only the chosen one is
    // that bright, on a pill that also stands out in the dark.
    let look = SegmentedLook { active_ink: k.c.text_base.alpha(0.75), ..SegmentedLook::kit(k) };
    let tabs = SegmentedControl::new(&LABELS, shown)
        .label("What to do")
        .as_tabs()
        .look(look)
        .segment_active_tint(
            shown.unwrap_or(0),
            if k.dark { Color::WHITE.alpha(0.14) } else { k.c.bg_base },
            k.c.text_base,
        )
        .key("tabs")
        .segment_key(0, "tab:sort")
        .segment_key(1, "tab:duplicates")
        .segment_key(2, "tab:rename")
        .controls(0, "tab-panel")
        .controls(1, "tab-panel")
        .controls(2, "tab-panel")
        .fit()
        .shortcut(0, Command::Show(Tab::Sort).keys())
        .shortcut(1, Command::Show(Tab::Duplicates).keys())
        .shortcut(2, Command::Show(Tab::Rename).keys())
        // The scroller would cut off the pill's outline, and three words always fit.
        .scrolls(false)
        .on_pick(|app: &mut App, i, _| app.set_tab(TABS[i]))
        .build(k);
    let panel = col().w_full().grow(1.0).min_h(0.0).key("tab-panel").role("tabpanel").label(LABELS[shown.unwrap_or(0)]);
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
    col()
        .w_full()
        .child(
            col()
                .w_full()
                .px(24.0)
                .pt(12.0)
                .pb(12.0)
                .gap(12.0)
                .child(row().w_full().child(tabs))
                .child_if((folder.tab == Tab::Rename).then(|| rename::options(app, k))),
        )
        .child(panel)
}

fn content(app: &App, k: &Kit) -> El {
    let folder = &app.folder;
    if let Some((reason, can_insist)) = &folder.closed {
        let insist = Button::new("Sort it anyway").on_press(|app: &mut App| app.sort_anyway()).build(k).key("anyway");
        return centered(k, &super::LOCK, "Sorta leaves this folder alone", reason.clone())
            .child_if(can_insist.then(|| row().mt(12.0).child(insist)))
            .key("closed");
    }
    if let Some(error) = folder.unreadable() {
        return unreadable(app, k, error);
    }
    let Some(plan) = &folder.plan else {
        return match &folder.work {
            Some(work) if work.is_slow() || folder.tab != Tab::Rename => col()
                .w_full()
                .h_full()
                .items_center()
                .justify_center()
                .gap(12.0)
                .child(Spinner::new().build(k))
                .child(muted(k, work.label.clone()).key("working").role("status")),
            None if folder.tab == Tab::Rename && app.rename.is_waiting() => {
                let detail = match app.rename.way {
                    Way::CleanUp => "Choose what to do above, and see every new name first.",
                    Way::Replace => "Type what to find, and see every new name first.",
                    Way::Build => "Pick the parts of the name above, and see every new name first.",
                };
                centered(k, &glyphs::SEARCH, "What should change?", detail)
            }
            _ => col(),
        };
    };
    if folder.rows.is_empty() {
        let (title, detail) = match plan.mode {
            Mode::Duplicates => ("No duplicates", "Every file here is different."),
            Mode::Rename => nothing_to_rename(app),
            _ => {
                let drawing = drawings::full_folder(92.0).mb(4.0);
                return centered_under(k, drawing, "All sorted", "Every file here is where your rules want it.")
                    .key("empty");
            }
        };
        return centered(k, &glyphs::CIRCLE_CHECK, title, detail).key("empty");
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
        let why = match plan.mode {
            // Files that are left alone say why themselves.
            Mode::Rename if plan.skipped.is_empty() => {
                let (title, detail) = nothing_to_rename(app);
                format!("{title}. {detail}")
            }
            Mode::Rename => "Nothing to rename. These files keep their names.".to_owned(),
            _ => "Nothing to move. These files stay where they are.".to_owned(),
        };
        row().w_full().px(24.0).pb(8.0).child(muted(k, why).key("empty"))
    });
    let scroll =
        col().key("list").w_full().grow(1.0).min_h(0.0).px(16.0).scroll(ScrollSpec { stick_bottom: false }).child(list);
    col().w_full().child_if(nothing).child(scroll)
}

/// Says that no name would change, and why.
fn nothing_to_rename(app: &App) -> (&'static str, &'static str) {
    match (app.rename.way, app.rename.kind) {
        (Way::Build, Kind::Photos) => {
            ("No photos to rename", "There are none here, or their names already look like that.")
        }
        (Way::Build, Kind::Music) => ("No music to rename", "There is none here, or the names already look like that."),
        (Way::Build, Kind::Documents) => {
            ("No documents to rename", "There are none here, or their names already look like that.")
        }
        (Way::Replace, _) => ("Nothing found", "No name here has that in it."),
        _ => ("Nothing to rename", "Every name already looks like that."),
    }
}

/// There is no list, so the page says why, with what helps.
fn unreadable(app: &App, k: &Kit, error: &str) -> El {
    let path = &app.folder.path;
    let known = matches!(app.troubles.get(path), Some(Trouble::Missing | Trouble::NotAllowed));
    let (title, detail, buttons) = match trouble(app, path).filter(|_| known) {
        Some((title, detail)) => (title, detail, messages::trouble_buttons(app, k)),
        None => {
            let again = Button::new("Try again").on_press(|app: &mut App| app.preview()).build(k).key("try-again");
            (format!("Sorta can't open {}", file_name(&path.to_string_lossy())), error.to_owned(), again)
        }
    };
    centered(k, &glyphs::WARNING, title, detail).child(row().mt(12.0).child(buttons)).role("alert").key("error")
}

pub fn symbol(icon: GroupIcon, open: bool) -> &'static Icon {
    match icon {
        GroupIcon::Folder if open => &glyphs::FOLDER_OPEN,
        GroupIcon::Folder => &glyphs::FOLDER,
        GroupIcon::Copies => &glyphs::COPY,
        GroupIcon::Rename => &glyphs::CURSOR_TEXT,
        GroupIcon::Trash => &super::TRASH,
        GroupIcon::Stays => &glyphs::FILE,
    }
}

/// Only a long name may give way to the names after it.
pub fn group_name(title: &str, k: &Kit) -> El {
    let name = text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_base);
    if title.chars().count() > 36 { name.w(260.0).truncate_middle() } else { name }
}

pub fn kept(k: &Kit) -> El {
    let check = icon(&glyphs::CHECK, 14.0).color(k.c.icon_muted);
    row().gap(4.0).center_y().mr(12.0).child(check).child(small(k, "Kept"))
}

pub fn keep_this() -> Button {
    Button::new("Keep this one").variant(ButtonVariant::GhostMuted)
}

pub fn add_rule() -> Button {
    Button::new("Add a rule…").variant(ButtonVariant::GhostMuted)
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
            let symbol = self::symbol(*symbol, to.is_some_and(|to| files::is_over(app, to)));
            let name = group_name(title, k);
            let toggle = key.clone();
            let open_line = row()
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .gap(8.0)
                .center_y()
                .role("button")
                .expanded(open)
                .label(format!("{title}, {detail}"))
                .on_press(move |app: &mut App| app.toggle_group(&toggle))
                .key(format!("open:{key}"))
                .child(
                    icon(if open { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_RIGHT }, 16.0).color(k.c.icon_muted),
                )
                .child(icon(symbol, 16.0).color(k.c.icon_base))
                .child(name)
                .child(small(k, detail.clone()))
                .child_if(
                    (!open && !hint.is_empty()).then(|| {
                        text(hint.clone()).font(k.ty.small).color(k.c.text_faint).truncate().shrink().min_w(0.0)
                    }),
                );
            let line = base().hover_fill(k.c.hover).child(check).child(open_line);
            match to {
                Some(to) => files::takes(app, k, line, key, to),
                None => line,
            }
        }
        Row::Change(op) if plan.mode == Mode::Rename => {
            let i = *op;
            let op = &plan.operations[i];
            files::line(app, k, &line.key(plan), &op.source, base().child(rename::line(app, k, i, op)))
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
            let name = label(k, describe(op)).truncate_middle().shrink();
            let name = if ticked { name } else { name.color(k.c.text_faint) };
            let chosen = app.is_chosen(op).then(|| small(k, "You chose this folder").key("chosen"));
            let content = base()
                .child(indent())
                .child(check)
                .child(files::thumbnail(app, k, &op.source))
                .child(name)
                .child_if(chosen);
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
            let member = group.members[*member].clone();
            let keeping = member == group.keeper;
            let name = label(k, member.clone()).truncate_middle().shrink();
            let side = if keeping {
                kept(k)
            } else {
                let id = group.id.clone();
                keep_this()
                    .disabled(app.is_applying())
                    .on_press({
                        let member = member.clone();
                        move |app: &mut App| app.keep_copy(&id, &member)
                    })
                    .build(k)
            };
            let picture = files::thumbnail(app, k, &member);
            let content = base().child(indent()).child(picture).child(name).child(row().grow(1.0)).child(side);
            files::line(app, k, &line.key(plan), &member, content)
        }
        Row::Unmatched(i) if plan.mode == Mode::Rename => {
            let rel = &plan.unmatched[*i];
            let name = muted(k, rel.clone()).truncate_middle().shrink();
            let content = base().child(indent()).child(files::thumbnail(app, k, rel)).child(name);
            files::line(app, k, &line.key(plan), rel, content)
        }
        Row::Unmatched(i) => {
            let rel = plan.unmatched[*i].clone();
            let name = label(k, rel.clone()).truncate_middle().shrink();
            let add = add_rule()
                .on_press({
                    let rel = rel.clone();
                    move |app: &mut App, tx: &mut Tx| {
                        app.new_rule(Some(&rel));
                        tx.focus("rule-folder", false);
                    }
                })
                .build(k);
            let picture = files::thumbnail(app, k, &rel);
            let content = base().child(indent()).child(picture).child(name).child(row().grow(1.0)).child(add);
            files::can_be_dragged(k, &rel, files::line(app, k, &line.key(plan), &rel, content))
        }
        Row::Skipped(i) => {
            let skipped = &plan.skipped[*i];
            let name = label(k, file_name(&skipped.path).to_owned()).truncate_middle().shrink();
            let picture = files::thumbnail(app, k, &skipped.path);
            let reason = small(k, skipped.reason.clone()).truncate().shrink();
            let content = base().child(indent()).child(picture).child(name).child(reason);
            files::can_be_dragged(k, &skipped.path, files::line(app, k, &line.key(plan), &skipped.path, content))
        }
    }
}

pub const INCLUDE_SUBFOLDERS: &str = "Include subfolders";

/// What holds for the folder, whatever is done with its files.
fn options(app: &App, k: &Kit) -> El {
    // Each rule says that for itself.
    let subfolders = (app.folder.tab != Tab::Sort).then(|| {
        Checkbox::new(app.saved().look_inside)
            .label(INCLUDE_SUBFOLDERS)
            .on_toggle(|app: &mut App| app.set_subfolders(!app.saved().look_inside))
            .build(k)
            .key("subfolders")
    });
    let automatic = (app.folder.tab == Tab::Sort).then(|| {
        Checkbox::new(app.is_watched())
            .label("Watch for new files")
            .on_toggle(|app: &mut App| {
                let path = app.folder.path.clone();
                app.set_automatic(&path, !app.is_watched());
            })
            .build(k)
            .key("automatic")
            .help("New files here are sorted by your rules, also while this window is closed. You can undo each move.")
    });
    row().gap(16.0).center_y().child_if(subfolders).child_if(automatic)
}

/// Below the list: the choices for the folder and the button that changes files, or how far it is.
pub fn footer(app: &App, k: &Kit) -> Option<El> {
    let folder = &app.folder;
    if folder.closed.is_some() {
        return None;
    }
    let bar = row().w_full().min_h(BAR).px(24.0).py(12.0).gap(16.0).center_y();
    let shown = |work: &&Work| app.is_applying() || work.is_slow();
    if let Some(work) = folder.work.as_ref().filter(|_| folder.plan.is_some()).filter(shown) {
        let part = (work.total > 0).then(|| work.completed as f32 / work.total as f32);
        let stop = Button::new("Stop").on_press(|app: &mut App| app.cancel()).build(k).key("stop");
        let bar = bar
            .child(muted(k, work.label.clone()).key("working").role("status"))
            .child(Progress::new(part).label(work.label.clone()).build(k).grow(1.0))
            .child(stop);
        return Some(bar);
    }
    let ready = app.selected() > 0;
    let go = ready.then(|| {
        Button::new(app.action())
            .variant(ButtonVariant::Contrast)
            .shortcut(Command::Apply.keys())
            .disabled(!app.is_ready())
            .on_press(|app: &mut App| app.apply())
            .build(k)
            .key("apply")
    });
    let trash = (ready && folder.tab == Tab::Duplicates).then(|| {
        Button::new("Move to Trash")
            .disabled(!app.is_ready())
            .on_press(|app: &mut App| app.trash_copies())
            .build(k)
            .key("trash-copies")
    });
    let buttons = row().gap(8.0).center_y().child_if(trash).child_if(go);
    // In a narrow window the buttons go below the choices.
    Some(bar.flex_wrap().child(options(app, k).grow(1.0)).child(buttons.grow(1.0).justify_end()))
}
