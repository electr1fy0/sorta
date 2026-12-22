use std::borrow::Cow;

use rune::{El, GrowthSpec, ScrollSpec, Tx, col, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, Callout, Checkbox, IconButton, IconButtonVariant, Kit, Progress, SegmentedControl, Spinner,
    TextInput, glyphs,
};
use sorta_core::Mode;
use sorta_core::case::Case;

use super::{ChildIf, centered, divider, label, muted, small};
use crate::rows::{GroupIcon, Row, describe, file_name};
use crate::state::{App, Folder, Tab};

const ROW_HEIGHT: f32 = 36.0;
const TABS: [Tab; 3] = [Tab::Tidy, Tab::Duplicates, Tab::Rename];
const CASES: [(Case, &str); 7] = [
    (Case::Lower, "my file"),
    (Case::Title, "My File"),
    (Case::Kebab, "my-file"),
    (Case::Snake, "my_file"),
    (Case::Camel, "myFile"),
    (Case::Pascal, "MyFile"),
    (Case::Upper, "MY_FILE"),
];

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
    let tabs = SegmentedControl::new(&["Tidy", "Duplicates", "Rename"], shown)
        .label("What to do")
        .key("tabs")
        .segment_key(0, "tab:tidy")
        .segment_key(1, "tab:duplicates")
        .segment_key(2, "tab:rename")
        .fit()
        .on_pick(|app: &mut App, i, _| app.set_tab(TABS[i]))
        .build(k);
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
                .child_if((folder.tab == Tab::Rename).then(|| case_picker(folder, k)))
                .child_if((folder.tab != Tab::Duplicates).then(|| ask_box(app, k)))
                .child_if(notice(app, k)),
        )
        .child(content(app, k).grow(1.0).min_h(0.0))
        .child(divider(k))
        .child(footer(app, k))
}

fn case_picker(folder: &Folder, k: &Kit) -> El {
    let mut choices = row().w_full().gap(6.0).flex_wrap();
    for (case, example) in CASES {
        let chosen = folder.case == Some(case) && folder.asked.is_none();
        let button = Button::new(example)
            .variant(if chosen { ButtonVariant::Contrast } else { ButtonVariant::Outline })
            .pressed(chosen)
            .on_press(move |app: &mut App| app.set_case(case));
        choices = choices.child(button.build(k).key(format!("case:{}", case.as_str())));
    }
    choices
}

fn ask_box(app: &App, k: &Kit) -> El {
    let folder = &app.folder;
    let hint = match folder.tab {
        Tab::Rename => "Or describe the names you want, like “start with the date”",
        _ => "Or say what you want, like “put screenshots together and invoices in Taxes”",
    };
    let input = TextInput::new(&folder.ask)
        .label("Say what you want")
        .placeholder(hint)
        .on_edit(|app: &mut App| &mut app.folder.ask)
        .on_submit(|app: &mut App, _| app.ask())
        .build(k)
        .key("ask")
        .grow(1.0);
    let ask = Button::new("Ask")
        .icon(&glyphs::SPARKLE)
        .disabled(folder.ask.text.trim().is_empty() || app.is_applying())
        .on_press(|app: &mut App| app.ask())
        .build(k)
        .key("ask-button");
    let back = folder.asked.is_some().then(|| {
        Button::new(if folder.tab == Tab::Rename { "Clear" } else { "Back to my rules" })
            .variant(ButtonVariant::Ghost)
            .disabled(app.is_applying())
            .on_press(|app: &mut App| app.stop_asking())
            .build(k)
            .key("stop-asking")
    });
    row().w_full().gap(8.0).center_y().child(input).child(ask).child_if(back)
}

/// The one thing to know about before looking at the list.
fn notice(app: &App, k: &Kit) -> Option<El> {
    let folder = &app.folder;
    if let Some(error) = &folder.error {
        let again = Button::new("Try again").on_press(|app: &mut App| app.preview()).build(k).key("try-again");
        let callout = Callout::danger().title(error.clone()).trailing(again);
        return Some(callout.on_close(|app: &mut App| app.folder.error = None).build(k).key("error").w_full());
    }
    if let Some(done) = &folder.finished {
        let mut buttons = row().gap(8.0);
        if let Some(id) = done.undo.clone() {
            let undo = Button::new("Undo").disabled(folder.work.is_some());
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
    if folder.asked.is_some() && !app.has_ai() {
        let add = Button::new("Add a key").variant(ButtonVariant::Contrast);
        return Some(
            Callout::info()
                .title("Asking needs a Groq API key")
                .description("Only file names are sent, never what is inside. A key is free at console.groq.com.")
                .action(add.on_press(|app: &mut App| app.open_settings()).build(k).key("add-key"))
                .build(k)
                .key("needs-key")
                .w_full(),
        );
    }
    let plan = folder.plan.as_ref()?;
    if !plan.questions.is_empty() {
        let mut questions = col().w_full().gap(10.0);
        for (i, (question, answer)) in plan.questions.iter().zip(&folder.answers).enumerate() {
            let input = TextInput::new(answer)
                .label(question.clone())
                .on_edit(move |app: &mut App| &mut app.folder.answers[i])
                .on_submit(|app: &mut App, _| app.answer())
                .build(k)
                .key(format!("answer:{i}"))
                .w_full();
            questions = questions.child(col().w_full().gap(4.0).child(label(k, question.clone()).wrap()).child(input));
        }
        let send = Button::new("Continue").variant(ButtonVariant::Contrast).on_press(|app: &mut App| app.answer());
        return Some(questions.child(row().child(send.build(k).key("answer"))));
    }
    if plan.mode == Mode::Goal && !plan.summary.is_empty() {
        return Some(muted(k, plan.summary.clone()).key("summary").wrap());
    }
    (!plan.warnings.is_empty())
        .then(|| Callout::warning().title(plan.warnings.join("\n")).build(k).key("warnings").w_full())
}

fn content(app: &App, k: &Kit) -> El {
    let folder = &app.folder;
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
            None if folder.tab == Tab::Rename && folder.asked.is_none() => {
                centered(k, &glyphs::CURSOR_TEXT, "How should names look?", "Pick a style to see every new name first.")
            }
            None => col(),
        };
    };
    if !plan.questions.is_empty() {
        return col();
    }
    if folder.rows.is_empty() {
        let (title, detail) = match plan.mode {
            Mode::Duplicates => ("No duplicates", "Every file here is different."),
            Mode::Rename => ("Nothing to rename", "Every name already looks like that."),
            Mode::Goal => ("Nothing to change", "Try saying it another way."),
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
        row()
            .w_full()
            .px(24.0)
            .pb(8.0)
            .child(muted(k, "Nothing to move. These files stay where they are.").key("empty"))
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
        Row::Change(op) => {
            let i = *op;
            let op = &plan.operations[i];
            let check = Checkbox::new(!folder.unchecked.contains(&op.id))
                .label(describe(op))
                .on_toggle(move |app: &mut App| app.check(&[i]))
                .build(k)
                .shrink()
                .min_w(0.0);
            let nested = plan.mode != Mode::Rename;
            base().child_if(nested.then(indent)).child(check)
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
    if let Some(work) = folder.work.as_ref().filter(|_| folder.plan.is_some()) {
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
    let automatic = (folder.tab == Tab::Tidy && folder.asked.is_none()).then(|| {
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
            .disabled(app.selected() == 0)
            .on_press(|app: &mut App| app.apply())
            .build(k)
            .key("apply")
    });
    bar.child(subfolders).child_if(automatic).child(row().grow(1.0)).child_if(go)
}
