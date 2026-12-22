use jiff::Zoned;
use jiff::tz::TimeZone;
use rune::{El, ScrollSpec, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Callout, Checkbox, IconButton, IconButtonVariant, Kit, TextInput, glyphs};
use sorta_core::{Past, Place, Record, Status};

use super::sidebar::pick_folder;
use super::{ChildIf, centered, divider, heading, label, muted, small};
use crate::rows::file_name;
use crate::shortcuts::Command;
use crate::state::{App, rule_question};

/// A page that scrolls, with a comfortable line length.
fn sheet(key: &str) -> El {
    col().key(key.to_owned()).w_full().max_w(720.0).px(24.0).py(20.0).gap(16.0)
}

fn scrolling(content: El) -> El {
    col().w_full().scroll(ScrollSpec { stick_bottom: false }).child(content)
}

pub fn welcome(k: &Kit) -> El {
    let choose = Button::new("Choose a folder…")
        .shortcut(Command::Open.keys())
        .variant(ButtonVariant::Contrast)
        .on_press(pick_folder)
        .build(k)
        .key("choose-folder");
    col()
        .w_full()
        .items_center()
        .justify_center()
        .gap(8.0)
        .padding(32.0)
        .child(icon(&glyphs::FOLDER_OPEN, 32.0).color(k.c.icon_muted))
        .child(text("Which folder needs tidying?").font(heading(k)).color(k.c.text_base).role("heading").mt(6.0))
        .child(muted(k, "Pick one on the left, or drop one here."))
        .child(muted(k, "You see every change first. Nothing moves until you say so, and you can undo it."))
        .child(choose.mt(12.0))
}

pub fn rules(app: &App, k: &Kit) -> El {
    let page = &app.rules;
    let about = if app.rules_are_local() {
        "These rules are only for this folder. When two of them fit a file, the lower one wins."
    } else {
        "Where files go, and which ones. When two rules fit a file, the lower one wins."
    };
    let mut list = col().w_full().radius(k.radius.lg).border(1.0, k.c.border_base);
    let rules = page.document.iter().flat_map(|document| &document.config.rules).enumerate();
    for (i, rule) in rules {
        let words = rule_question(rule);
        let names = match &rule.names.pattern {
            Some(pattern) => Some(format!("Named {pattern}")),
            None => rule.names.clean.then(|| "Names cleaned up".to_owned()),
        };
        let remove = IconButton::new(&glyphs::CLOSE)
            .variant(IconButtonVariant::GhostMuted)
            .help(format!("Delete the {} rule", rule.place()))
            .on_press(move |app: &mut App| app.delete_rule(i))
            .build(k)
            .key(format!("delete-rule:{i}"));
        let open = row()
            .grow(1.0)
            .min_w(0.0)
            .gap(10.0)
            .center_y()
            .py(10.0)
            .role("button")
            .label(format!("Change the {} rule: {words}", rule.place()))
            .key(format!("rule:{i}"))
            .on_press(move |app: &mut App| app.change_rule(i))
            .child(icon(if rule.trash { &super::TRASH } else { &glyphs::FOLDER }, 16.0).color(k.c.icon_base))
            .child(
                row()
                    .w(140.0)
                    .min_w(140.0)
                    .child(text(rule.place().to_owned()).font(k.ty.ui_medium).color(k.c.text_base).shrink().truncate()),
            )
            .child(muted(k, words).truncate().shrink().min_w(0.0))
            .child_if(names.map(|names| row().grow(1.0).justify_end().child(small(k, names))));
        let line = row().w_full().px(12.0).gap(8.0).center_y().hover_fill(k.c.hover).child(open).child(remove);
        list = list.child_if((i > 0).then(|| divider(k))).child(line);
    }
    let add = Button::new("Add a rule…")
        .icon(&glyphs::PLUS)
        .shortcut(Command::NewRule.keys())
        .on_press(|app: &mut App| app.new_rule(None))
        .build(k)
        .key("add-rule");
    let ignore = TextInput::new(&page.ignore)
        .label("Never touch")
        .placeholder("*.tmp, Work in progress")
        .on_edit(|app: &mut App| &mut app.rules.ignore)
        .on_submit(|app: &mut App, _| app.save_ignore())
        .on_blur(|app: &mut App, _| app.save_ignore())
        .build(k)
        .key("ignore")
        .w_full();
    let error = page.error.as_ref().map(|error| {
        let callout = Callout::danger().title(error.clone());
        callout.on_close(|app: &mut App| app.rules.error = None).build(k).key("rules-error").w_full()
    });
    scrolling(
        sheet("rules-page").child(muted(k, about).wrap()).child_if(error).child(list).child(row().child(add)).child(
            col()
                .w_full()
                .gap(6.0)
                .mt(8.0)
                .child(text("Never touch").font(k.ty.ui_medium).color(k.c.text_base))
                .child(ignore)
                .child(small(k, "Files and folders to leave alone, with commas between them. * stands for anything.")),
        ),
    )
}

