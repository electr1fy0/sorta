//! The templates next to the rules of a folder, and the questions about them.

use rune::{El, Tx, col, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, Checkbox, Dialog, IconButton, IconButtonVariant, Kit, Menu, MenuItem, Placement,
    SortableItem, SortableList, TextInput, glyphs,
};
use sorta_core::Template;
use sorta_core::config::Rule;
use sorta_core::{t, tn};

use super::pages::{ARROW, FOLDER, mark, summary, takes, two_lines, when_near};
use super::{ChildIf, Quiet, divider, drawings, small};
use crate::rows::{self, file_name};
use crate::rule::title_of;
use crate::state::App;

/// The key of the list of rules of the open template, for dragging.
const RULES: &str = "template-rules";

/// Several rules, drawn like one: the kinds of files on top of each other, an arrow and a folder.
fn set_mark(k: &Kit, rules: &[Rule], open: bool) -> El {
    let mut kinds = row().w(26.0).min_w(26.0).h(24.0);
    for (n, rule) in rules.iter().take(3).enumerate().rev() {
        kinds = kinds.child(drawings::file_kind(&takes(rule), 18.0).absolute(n as f32 * 4.0, n as f32 * 3.0));
    }
    let arrow = row().w(12.0).min_w(12.0).justify_center();
    let arrow = arrow.child(icon(&ARROW, 10.0).color(k.c.icon_muted.alpha(0.6)));
    let folder = row().w(30.0).min_w(30.0).justify_center().child(drawings::folder(FOLDER, rules.len(), open));
    let drawing = row().w(68.0).min_w(68.0).h(28.0).center_y().a11y_hidden();
    drawing.child(kinds).child(arrow).child(folder)
}

/// The plus that gives the folder what it lacks, or the tick that says it has it.
fn add_button(app: &App, k: &Kit, key: String, what: &str, here: bool, add: impl Fn(&mut App) + 'static) -> El {
    let owner = app.rules_owner();
    if here {
        let label = t!("{folder} has {what}", folder = owner, what = what);
        let tick = icon(&glyphs::CHECK, 16.0).color(k.c.icon_muted);
        let end = row().w(28.0).min_w(28.0).h(28.0).center_y().justify_center().role("img").label(label.clone());
        return end.help(label).child(tick).key(format!("has-{key}"));
    }
    IconButton::new(&glyphs::PLUS)
        .variant(IconButtonVariant::GhostMuted)
        .help(t!("Add {what} to {folder}", what = what, folder = owner))
        .on_press(add)
        .build(k)
        .key(format!("use-{key}"))
}

fn menu_button(app: &App, k: &Kit, i: usize, name: &str, layer: &mut Vec<El>) -> El {
    let button = IconButton::new(&super::MORE)
        .variant(IconButtonVariant::GhostMuted)
        .help(t!("Rename, duplicate or delete {name}", name = name))
        .on_press(move |app: &mut App| app.templates.menu = (app.templates.menu != Some(i)).then_some(i))
        .build(k)
        .key(format!("template-menu:{i}-trigger"));
    if app.templates.menu != Some(i) {
        return when_near(button);
    }
    let item = |label: &str, key: &str, act: fn(&mut App, usize, &mut Tx)| {
        MenuItem::new(label.to_owned()).key(key.to_owned()).on_select_tx(move |app: &mut App, tx| {
            app.templates.menu = None;
            act(app, i, tx);
        })
    };
    Menu::new(format!("template-menu:{i}"))
        .label(t!("Template"))
        .placement(Placement::BottomEnd)
        .open(true)
        .on_close(|app: &mut App| app.templates.menu = None)
        .item(item(t!("Rename"), "rename-template", |app, i, tx| {
            if app.templates.open != Some(i) {
                app.open_template(i);
            }
            tx.focus("template-name", true);
        }))
        .item(item(t!("Duplicate"), "duplicate-template", |app, i, _| app.duplicate_template(i)))
        .separator()
        .item(item(t!("Delete template"), "delete-template", |app, i, _| app.delete_template(i)))
        .build_overlay(k, layer);
    row().child(button)
}

