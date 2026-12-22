use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, Dialog, Kit, TextInput};

use super::{ChildIf, small};
use crate::rows::size;
use crate::state::{App, RuleEditor};

fn field(k: &Kit, title: &str, input: El, detail: &str) -> El {
    col()
        .w_full()
        .gap(6.0)
        .child(text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_base))
        .child(input.w_full())
        .child_if((!detail.is_empty()).then(|| small(k, detail).wrap()))
}

pub fn rule(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let rule = &app.rule;
    if !rule.open {
        return;
    }
    let words = TextInput::new(&rule.words)
        .label("Files with any of these in the name")
        .placeholder("invoice, receipt, .pdf")
        .on_edit(|app: &mut App| &mut app.rule.words)
        .on_submit(|app: &mut App, _| app.save_rule())
        .build(k)
        .key("rule-words");
    let folder = TextInput::new(&rule.folder)
        .label("Go to this folder")
        .placeholder("Invoices")
        .on_edit(|app: &mut App| &mut app.rule.folder)
        .on_submit(|app: &mut App, _| app.save_rule())
        .build(k)
        .key("rule-folder");
    let matches = app.rule_matches().map(|(count, names)| {
        let text = match count {
            0 => "Fits none of the files on screen.".to_owned(),
            1 => format!("Fits {}.", names.join("")),
            _ if count > names.len() => format!("Fits {count} files here, such as {}.", names.join(", ")),
            _ => format!("Fits {}.", names.join(", ")),
        };
        small(k, text).key("rule-matches").wrap()
    });
    let error = rule
        .error
        .as_ref()
        .map(|error| text(error.clone()).font(k.ty.small).color(k.c.danger.fg).wrap().role("alert").key("rule-error"));
    let buttons = row()
        .w_full()
        .gap(8.0)
        .justify_end()
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Ghost)
                .on_press(|app: &mut App| app.rule = RuleEditor::default())
                .build(k)
                .key("rule-cancel"),
        )
        .child(
            Button::new("Save")
                .variant(ButtonVariant::Contrast)
                .on_press(|app: &mut App| app.save_rule())
                .build(k)
                .key("rule-save"),
        );
    Dialog::new("rule-editor", if rule.index.is_some() { "Change rule" } else { "New rule" })
        .open(true)
        .fit()
        .child(
            col()
                .w_full()
                .gap(16.0)
                .padding(16.0)
                .child(field(k, "Files with any of these in the name", words, "Put commas between them."))
                .child(field(k, "Go to this folder", folder, ""))
                .child_if(matches)
                .child_if(error),
        )
        .footer(buttons)
        .on_close(|app: &mut App| app.rule = RuleEditor::default())
        .build(k, layer);
}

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