fn when(record: &Record) -> String {
    let then = record.created_at.to_zoned(TimeZone::system());
    let now = Zoned::now();
    let day = if then.date() == now.date() {
        "Today".to_owned()
    } else if now.yesterday().is_ok_and(|yesterday| yesterday.date() == then.date()) {
        "Yesterday".to_owned()
    } else if then.year() == now.year() {
        then.strftime("%-d %b").to_string()
    } else {
        then.strftime("%-d %b %Y").to_string()
    };
    format!("{day}, {}", then.strftime("%H:%M"))
}

/// Why there is nothing to undo.
fn what_became(past: &Past) -> &'static str {
    let any = |place: Place| past.files.iter().any(|file| file.place == place);
    let one = past.files.len() == 1;
    match past.record.status {
        _ if past.record.undone_by.is_some() => "Undone",
        Status::RolledBack => "Put back",
        Status::NeedsAttention => "Interrupted",
        _ if any(Place::MovedOn) => "Moved again later",
        _ if any(Place::PutBack) => "Undone",
        _ if !any(Place::Moved) => "",
        // Sorta only looks for files that it can sort again.
        _ if past.files.iter().any(|file| file.place == Place::Moved && file.path.is_some()) => {
            if one {
                "You moved this"
            } else {
                "You moved these"
            }
        }
        _ => {
            if one {
                "You moved or deleted this"
            } else {
                "You moved or deleted these"
            }
        }
    }
}

pub fn history(app: &App, k: &Kit) -> El {
    let Some(past) = &app.history else { return col() };
    if past.is_empty() {
        return centered(k, &glyphs::CLOCK, "Nothing yet", "Everything Sorta does is listed here, so you can undo it.");
    }
    let busy = app.is_applying();
    let mut list = col().w_full();
    for (i, past) in past.iter().enumerate() {
        let record = &past.record;
        let side = if past.can_undo() {
            let id = record.id.clone();
            let undo = Button::new("Undo").disabled(busy).on_press(move |app: &mut App| app.undo(&id));
            undo.build(k).key(format!("undo:{}", record.id))
        } else {
            let again = past.can_sort().then(|| {
                let id = record.id.clone();
                let again = Button::new("Sort again").on_press(move |app: &mut App| app.sort_again(&id, None));
                again.disabled(busy).build(k).key(format!("sort-again:{}", record.id))
            });
            row().gap(12.0).center_y().child(small(k, what_became(past))).child_if(again)
        };
        let folder = file_name(&record.root).to_owned();
        let line = row()
            .w_full()
            .py(10.0)
            .gap(12.0)
            .center_y()
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(label(k, format!("{} in {folder}", record.summary())).truncate())
                    .child(small(k, when(record))),
            )
            .child(side);
        list = list.child_if((i > 0).then(|| divider(k))).child(line);
    }
    let note = app.history_note.as_ref().map(|note| {
        let callout = Callout::neutral().title(note.clone());
        callout.on_close(|app: &mut App| app.history_note = None).build(k).key("history-note").w_full()
    });
    scrolling(sheet("history-page").child_if(note).child(list))
}

fn setting(k: &Kit, title: &str, detail: &str, control: El) -> El {
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_base))
        .child(small(k, detail).wrap());
    row().w_full().gap(24.0).center_y().child(words).child(control)
}

