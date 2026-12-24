//! The strip that says what to try next, while someone practices on made-up files.

use rune::{El, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit};
use sorta_core::t;

use super::{ChildIf, divider, intro};
use crate::lesson::{Arrival, DROP, NEW_FILE, Task};
use crate::state::App;

const TASKS: [Task; 5] = [Task::Pick, Task::Move, Task::Undo, Task::Keep, Task::Rule];

/// Making a rule takes a few steps, and the strip goes along with them.
fn rule_words(app: &App) -> &'static str {
    let rule = &app.rule;
    if !app.is_building() {
        t!("Now give invoices a folder of their own. Press New rule.")
    } else if rule.lines.is_empty() && rule.query.text.trim().is_empty() {
        t!("Type invoice in the search box.")
    } else if rule.lines.is_empty() {
        t!("Now click Name contains invoice.")
    } else if rule.moves && rule.folder.text.trim().is_empty() {
        t!("Type Invoices in the Move to box.")
    } else {
        t!("Last step: press Save as rule.")
    }
}

pub fn strip(app: &App, k: &Kit) -> Option<El> {
    let lesson = app.lesson.as_ref()?;
    // Each one names what to press next, as it is written on the button.
    let words = match (lesson.task, lesson.arrival) {
        (Task::Pick, _) => t!("These files are made up. Click one of the ways to sort them.").to_owned(),
        (Task::Move, _) => t!("Nothing has moved yet. Press {button} below.", button = app.action()),
        (Task::Undo, _) => t!("Sorted! Now press Undo to take it all back.").to_owned(),
        (Task::Keep, Arrival::Not) => t!("Sorta can also do this by itself. Press Keep it sorted.").to_owned(),
        (Task::Keep, Arrival::Coming { .. }) => t!("Watching. A new file is on its way…").to_owned(),
        (Task::Keep, Arrival::Here) => t!("{file} arrived and went to Documents. Press Next.", file = NEW_FILE),
        (Task::Rule, _) => rule_words(app).to_owned(),
        (Task::Done, _) => t!("You've got it. Press Continue.").to_owned(),
    };
    let mut dots = row().key("lesson-dots").gap(5.0).role("img").label(match lesson.task {
        Task::Done => t!("All done").to_owned(),
        task => t!("Task {n} of {total}", n = task as usize + 1, total = TASKS.len()),
    });
    for task in TASKS {
        let done = (task as usize) < lesson.task as usize;
        let color = match task == lesson.task {
            true => k.c.text_base,
            false if done => k.c.bg_accent,
            false => k.c.text_muted.alpha(0.3),
        };
        dots = dots.child(row().w(6.0).h(6.0).radius(3.0).fill(color));
    }
    let undo = lesson.moved.clone().filter(|_| lesson.task == Task::Undo).map(|id| {
        let undo = Button::new(t!("Undo")).variant(ButtonVariant::Contrast);
        undo.on_press(move |app: &mut App| app.undo(&id)).build(k).key("lesson-undo")
    });
    let keep = (lesson.task == Task::Keep).then(|| match lesson.arrival {
        Arrival::Not => Some(
            Button::new(t!("Keep it sorted"))
                .variant(ButtonVariant::Contrast)
                .on_press(|app: &mut App| {
                    let path = app.folder.path.clone();
                    app.set_automatic(&path, true);
                })
                .build(k)
                .key("lesson-keep"),
        ),
        Arrival::Coming { .. } => None,
        Arrival::Here => Some(
            Button::new(t!("Next"))
                .variant(ButtonVariant::Contrast)
                .on_press(|app: &mut App| app.did(Task::Keep))
                .build(k)
                .key("lesson-next"),
        ),
    });
    let keep = keep.flatten();
    let drop = match lesson.arrival {
        Arrival::Coming { elapsed, .. } if lesson.task == Task::Keep => Some(intro::drop_in((elapsed / DROP) as f32)),
        _ => None,
    };
    let rule = (lesson.task == Task::Rule && !app.is_building()).then(|| {
        let new = Button::new(t!("New rule")).variant(ButtonVariant::Contrast);
        new.on_press(|app: &mut App, tx: &mut Tx| {
            app.new_rule(None);
            tx.focus("rule-search", false);
        })
        .build(k)
        .key("lesson-rule")
    });
    let done = lesson.task == Task::Done;
    let go = Button::new(if done { t!("Continue") } else { t!("Skip") })
        .variant(if done { ButtonVariant::Contrast } else { ButtonVariant::Ghost })
        .disabled(app.is_applying())
        .on_press(|app: &mut App| app.end_lesson())
        .build(k)
        .key("lesson-end");
    let line = row()
        .w_full()
        .min_h(52.0)
        .px(24.0)
        .py(12.0)
        .gap(12.0)
        .center_y()
        .flex_wrap()
        .child(dots)
        .child(
            text(words)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .wrap()
                .shrink()
                .min_w(0.0)
                .role("status")
                .key("lesson-words"),
        )
        .child_if(drop.map(|drop| drop.key("lesson-drop")))
        .child(row().key("lesson-gap").grow(1.0))
        .child(row().key("lesson-buttons").gap(8.0).child_if(undo).child_if(keep).child_if(rule).child(go));
    Some(col().key("lesson").w_full().fill(k.c.hover).child(divider(k)).child(line))
}
