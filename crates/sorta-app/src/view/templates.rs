//! The templates to pick rules from, and the question after one was changed.

use rune::{El, ScrollSpec, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Dialog, IconButton, IconButtonVariant, Kit, glyphs};
use sorta_core::config::Rule;

use super::picture::card;
use super::{ChildIf, small};
use crate::rows::file_name;
use crate::rule::{files_in_list, title_of};
use crate::state::App;

/// How wide a template is, so that three fit next to each other.
const WIDTH: f32 = 236.0;

/// Where a template is, in as many words as fit below it.
fn used_in(folders: &[std::path::PathBuf]) -> String {
    match folders {
        [] => "Not used yet".to_owned(),
        [one] => format!("In {}", file_name(&one.to_string_lossy())),
        several => format!("In {} folders", several.len()),
    }
}

fn template(app: &App, k: &Kit, i: usize, rule: &Rule) -> El {
    let here = app.has_rule(rule);
    let ticked = app.templates.ticked.contains(&i);
    let folders = app.templates.used.get(i).map(Vec::as_slice).unwrap_or_default();
    let used = if here { "Added".to_owned() } else { used_in(folders) };
    let all: Vec<_> = folders.iter().map(|path| file_name(&path.to_string_lossy()).to_owned()).collect();
    let name = title_of(rule);
    let label = format!("{name}: {}", files_in_list(rule));
    let tick = if here {
        icon(&glyphs::CHECK, 16.0).color(k.c.icon_muted).role("img").label(format!("{label}. Added"))
    } else {
        Checkbox::new(ticked).label(label).hide_label().on_toggle(move |app: &mut App| app.tick_template(i)).build(k)
    };
    let tick = tick.key(format!("template:{i}"));
    let edit = IconButton::new(&super::PENCIL)
        .variant(IconButtonVariant::GhostMuted)
        .help(format!("Change the {name} template"))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.change_template(i);
            tx.focus("rule-search", false);
        })
        .build(k)
        .key(format!("change-template:{i}"));
    let delete = IconButton::new(&glyphs::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .help(format!("Delete the {name} template. Folders keep their rules"))
        .on_press(move |app: &mut App| app.delete_template(i))
        .build(k)
        .key(format!("delete-template:{i}"));
    let picture = card(k, rule);
    let picture = if here {
        picture
    } else {
        picture.on_press(move |app: &mut App| app.tick_template(i)).tab_index(-1).a11y_hidden()
    };
    let used = small(k, used).truncate().shrink();
    let used = if all.is_empty() { used } else { used.help(format!("In {}", all.join(", "))) };
    let line = row().w_full().gap(6.0).center_y().child(tick).child(row().grow(1.0).min_w(0.0).child(used));
    let line = line.child(row().child(edit).child(delete));
    col().w(WIDTH).gap(6.0).child(picture.key("picture")).child(line).key(format!("template-card:{i}"))
}

fn error(app: &App, k: &Kit) -> Option<El> {
    let error = app.templates.error.clone()?;
    Some(text(error).font(k.ty.small).color(k.c.danger.fg).wrap().shrink().role("alert").key("templates-error"))
}

/// The templates for the folder on the page with rules.
fn shelf(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let owner = app.rules_owner();
    let count = app.templates.ticked.len();
    let add = match count {
        0 => format!("Add to {owner}"),
        1 => format!("Add 1 rule to {owner}"),
        count => format!("Add {count} rules to {owner}"),
    };
    let add = Button::new(add).variant(ButtonVariant::Contrast).disabled(count == 0);
    let cancel = Button::new("Cancel").variant(ButtonVariant::Ghost).on_press(|app: &mut App| app.close_templates());
    let footer = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child_if(error(app, k))
        .child(row().grow(1.0))
        .child(cancel.build(k).key("templates-cancel"))
        .child(add.on_press(|app: &mut App| app.use_templates()).build(k).key("use-templates"));
    let templates = app.templates.rules().iter().enumerate().map(|(i, rule)| template(app, k, i, rule));
    let about = format!("Pick rules for {owner}. It gets its own copies, and you can change those as you like.");
    let shelf = row().w_full().flex_wrap().gap(20.0).children(templates);
    let inside = col().w_full().px(16.0).pb(20.0).gap(16.0).child(small(k, about).wrap()).child(shelf);
    let scroll = ScrollSpec { stick_bottom: false };
    Dialog::new("templates", "Rule templates")
        .open(true)
        .width(790.0)
        .height(600.0)
        .body_padded(false)
        .body_scrollable(false)
        .child(col().key("templates-list").w_full().grow(1.0).min_h(0.0).scroll(scroll).child(inside))
        .footer(footer)
        .on_close(|app: &mut App| app.close_templates())
        .build(k, layer);
}

/// Asks about the folders that have a rule like the template was.
fn question(app: &App, k: &Kit, layer: &mut Vec<El>) -> bool {
    let Some(changed) = &app.templates.changed else { return false };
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
    true
}

pub fn templates(app: &App, k: &Kit, layer: &mut Vec<El>) {
    if !question(app, k, layer) && app.templates.open {
        shelf(app, k, layer);
    }
}
