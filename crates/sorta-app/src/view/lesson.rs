//! The strip that says what to try next, while someone practices on made-up files.

use rune::{El, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

use super::{ChildIf, divider};
use crate::lesson::Task;
use crate::state::App;

const TASKS: [Task; 4] = [Task::Pick, Task::Move, Task::Undo, Task::Rule];

pub fn strip(app: &App, k: &Kit) -> Option<El> {
    let lesson = app.lesson.as_ref()?;
    let words = match lesson.task {
        Task::Pick => "These files are made up. Pick how to sort them.",
        Task::Move => "Nothing has moved yet. Press Move.",
        Task::Undo => "Changed your mind? Take it all back.",
        Task::Rule => "Now a rule of your own. Try one for the invoices.",
        Task::Done => "That's all there is to it.",
    };
    let mut dots = row().gap(5.0).role("img").label(match lesson.task {
        Task::Done => "All done".to_owned(),
        task => format!("Task {} of {}", task as usize + 1, TASKS.len()),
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
        let undo = Button::new("Undo").variant(ButtonVariant::Contrast);
        undo.on_press(move |app: &mut App| app.undo(&id)).build(k).key("lesson-undo")
    });
    let rule = (lesson.task == Task::Rule && !app.is_building()).then(|| {
        let new = Button::new("New rule").variant(ButtonVariant::Contrast);
        new.on_press(|app: &mut App, tx: &mut Tx| {
            app.new_rule(None);
            tx.focus("rule-search", false);
        })
        .build(k)
        .key("lesson-rule")
    });
    let done = lesson.task == Task::Done;
    let go = Button::new(if done { "Continue" } else { "Skip" })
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
        .child(text(words).font(k.ty.ui_medium).color(k.c.text_base).wrap().shrink().min_w(0.0).role("status"))
        .child(row().grow(1.0))
        .child(row().gap(8.0).child_if(undo).child_if(rule).child(go));
    Some(col().key("lesson").w_full().fill(k.c.hover).child(divider(k)).child(line))
}
