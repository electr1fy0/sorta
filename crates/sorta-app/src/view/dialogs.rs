use rune::{El, row};
use rune_kit::{Button, ButtonVariant, Dialog, Kit};
use sorta_core::{t, tn};

use crate::rows::size;
use crate::state::App;

pub fn delete_for_good(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(record) = &app.deleting else { return };
    let count = record.operations.len();
    let bytes = record.operations.iter().map(|op| op.size).sum();
    let buttons = row()
        .w_full()
        .gap(8.0)
        .justify_end()
        .child(
            Button::new(t!("Keep them"))
                .variant(ButtonVariant::Ghost)
                .on_press(|app: &mut App| app.deleting = None)
                .build(k)
                .key("delete-cancel"),
        )
        .child(
            Button::new(t!("Delete for good"))
                .variant(ButtonVariant::Danger)
                .on_press(|app: &mut App| app.delete_for_good())
                .build(k)
                .key("delete-confirm"),
        );
    Dialog::alert("delete-copies", tn!(count, "Delete this extra copy?", "Delete these {n} extra copies?"))
        .open(true)
        .fit()
        .description(t!("This frees {size}. The copy you kept stays. You can't undo this.", size = size(bytes)))
        .footer(buttons)
        .on_close(|app: &mut App| app.deleting = None)
        .build(k, layer);
}