/// One rule of the open template.
fn inner_rule(app: &App, k: &Kit, i: usize, at: usize, rule: &Rule, grip: Option<El>) -> El {
    let here = app.has_rule(rule);
    let name = title_of(rule);
    let words = summary(rule, true);
    let folders = app.templates.used.get(i).and_then(|used| used.get(at)).map(Vec::as_slice).unwrap_or_default();
    let used = if folders.is_empty() {
        String::new()
    } else {
        format!(". {}", tn!(folders.len(), "{folders} has it", "{folders} have it", folders = rows::folders(folders)))
    };
    let detail = small(k, words.clone()).truncate().shrink().min_w(0.0);
    let drawing = grip.unwrap_or_else(|| mark(k, rule));
    let open = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .center_y()
        .py(7.0)
        .role("button")
        .focusable(true)
        .label(t!("Change the {rule} rule of this template: {words}", rule = name, words = words))
        .help(format!("{}{used}", t!("Change this rule")))
        .key(format!("change-template-rule:{at}"))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.change_template_rule(i, at);
            tx.focus("rule-search", false);
        })
        .child(two_lines(k, name.clone(), detail));
    let remove = IconButton::new(&glyphs::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .help(t!("Take {name} out of the template. Folders keep it", name = name))
        .on_press(move |app: &mut App| app.delete_template_rule(i, at))
        .build(k)
        .key(format!("delete-template-rule:{at}"));
    let what = t!("the {name} rule", name = name);
    let add = add_button(app, k, format!("template-rule:{at}"), &what, here, move |app| app.use_template_rule(i, at));
    let line = row().w_full().pl(4.0).pr(4.0).gap(6.0).center_y().radius(k.radius.md).hover_fill(k.c.hover);
    line.hover_group().child(drawing).child(open).child(when_near(remove)).child(add)
}

/// The name, the rules and what can be done with them.
fn inside(app: &App, k: &Kit, i: usize, template: &Template) -> El {
    let name = TextInput::new(&app.templates.name)
        .label(t!("Name of this template"))
        .placeholder(t!("Name it"))
        .width(None)
        .on_edit(|app: &mut App| &mut app.templates.name)
        .on_submit(|app: &mut App, _| app.rename_template())
        .on_blur(|app: &mut App, _| app.rename_template())
        .quiet(k)
        .key("template-name")
        .w_full();
    let several = template.rules.len() > 1;
    let rules: Vec<El> =
        template.rules.iter().enumerate().map(|(at, rule)| inner_rule(app, k, i, at, rule, None)).collect();
    let list = if several {
        let ids = super::pages::rule_ids(&template.rules);
        let mut lines = rules.into_iter().map(Some).collect::<Vec<_>>();
        let items = template.rules.iter().enumerate().map(|(at, rule)| {
            let line = lines.get_mut(at).and_then(Option::take).unwrap_or_else(row);
            let title = title_of(rule);
            SortableItem::with_handle(ids[at].clone(), title, move |handle| {
                handle.bind(line.cursor(rune::Cursor::Grab))
            })
        });
        SortableList::new(RULES)
            .label(t!("Rules of this template, the one that wins first"))
            .gap(0.0)
            .state(&app.templates.sorting, |app: &mut App| &mut app.templates.sorting)
            .on_move_tx(move |app: &mut App, moved, tx| {
                app.move_template_rule(i, moved.from_index, moved.to_index);
                tx.instant();
            })
            .items(items)
            .build(k)
    } else {
        col().w_full().children(rules)
    };
    let add = Button::new(t!("Add a rule"))
        .icon(&glyphs::PLUS)
        .variant(ButtonVariant::GhostMuted)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.add_template_rule(i);
            tx.focus("rule-search", false);
        })
        .build(k)
        .key("add-template-rule");
    col()
        .key("template-inside")
        .w_full()
        .px(8.0)
        .pt(4.0)
        .pb(8.0)
        .gap(6.0)
        .child(name)
        .child(list)
        .child(row().child(add))
}

/// One template. Pressing it shows its rules, and the plus at its end gives the folder copies of them.
fn template(app: &App, k: &Kit, i: usize, template: &Template, layer: &mut Vec<El>) -> El {
    let shown = app.templates.open == Some(i);
    let has = template.rules.iter().filter(|rule| app.has_rule(rule)).count();
    let here = has == template.rules.len();
    let name = template.title().to_owned();
    let (drawing, words, what) = match template.rules.as_slice() {
        [rule] => (mark(k, rule), summary(rule, true), t!("the {name} rule", name = name)),
        rules => {
            let count = tn!(rules.len(), "1 rule", "{n} rules");
            let count = match has {
                0 => count,
                _ if here => count,
                has => t!("{rules}, {n} here", rules = count, n = has),
            };
            let titles: Vec<String> = rules.iter().map(title_of).collect();
            (set_mark(k, rules, shown), format!("{count}: {}", titles.join(", ")), t!("the {name} rules", name = name))
        }
    };
    let detail = small(k, words.clone()).truncate().shrink().min_w(0.0);
    let open = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .center_y()
        .py(9.0)
        .role("button")
        .focusable(true)
        .label(match shown {
            true => t!("Close the {name} template: {words}", name = name, words = words),
            false => t!("Open the {name} template: {words}", name = name, words = words),
        })
        .key(format!("open-template:{i}"))
        .on_press(move |app: &mut App| app.open_template(i))
        .child(drawing)
        .child(two_lines(k, name.clone(), detail));
    let menu = menu_button(app, k, i, &name, layer);
    let end = add_button(app, k, format!("template:{i}"), &what, here, move |app| app.use_template(i));
    let open = if here && !shown { open.opacity(0.6) } else { open };
    let line = row().w_full().pl(8.0).pr(4.0).gap(2.0).center_y().radius(k.radius.md).hover_fill(k.c.hover);
    let line = line.hover_group().child(open).child(menu).child(end);
    let all = col().w_full().child(line).child_if(shown.then(|| inside(app, k, i, template)));
    let all = if shown { all.radius(k.radius.lg).border(1.0, k.c.border_muted) } else { all };
    all.key(format!("template:{i}"))
}

