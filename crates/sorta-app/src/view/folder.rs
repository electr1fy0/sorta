use std::borrow::Cow;

use rune::{Color, El, GrowthSpec, ScrollSpec, Tx, col, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, Callout, Checkbox, IconButton, IconButtonVariant, Kit, Progress, SegmentedControl,
    SegmentedLook, Spinner, glyphs,
};
use sorta_core::Mode;

use super::{ChildIf, centered, divider, label, muted, rename, small, trouble};
use crate::rename::Way;
use crate::rows::{GroupIcon, Row, describe, file_name};
use crate::shortcuts::Command;
use crate::state::{App, Tab};
use crate::system::{self, Trouble};

const ROW_HEIGHT: f32 = 36.0;
const TABS: [Tab; 3] = [Tab::Tidy, Tab::Duplicates, Tab::Rename];
const LABELS: [&str; 3] = ["Tidy", "Duplicates", "Rename"];

pub fn reveal_button(app: &App, k: &Kit) -> El {
    let path = app.folder.path.clone();
    IconButton::new(&glyphs::FOLDER_OPEN)
        .variant(IconButtonVariant::GhostMuted)
        .help("Show this folder")
        .on_press(move |app: &mut App, tx: &mut Tx| {
            if let Err(e) = tx.open_path(&path) {
                app.folder.error = Some(format!("Couldn't open the folder: {e}"));
            }
        })
        .build(k)
        .key("reveal")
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
        .segment_key(0, "tab:tidy")
        .segment_key(1, "tab:duplicates")
        .segment_key(2, "tab:rename")
        .controls(0, "tab-panel")
        .controls(1, "tab-panel")
        .controls(2, "tab-panel")
        .fit()
        .shortcut(0, Command::Show(Tab::Tidy).keys())
        .shortcut(1, Command::Show(Tab::Duplicates).keys())
        .shortcut(2, Command::Show(Tab::Rename).keys())
        // The scroller would cut off the pill's outline, and three words always fit.
        .scrolls(false)
        .on_pick(|app: &mut App, i, _| app.set_tab(TABS[i]))
        .build(k);
    let panel = col().w_full().grow(1.0).min_h(0.0).key("tab-panel").role("tabpanel").label(LABELS[shown.unwrap_or(0)]);
    let panel = panel.child(content(app, k).grow(1.0).min_h(0.0));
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
                .child_if(not_watching(app, k))
                .child_if((folder.tab == Tab::Rename).then(|| rename::options(app, k)))
                .child_if(notice(app, k)),
        )
        .child(panel)
        .child_if(folder.closed.is_none().then(|| divider(k)))
        .child_if(folder.closed.is_none().then(|| footer(app, k)))
}

/// Says that watching is on but doesn't work, and offers what helps.
fn not_watching(app: &App, k: &Kit) -> Option<El> {
    if app.folder.closed.is_some() {
        // The page is about just that, with a way to go on.
        return None;
    }
    let path = app.folder.path.clone();
    let (title, detail) = trouble(app, &path)?;
    let settings = (cfg!(target_os = "macos") && app.troubles.get(&path) == Some(&Trouble::NotAllowed)).then(|| {
        let open = |app: &mut App| app.notice = system::open_privacy_settings().err();
        Button::new("Open System Settings").on_press(open).build(k).key("privacy-settings")
    });
    let again = Button::new("Try again").on_press(move |app: &mut App| {
        app.watched.look_now(&path);
        app.preview();
    });
    let buttons = row().gap(8.0).child_if(settings).child(again.build(k).key("watch-again"));
    let callout = Callout::warning().title(title).description(detail).action(buttons);
    Some(callout.build(k).key("not-watching").w_full())
}

