//! The templates next to the rules of a folder, and the question after one was changed.

use rune::{El, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Dialog, IconButton, IconButtonVariant, Kit, glyphs};
use sorta_core::config::Rule;

use super::pages::{mark, summary, two_lines, when_near};
use super::{ChildIf, divider, small};
use crate::rows::{self, file_name};
use crate::rule::title_of;
use crate::state::App;

/// One template. Pressing it changes it, and the plus at its end gives the folder a copy.
fn template(app: &App, k: &Kit, i: usize, rule: &Rule) -> El {
    let here = app.has_rule(rule);
    let owner = app.rules_owner();
    let name = title_of(rule);
    let words = summary(rule, true);
    let folders = app.templates.used.get(i).map(Vec::as_slice).unwrap_or_default();
    let used = if folders.is_empty() { String::new() } else { format!(". {} has it", rows::folders(folders)) };
    let used = if folders.len() > 1 { used.replace(" has it", " have it") } else { used };
    let detail = small(k, words.clone()).truncate().shrink().min_w(0.0);
    let open = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .center_y()
        .py(9.0)
        .role("button")
        .label(format!("Change the {name} template: {words}"))
        .help(format!("Change this template{used}"))
        .key(format!("change-template:{i}"))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.change_template(i);
            tx.focus("rule-search", false);
        })
        .child(mark(k, rule))
        .child(two_lines(k, name.clone(), detail));
    let delete = IconButton::new(&glyphs::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .help(format!("Delete the {name} template. Folders keep their rules"))
        .on_press(move |app: &mut App| app.delete_template(i))
        .build(k)
        .key(format!("delete-template:{i}"));
    let end = if here {
        let label = format!("{owner} has the {name} rule");
        let tick = icon(&glyphs::CHECK, 16.0).color(k.c.icon_muted);
        let end = row().w(28.0).h(28.0).center_y().justify_center().role("img").label(label.clone());
        end.help(label).child(tick).key(format!("has-template:{i}"))
    } else {
        IconButton::new(&glyphs::PLUS)
            .variant(IconButtonVariant::GhostMuted)
            .help(format!("Add the {name} rule to {owner}"))
            .on_press(move |app: &mut App| app.use_template(i))
            .build(k)
            .key(format!("use-template:{i}"))
    };
    let open = if here { open.opacity(0.6) } else { open };
    let line = row().w_full().pl(8.0).pr(4.0).gap(2.0).center_y().radius(k.radius.md).hover_fill(k.c.hover);
    line.hover_group().child(open).child(when_near(delete)).child(end).key(format!("template:{i}"))
}

fn error(app: &App, k: &Kit) -> Option<El> {
    let error = app.templates.error.clone()?;
    Some(text(error).font(k.ty.small).color(k.c.danger.fg).wrap().shrink().role("alert").key("templates-error"))
}

/// The templates, to pick from for the folder on the page.
pub fn panel(app: &App, k: &Kit) -> El {
    let title = text("Templates").font(k.ty.ui_medium).color(k.c.text_base).role("heading");
    let about = format!("Rules you keep for any folder. {} gets its own copy.", app.rules_owner());
    let head = col().w_full().px(8.0).gap(4.0).child(title).child(small(k, about).wrap());
    let templates = app.templates.rules().iter().enumerate().map(|(i, rule)| template(app, k, i, rule));
    let new = Button::new("New template")
        .icon(&glyphs::PLUS)
        .variant(ButtonVariant::GhostMuted)
        .on_press(|app: &mut App, tx: &mut Tx| {
            app.new_template();
            tx.focus("rule-search", false);
        })
        .build(k)
        .key("new-template");
    col()
        .key("templates")
        .w_full()
        .px(8.0)
        .py(20.0)
        .gap(10.0)
        .child(head)
        .child(col().w_full().children(templates))
        .child(divider(k))
        .child(row().child(new))
        .child_if(error(app, k).map(|error| row().px(8.0).child(error)))
}

/// Asks about the folders that have a rule like the template was.
pub fn question(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(changed) = &app.templates.changed else { return };
    let count = changed.folders.len();
    let folders = changed.folders.iter().enumerate().map(|(i, (folder, ticked))| {
        let tick = Checkbox::new(*ticked)
            .label(file_name(&folder.to_string_lossy()).to_owned())
            .on_toggle(move |app: &mut App| {
                if let Some((_, ticked)) = app.templates.changed.as_mut().and_then(|changed| changed.folders.get_mut(i))
                {
                    *ticked = !*ticked;
                }
            })
            .build(k)
            .key(format!("update-folder:{i}"));
        row().child(tick)
    });
    let folders: Vec<El> = folders.collect();
    let none = !changed.folders.iter().any(|(_, ticked)| *ticked);
    let keep = Button::new("Only the template")
        .variant(ButtonVariant::Ghost)
        .on_press(|app: &mut App| app.update_folders(false))
        .build(k)
        .key("only-template");
    let update = Button::new(if count == 1 { "Change it too" } else { "Change them too" })
        .variant(ButtonVariant::Contrast)
        .disabled(none)
        .on_press(|app: &mut App| app.update_folders(true))
        .build(k)
        .key("update-folders");
    Dialog::alert(
        "template-changed",
        if count == 1 { "Change it in this folder too?" } else { "Change it in these folders too?" },
    )
    .open(true)
    .fit()
    .description(format!(
        "{} the {} rule as it was before.",
        if count == 1 { "This one has" } else { "They have" },
        title_of(&changed.old)
    ))
    .child(col().w_full().px(16.0).pb(16.0).gap(10.0).children(folders))
    .footer(row().w_full().gap(8.0).justify_end().child(keep).child(update))
    .on_close(|app: &mut App| app.update_folders(false))
    .build(k, layer);
}
