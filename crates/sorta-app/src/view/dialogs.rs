use rune::{El, row};
use rune_kit::{Button, ButtonVariant, Dialog, Kit};

use crate::rows::size;
use crate::state::App;

pub fn delete_for_good(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(record) = &app.deleting else { return };
    let count = record.operations.len();
    let bytes = record.operations.iter().map(|op| op.size).sum();
    let what = if count == 1 { "this extra copy".into() } else { format!("these {count} extra copies") };
    let buttons = row()
        .w_full()
        .gap(8.0)
        .justify_end()
        .child(
            Button::new("Keep them")
                .variant(ButtonVariant::Ghost)
                .on_press(|app: &mut App| app.deleting = None)
                .build(k)
                .key("delete-cancel"),
        )
        .child(
            Button::new("Delete for good")
                .variant(ButtonVariant::Danger)
                .on_press(|app: &mut App| app.delete_for_good())
                .build(k)
                .key("delete-confirm"),
        );
    Dialog::alert("delete-copies", format!("Delete {what}?"))
        .open(true)
        .fit()
        .description(format!("This frees {}. The copy you kept stays. You can't undo this.", size(bytes)))
        .footer(buttons)
        .on_close(|app: &mut App| app.deleting = None)
        .build(k, layer);
}