const WATCHING: &str = if cfg!(target_os = "macos") {
    "So folders you watch are sorted. Sorta stays in the menu bar after you close its window."
} else {
    "So folders you watch are sorted. Sorta stays in the system tray after you close its window."
};

const UPDATING: &str = "New versions download by themselves. Sorta switches to them the next time it starts.";

fn shortcuts(k: &Kit) -> El {
    let title = text("Keyboard shortcuts").font(k.ty.ui_medium).color(k.c.text_base);
    let lines = Command::ALL.map(|command| {
        row()
            .w_full()
            .gap(24.0)
            .center_y()
            .child(row().grow(1.0).child(small(k, command.name())))
            .child(small(k, command.label()))
    });
    col().key("shortcuts").w_full().gap(8.0).child(title).children(lines)
}

/// A switch for each folder, which the menu bar has no room for.
fn watching(app: &App, k: &Kit) -> El {
    let watched = app.settings.watched();
    let words = col()
        .w_full()
        .gap(2.0)
        .child(text("Watch for new files").font(k.ty.ui_medium).color(k.c.text_base))
        .child(small(k, "Files that arrive in these folders are sorted by your rules.").wrap());
    let folders = app.settings.folders.iter().map(|folder| {
        let (on, path) = (watched.contains(&folder.path), folder.path.clone());
        let name = file_name(&path.to_string_lossy()).to_owned();
        let switch = Checkbox::new(on)
            .label(name)
            .on_toggle(move |app: &mut App| app.set_automatic(&path, !on))
            .build(k)
            .key(format!("watch:{}", folder.path.display()));
        row().w_full().child(switch)
    });
    col().w_full().gap(10.0).child(words).children(folders)
}

pub fn settings(app: &App, k: &Kit) -> El {
    let on = app.open_at_login == Some(true);
    let login = Checkbox::new(on)
        .label("Open at login")
        .hide_label()
        .on_toggle(move |app: &mut App| app.set_open_at_login(!on))
        .build(k)
        .key("open-at-login");
    let install = Button::new(if app.settings.command.is_some() { "Install again" } else { "Install" })
        .on_press(|app: &mut App| app.install_command())
        .build(k)
        .key("install-command");
    let ready = app.agents.ready;
    let skill = Button::new(if ready { "Remove" } else { "Add" })
        .disabled(app.changing_skill)
        .on_press(move |app: &mut App| if ready { app.remove_skill() } else { app.add_skill() })
        .build(k)
        .key("skill");
    let automatic = !app.settings.no_updates;
    let updates = Checkbox::new(automatic)
        .label("Update automatically")
        .hide_label()
        .on_toggle(move |app: &mut App| app.set_updates(!automatic))
        .build(k)
        .key("update-automatically");
    let check = if app.updates.is_ready() {
        Button::new("Restart to update").on_press(|app: &mut App| app.restart_to_update())
    } else {
        Button::new("Check now").disabled(app.updates.is_busy()).on_press(|app: &mut App| app.check_for_updates())
    };
    let about_skill = format!("Teaches {} to tidy with Sorta when you ask.", app.agents.list());
    let note = app.settings_note.as_ref().map(|note| {
        let callout = Callout::neutral().title(note.clone());
        callout.on_close(|app: &mut App| app.settings_note = None).build(k).key("settings-note").w_full()
    });
    scrolling(
        sheet("settings-page")
            .child_if(note)
            .child_if((!app.settings.folders.is_empty()).then(|| watching(app, k)))
            .child_if((!app.settings.folders.is_empty()).then(|| divider(k)))
            .child(setting(k, "Open at login", WATCHING, login))
            .child(divider(k))
            .child(setting(k, "The sorta command", "Do the same things from a terminal or a script.", install))
            .child(divider(k))
            .child(setting(k, "Skill for AI agents", &about_skill, skill))
            .child(divider(k))
            .child(setting(k, "Update automatically", UPDATING, updates))
            .child(divider(k))
            .child(setting(
                k,
                &format!("Sorta {}", env!("CARGO_PKG_VERSION")),
                &app.updates.describe(),
                check.build(k).key("check-for-updates"),
            ))
            .child(divider(k))
            .child(shortcuts(k)),
    )
}