/// The one thing to know about before looking at the list.
fn notice(app: &App, k: &Kit) -> Option<El> {
    let folder = &app.folder;
    // Reading the folder failed for the reason that is already on screen.
    let known = matches!(app.troubles.get(&folder.path), Some(Trouble::Missing | Trouble::NotAllowed));
    if let Some(error) = folder.error.as_ref().filter(|_| !known) {
        let again = Button::new("Try again").on_press(|app: &mut App| app.preview()).build(k).key("try-again");
        let callout = Callout::danger().title(error.clone()).trailing(again);
        return Some(callout.on_close(|app: &mut App| app.folder.error = None).build(k).key("error").w_full());
    }
    if let Some(done) = &folder.finished {
        let mut buttons = row().gap(8.0);
        if let Some(id) = done.undo.clone() {
            let undo = Button::new("Undo").shortcut(Command::Undo.keys()).disabled(folder.work.is_some());
            buttons = buttons.child(undo.on_press(move |app: &mut App| app.undo(&id)).build(k).key("undo"));
        }
        if let Some(record) = done.set_aside.clone() {
            let delete = Button::new("Delete for good…").variant(ButtonVariant::Ghost);
            let ask = move |app: &mut App| app.deleting = Some(record.clone());
            buttons = buttons.child(delete.on_press(ask).build(k).key("delete"));
        }
        let callout = Callout::success().title(done.text.clone()).trailing(buttons);
        return Some(callout.on_close(|app: &mut App| app.folder.finished = None).build(k).key("done").w_full());
    }
    let plan = folder.plan.as_ref()?;
    (!plan.warnings.is_empty())
        .then(|| Callout::warning().title(plan.warnings.join("\n")).build(k).key("warnings").w_full())
}

