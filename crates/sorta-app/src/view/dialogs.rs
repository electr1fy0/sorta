use rune::{El, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Dialog, IconButton, IconButtonVariant, Kit, TextInput, glyphs};

use sorta_core::names::Block;

use super::{ChildIf, rename, small};
use crate::rows::size;
use crate::state::{App, Ask};

fn field(k: &Kit, title: &str, input: El, detail: &str) -> El {
    col()
        .w_full()
        .gap(6.0)
        .child(text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_base))
        .child(input.w_full())
        .child_if((!detail.is_empty()).then(|| small(k, detail).wrap()))
}

/// What a file has to be besides its name, with a button for each thing that isn't asked yet.
fn conditions(app: &App, k: &Kit) -> El {
    let mut lines = col().w_full().gap(8.0);
    for (ask, edit) in &app.rule.asks {
        let ask = *ask;
        let key = format!("ask:{}", ask.key());
        let input = TextInput::new(edit)
            .label(ask.title())
            .placeholder(ask.placeholder())
            .width(None)
            .on_edit_opt(move |app: &mut App| {
                app.rule.asks.iter_mut().find(|(other, _)| *other == ask).map(|(_, edit)| edit)
            })
            .on_change(|app: &mut App, _| app.try_rule())
            .on_submit(|app: &mut App, _| app.save_rule())
            .build(k)
            .key(key.clone());
        let remove = IconButton::new(&glyphs::CLOSE)
            .variant(IconButtonVariant::GhostMuted)
            .help(format!("Remove \u{201c}{}\u{201d}", ask.title()))
            .on_press(move |app: &mut App| app.remove_ask(ask))
            .build(k)
            .key(format!("remove-{key}"));
        let title = text(ask.title()).font(k.ty.ui).color(k.c.text_base);
        lines = lines.child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(row().w(124.0).min_w(124.0).child(title))
                .child(input.grow(1.0).min_w(0.0))
                .child(remove),
        );
    }
    let left: Vec<Ask> =
        Ask::ALL.into_iter().filter(|ask| app.rule.asks.iter().all(|(other, _)| other != ask)).collect();
    let mut buttons = row()
        .w_full()
        .gap(4.0)
        .flex_wrap()
        .center_y()
        .child(small(k, if app.rule.asks.is_empty() { "Only if" } else { "And" }).mr(4.0));
    for ask in &left {
        let ask = *ask;
        let button =
            Button::new(ask.short()).variant(ButtonVariant::GhostMuted).on_press(move |app: &mut App, tx: &mut Tx| {
                app.add_ask(ask);
                tx.focus(format!("ask:{}", ask.key()), true);
            });
        buttons = buttons.child(button.build(k).key(format!("add-ask:{}", ask.key())));
    }
    lines.child_if((!left.is_empty()).then_some(buttons))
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
        .on_change(|app: &mut App, _| app.try_rule())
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
    let pattern = TextInput::new(&rule.pattern)
        .label("Give them new names")
        .placeholder("Keep their names")
        .spans(rename::block_spans(k, &rule.pattern.text))
        .on_edit(|app: &mut App| &mut app.rule.pattern)
        .on_change(|app: &mut App, _| app.try_rule())
        .on_submit(|app: &mut App, _| app.save_rule())
        .build(k)
        .key("rule-pattern");
    let blocks = [Block::Date, Block::FoundDate, Block::Year, Block::Month, Block::Title, Block::Number, Block::Name];
    let add = |app: &mut App, block, tx: &mut Tx| {
        app.add_rule_block(block);
        tx.focus("rule-pattern", true);
    };
    let clean = Checkbox::new(rule.clean)
        .label("Clean up their names")
        .on_toggle(|app: &mut App| {
            app.rule.clean = !app.rule.clean;
            app.try_rule();
        })
        .build(k)
        .key("rule-clean");
    let example = rule.example.as_ref().map(|(old, new)| {
        let text = if old == new { format!("{old} keeps its name.") } else { format!("{old} becomes {new}") };
        small(k, text).key("rule-example").wrap()
    });
    let names = field(k, "Give them new names", pattern, "")
        .child(rename::block_buttons(k, "rule-block", &blocks, add))
        .child(row().child(clean))
        .child_if(example);
    let matches = rule.matches.as_ref().map(|names| {
        let some = names.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
        let text = match names.len() {
            0 => "Fits none of the files on screen.".to_owned(),
            count if count > 4 => format!("Fits {count} files here, such as {some}."),
            _ => format!("Fits {some}."),
        };
        small(k, text).key("rule-matches").wrap()
    });
    let trash = Checkbox::new(rule.trash)
        .label("Move them to the Trash instead")
        .on_toggle(|app: &mut App| {
            app.rule.trash = !app.rule.trash;
            app.try_rule();
        })
        .build(k)
        .key("rule-trash");
    let place = if rule.trash {
        col().w_full()
    } else {
        field(k, "Go to this folder", folder, "Archive/{year}-{month} makes a folder for each month.")
    };
    let about_words = if rule.asks.is_empty() {
        "Put commas between them."
    } else {
        "Put commas between them, or leave this empty for any name."
    };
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
                .on_press(|app: &mut App| app.close_rule())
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
    let owner = app.rules_owner();
    let title = format!("{} for {owner}", if rule.index.is_some() { "Change rule" } else { "New rule" });
    Dialog::new("rule-editor", title)
        .open(true)
        .fit()
        .child(
            col()
                .w_full()
                .gap(16.0)
                .padding(16.0)
                .child(
                    field(k, "Files with any of these in the name", words, about_words)
                        .child(conditions(app, k))
                        .child_if(matches),
                )
                .child(place.gap(8.0).child(row().child(trash)))
                .child_if((!rule.trash).then_some(names))
                .child_if(error),
        )
        .footer(buttons)
        .on_close(|app: &mut App| app.close_rule())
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