fn error(app: &App, k: &Kit) -> Option<El> {
    let error = app.templates.error.clone()?;
    Some(text(error).font(k.ty.small).color(k.c.danger.fg).wrap().shrink().role("alert").key("templates-error"))
}

/// The templates, to pick from for the folder on the page.
pub fn panel(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let title = text(t!("Templates")).font(k.ty.ui_medium).color(k.c.text_base).role("heading");
    let about = t!("Rules you keep for any folder. {folder} gets its own copy.", folder = app.rules_owner());
    let head = col().w_full().px(8.0).gap(4.0).child(title).child(small(k, about).wrap());
    let templates: Vec<El> =
        app.templates.list.iter().enumerate().map(|(i, one)| template(app, k, i, one, layer)).collect();
    let none = templates.is_empty().then(|| small(k, t!("No templates yet.")).px(8.0));
    let new = Button::new(t!("New template"))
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
        .child(col().w_full().children(templates).child_if(none))
        .child(divider(k))
        .child(row().child(new))
        .child_if(error(app, k).map(|error| row().px(8.0).child(error)))
}

/// Asks what to call a template with all rules of the folder.
fn naming(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(name) = &app.templates.naming else { return };
    let count = app.rules.document.as_ref().map_or(0, |document| document.config.rules.len());
    let close = |app: &mut App| {
        app.templates.naming = None;
        app.templates.error = None;
    };
    let field = TextInput::new(name)
        .label(t!("Name of the template"))
        .width(None)
        .select_all_on_focus(true)
        .on_edit_opt(|app: &mut App| app.templates.naming.as_mut())
        .on_submit(|app: &mut App, _| app.save_folder_template())
        .quiet(k)
        .key("template-new-name")
        .w_full();
    let cancel = Button::new(t!("Cancel")).variant(ButtonVariant::Ghost).on_press(close).build(k).key("cancel-name");
    let save = Button::new(t!("Save template"))
        .variant(ButtonVariant::Contrast)
        .disabled(name.text.trim().is_empty())
        .on_press(|app: &mut App| app.save_folder_template())
        .build(k)
        .key("save-named-template");
    Dialog::new("name-template", t!("Save as a template"))
        .open(true)
        .fit()
        .description(tn!(
            count,
            "The rule of {folder}, to add to any folder.",
            "The {n} rules of {folder}, to add to any folder.",
            folder = app.rules_owner()
        ))
        .child(col().w_full().px(16.0).pb(16.0).gap(8.0).child(field).child_if(error(app, k)))
        .footer(row().w_full().gap(8.0).justify_end().child(cancel).child(save))
        .on_close(close)
        .build(k, layer);
}

/// Asks about the folders that have a rule like the template was.
pub fn dialogs(app: &App, k: &Kit, layer: &mut Vec<El>) {
    naming(app, k, layer);
    question(app, k, layer);
}

fn question(app: &App, k: &Kit, layer: &mut Vec<El>) {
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
    let keep = Button::new(t!("Only the template"))
        .variant(ButtonVariant::Ghost)
        .on_press(|app: &mut App| app.update_folders(false))
        .build(k)
        .key("only-template");
    let update = Button::new(tn!(count, "Change it too", "Change them too"))
        .variant(ButtonVariant::Contrast)
        .disabled(none)
        .on_press(|app: &mut App| app.update_folders(true))
        .build(k)
        .key("update-folders");
    Dialog::alert("template-changed", tn!(count, "Change it in this folder too?", "Change it in these folders too?"))
        .open(true)
        .fit()
        .description(tn!(
            count,
            "This one has the {rule} rule as it was before.",
            "They have the {rule} rule as it was before.",
            rule = title_of(&changed.old)
        ))
        .child(col().w_full().px(16.0).pb(16.0).gap(10.0).children(folders))
        .footer(row().w_full().gap(8.0).justify_end().child(keep).child(update))
        .on_close(|app: &mut App| app.update_folders(false))
        .build(k, layer);
}