fn content(app: &App, k: &Kit) -> El {
    let folder = &app.folder;
    if let Some((reason, can_insist)) = &folder.closed {
        let insist = Button::new("Tidy it anyway").on_press(|app: &mut App| app.tidy_anyway()).build(k).key("anyway");
        return centered(k, &super::LOCK, "Sorta leaves this folder alone", reason.clone())
            .child_if(can_insist.then(|| row().mt(12.0).child(insist)))
            .key("closed");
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
                centered(k, &glyphs::SEARCH, "What should change?", "Type what to find, and see every new name first.")
            }
            _ => col(),
        };
    };
    if folder.rows.is_empty() {
        let (title, detail) = match plan.mode {
            Mode::Duplicates => ("No duplicates", "Every file here is different."),
            Mode::Rename => match app.rename.way {
                Way::Photos => ("No photos to rename", "There are none here, or their names already look like that."),
                Way::Music => ("No music to rename", "There is none here, or the names already look like that."),
                Way::Documents => {
                    ("No documents to rename", "There are none here, or their names already look like that.")
                }
                Way::Replace => ("Nothing found", "No name here has that in it."),
                _ => ("Nothing to rename", "Every name already looks like that."),
            },
            _ => ("All tidy", "Every file here is where your rules want it."),
        };
        return centered(k, &glyphs::CIRCLE_CHECK, title, detail).key("empty");
    }
    let kit = k.clone();
    let list = col()
        .key("changes")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            folder.rows.len(),
            ROW_HEIGHT,
            |app: &App, i| {
                let key = app.folder.plan.as_ref().zip(app.folder.rows.get(i)).map(|(plan, row)| row.key(plan));
                Cow::Owned(key.unwrap_or_default())
            },
            move |app: &App, i| line(app, i, &kit),
        )
        .virtual_rows_version(folder.version);
    let nothing = plan.operations.is_empty().then(|| {
        row().w_full().px(24.0).pb(8.0).child(
            muted(
                k,
                if plan.mode == Mode::Rename {
                    "Nothing to rename. These files keep their names."
                } else {
                    "Nothing to move. These files stay where they are."
                },
            )
            .key("empty"),
        )
    });
    let scroll =
        col().key("list").w_full().grow(1.0).min_h(0.0).px(16.0).scroll(ScrollSpec { stick_bottom: false }).child(list);
    col().w_full().child_if(nothing).child(scroll)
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
            };
            let symbol = match symbol {
                GroupIcon::Folder => &glyphs::FOLDER,
                GroupIcon::Copies => &glyphs::COPY,
                GroupIcon::Rename => &glyphs::CURSOR_TEXT,
                GroupIcon::Trash => &super::TRASH,
                GroupIcon::Stays => &glyphs::FILE,
            };
            // Only a long name may give way to the names after it.
            let name = text(title.clone()).font(k.ty.ui_medium).color(k.c.text_base);
            let name = if title.chars().count() > 36 { name.w(260.0).truncate_middle() } else { name };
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
            base().hover_fill(k.c.hover).child(check).child(open_line)
        }
        Row::Change(op) if plan.mode == Mode::Rename => {
            base().hover_fill(k.c.hover).child(rename::line(app, k, *op, &plan.operations[*op]))
        }
        Row::Change(op) => {
            let i = *op;
            let op = &plan.operations[i];
            let check = Checkbox::new(!folder.unchecked.contains(&op.id))
                .label(describe(op))
                .on_toggle(move |app: &mut App| app.check(&[i]))
                .build(k)
                .shrink()
                .min_w(0.0);
            base().child(indent()).child(check)
        }
        Row::Copy(group, member) => {
            let group = &plan.duplicate_groups[*group];
            let member = group.members[*member].clone();
            let keeping = member == group.keeper;
            let name = label(k, member.clone()).truncate_middle().shrink();
            let side = if keeping {
                small(k, "Kept").mr(12.0)
            } else {
                let id = group.id.clone();
                Button::new("Keep this one")
                    .variant(ButtonVariant::GhostMuted)
                    .disabled(app.is_applying())
                    .on_press(move |app: &mut App| app.keep_copy(&id, &member))
                    .build(k)
            };
            let mark = icon(if keeping { &glyphs::CHECK } else { &glyphs::FILE }, 16.0).color(k.c.icon_muted);
            base().child(indent()).child(mark).child(name).child(row().grow(1.0)).child(side)
        }
        Row::Unmatched(i) => {
            let rel = plan.unmatched[*i].clone();
            let name = label(k, rel.clone()).truncate_middle().shrink();
            let add = Button::new("Add a rule…")
                .variant(ButtonVariant::GhostMuted)
                .on_press(move |app: &mut App| app.new_rule(Some(&rel)))
                .build(k);
            base().child(indent()).child(name).child(row().grow(1.0)).child(add)
        }
        Row::Skipped(i) => {
            let skipped = &plan.skipped[*i];
            let name = label(k, file_name(&skipped.path).to_owned()).truncate_middle().shrink();
            base().child(indent()).child(name).child(small(k, skipped.reason.clone()).truncate().shrink())
        }
    }
}

fn footer(app: &App, k: &Kit) -> El {
    let folder = &app.folder;
    let saved = app.saved();
    let bar = row().w_full().px(24.0).py(12.0).gap(16.0).center_y();
    if let Some(work) =
        folder.work.as_ref().filter(|work| folder.plan.is_some() && (app.is_applying() || work.is_slow()))
    {
        let part = (work.total > 0).then(|| work.completed as f32 / work.total as f32);
        let stop = Button::new("Stop").on_press(|app: &mut App| app.cancel()).build(k).key("stop");
        return bar
            .child(muted(k, work.label.clone()).key("working").role("status"))
            .child(Progress::new(part).label(work.label.clone()).build(k).grow(1.0))
            .child(stop);
    }
    let subfolders = Checkbox::new(saved.subfolders)
        .label("Include subfolders")
        .on_toggle(|app: &mut App| app.set_subfolders(!app.saved().subfolders))
        .build(k)
        .key("subfolders");
    let automatic = (folder.tab == Tab::Tidy).then(|| {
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
    let ready = folder.plan.as_ref().is_some_and(|plan| !plan.operations.is_empty());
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
    bar.child(subfolders).child_if(automatic).child(row().grow(1.0)).child(buttons)
}
