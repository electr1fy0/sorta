use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use rune::{Cursor, El, FileDialogOptions, ScrollSpec, Tx, col, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, Checkbox, IconButton, IconButtonVariant, Kit, Placement, Select, SelectOption, SortableItem,
    SortableList, Switch, TextInput, glyphs, watch_scroll_viewport,
};
use sorta_core::Verdict;
use sorta_core::config::{Config, Rule};

use super::sidebar::pick_folder;
use super::{ChildIf, divider, heading, muted, rule as editor, small};
use crate::right_click;
use crate::rows::file_name;
use crate::rule::{also_words, exact_words, files_in_list, names_like, place_of, title_of, verdict_words};
use crate::settings::SavedFolder;
use crate::shortcuts::Command;
use crate::state::{App, Step};

/// A page that scrolls, with a comfortable line length.
pub fn sheet(key: &str) -> El {
    col().key(key.to_owned()).w_full().max_w(720.0).px(24.0).py(20.0).gap(16.0)
}

pub fn scrolling(content: El) -> El {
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
        .child(text("Which folder needs sorting?").font(heading(k)).color(k.c.text_base).role("heading").mt(6.0))
        .child(muted(k, "Pick one on the left, or drop one here."))
        .child(muted(k, "You see every change first. Nothing moves until you say so, and you can undo it."))
        .child(choose.mt(12.0))
}

/// Which folder the rules on the page are for.
fn rules_picker(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let option = |folder: &SavedFolder| {
        let path = folder.path.to_string_lossy();
        SelectOption::new(path.clone(), file_name(&path).to_owned())
    };
    let options: Vec<_> = app.settings.folders.iter().map(option).collect();
    let shown = app.rules.root.as_ref().map(|root| root.to_string_lossy()).unwrap_or_default();
    let picker = Select::options("rules-for", options)
        .label("Rules for")
        .placement(Placement::BottomStart)
        .current_label(Some(file_name(&shown).to_owned()))
        .current(Some(&shown))
        .open_state(&app.rules.picker, |app: &mut App| &mut app.rules.picker)
        .on_choose(|app: &mut App, id, _| app.open_rules(Some(id.into())))
        .build(k, layer);
    row().gap(4.0).center_y().child(muted(k, "Rules for")).child(picker)
}

fn rule_line(k: &Kit, i: usize, rule: &Rule, verdict: Option<&Verdict>, handle: Option<El>) -> El {
    // The name doesn't say where the files go.
    let to = rule.name.as_ref().map(|_| format!(", to {}", place_of(rule))).unwrap_or_default();
    let words = verdict.map_or_else(|| files_in_list(rule) + &to, verdict_words);
    let takes = verdict == Some(&Verdict::Takes);
    let names = match names_like(rule) {
        _ if verdict.is_some() => None,
        Some(name) => Some(format!("Named like {name}")),
        None => rule.names.clean.then(|| "Names cleaned up".to_owned()),
    };
    let also = if verdict.is_none() { also_words(rule) } else { Vec::new() };
    let names: Vec<String> = names.into_iter().chain(also).collect();
    let names = (!names.is_empty()).then(|| names.join(" · "));
    let remove = IconButton::new(&glyphs::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .help(format!("Delete the {} rule", title_of(rule)))
        .on_press(move |app: &mut App| app.delete_rule(i))
        .build(k)
        .key(format!("delete-rule:{i}"));
    // The kit draws a switch that is off almost like the page.
    let mut switches = k.clone();
    switches.c.layer_04 = k.c.text_muted.alpha(0.4);
    let on = !rule.off;
    let switch = Switch::new(on)
        .label(format!("Use the {} rule", title_of(rule)))
        .hide_label()
        .on_toggle(move |app: &mut App| app.switch_rule(i, !on))
        .build(&switches)
        .key(format!("switch-rule:{i}"));
    let open = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .center_y()
        .py(10.0)
        .role("button")
        .label(format!("Change the {} rule{}: {words}", title_of(rule), if rule.off { ", which is off" } else { "" }))
        .key(format!("rule:{i}"))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.change_rule(i);
            tx.focus("rule-search", false);
        })
        .child(icon(if rule.trash { &super::TRASH } else { &glyphs::FOLDER }, 16.0).color(k.c.icon_base))
        .child(
            row()
                .w(140.0)
                .min_w(140.0)
                .child(text(title_of(rule)).font(k.ty.ui_medium).color(k.c.text_base).shrink().truncate()),
        )
        .child(
            muted(k, words)
                .color(if takes { k.c.text_base } else { k.c.text_muted })
                .truncate()
                .shrink()
                .min_w(0.0)
                .key("words")
                .help(exact_words(rule)),
        )
        .child_if(names.map(|names| row().grow(1.0).justify_end().pr(8.0).child(small(k, names))));
    // What stands out is the rule that takes the file.
    let quiet = rule.off || verdict.is_some_and(|verdict| *verdict != Verdict::Takes);
    let open = if quiet { open.opacity(0.55) } else { open };
    let line = row().w_full().pl(if handle.is_some() { 4.0 } else { 12.0 }).pr(12.0).gap(4.0).center_y();
    let line = if takes { line.fill(k.c.text_accent.alpha(0.14)) } else { line.hover_fill(k.c.hover) };
    let line = line.child_if(handle).child(open).child(switch).child(remove);
    col().w_full().child_if((i > 0).then(|| divider(k).key("divider"))).child(line.key("line"))
}

/// The key of the list of rules, for dragging.
pub const RULES: &str = "rules-list";

/// Names each rule, so that it stays the same one when it gets another place. A `/` would mean something
/// in a key, so this isn't the text itself.
pub fn rule_ids(rules: &[Rule]) -> Vec<String> {
    let mut seen = HashMap::new();
    let ids = rules.iter().map(|rule| {
        let mut hasher = DefaultHasher::new();
        (rule.title(), rule.place(), exact_words(rule)).hash(&mut hasher);
        let id = hasher.finish();
        let count: &mut usize = seen.entry(id).or_default();
        *count += 1;
        format!("{id:x}-{count}")
    });
    ids.collect()
}

fn rule_list(app: &App, k: &Kit, config: &Config) -> El {
    let ids = rule_ids(&config.rules);
    let trial = app.rules.trial.as_ref();
    let verdict = |i: usize| trial.and_then(|trial| trial.verdicts.get(i));
    let movable = if config.movable() > 1 { config.movable() } else { 0 };
    let (sorted, fixed) = config.rules.split_at(movable);
    let items = sorted.iter().enumerate().map(|(i, rule)| {
        let (kit, own, verdict) = (k.clone(), rule.clone(), verdict(i).cloned());
        SortableItem::with_handle(ids[i].clone(), title_of(rule), move |handle| {
            let keys =
                if cfg!(target_os = "macos") { "\u{2325}\u{2191} and \u{2325}\u{2193}" } else { "Alt+Up and Alt+Down" };
            let grip = row()
                .w(24.0)
                .h(28.0)
                .center_y()
                .justify_center()
                .radius(kit.radius.sm)
                .cursor(Cursor::Grab)
                .label(format!("Move the {} rule", title_of(&own)))
                .help(format!("Drag to move, or use {keys}"))
                .child(icon(&super::GRIP, 16.0).color(kit.c.icon_muted));
            rule_line(&kit, i, &own, verdict.as_ref(), Some(handle.bind(grip)))
        })
    });
    let list = SortableList::new(RULES)
        .label("Rules, the one that wins first")
        .gap(0.0)
        .scroll_viewport_key(PAGE)
        .clamp_drag_to_viewport(true)
        .state(&app.rules.sorting, |app: &mut App| &mut app.rules.sorting)
        .on_move_tx(|app: &mut App, moved, tx| {
            app.move_rule(moved.from_index, moved.to_index);
            tx.instant();
        })
        .items(items)
        .build(k);
    let fixed = fixed.iter().enumerate().map(|(i, rule)| {
        // In line with the ones that have a handle.
        let space = (movable > 0).then(|| row().w(24.0));
        rule_line(k, movable + i, rule, verdict(movable + i), space)
    });
    let list = (movable > 0).then_some(list);
    col().w_full().radius(k.radius.lg).border(1.0, k.c.border_base).child_if(list).children(fixed)
}

/// The key of what scrolls on the page with rules.
const PAGE: &str = "rules-scroll";

pub fn rules(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let page = &app.rules;
    if page.root.is_none() {
        let add = Button::new("Add folder…").on_press(pick_folder).build(k).key("add-first-folder");
        let sheet = sheet("rules-page").child(muted(k, "Every folder has its own rules. Add a folder first.").wrap());
        return scrolling(sheet.child(row().child(add)));
    }
    let sheet = sheet("rules-page").child(rules_picker(app, k, layer));
    let name = app.rules_owner();
    let about = format!("Only {name} goes by these rules. When two fit a file, the top one wins.");
    let add = Button::new("Add a rule…")
        .icon(&glyphs::PLUS)
        .shortcut(Command::NewRule.keys())
        .on_press(|app: &mut App, tx: &mut Tx| {
            app.new_rule(None);
            tx.focus("rule-search", false);
        })
        .build(k)
        .key("add-rule");
    let templates = Button::new("Templates…")
        .variant(ButtonVariant::Outline)
        .help("Pick from the rules that you keep for any folder")
        .on_press(|app: &mut App| app.open_templates())
        .build(k)
        .key("open-templates");
    let again = Button::new("Start over")
        .variant(ButtonVariant::GhostMuted)
        .help("Go back to the rules that Sorta comes with")
        .on_press(|app: &mut App| app.start_over())
        .build(k)
        .key("start-over");
    let ignore = TextInput::new(&page.ignore)
        .label("Never touch")
        .placeholder("*.tmp, Work in progress")
        .on_edit(|app: &mut App| &mut app.rules.ignore)
        .on_submit(|app: &mut App, _| app.save_ignore())
        .on_blur(|app: &mut App, _| app.save_ignore())
        .build(k)
        .key("ignore")
        .w_full();
    let trial = page.trial.as_ref().zip(page.document.as_ref());
    let trial = trial.map(|(trial, document)| editor::trial(app, k, trial, &document.config));
    let list = page.document.as_ref().map(|document| rule_list(app, k, &document.config));
    let content = sheet
        .child(muted(k, about).wrap())
        .child_if(trial)
        .child_if(list)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(add)
                .child(templates)
                .child(editor::try_button(k))
                .children(file_buttons(k))
                .child(row().grow(1.0))
                .child(again),
        )
        .child_if(page.document.as_ref().and_then(|document| not_allowed(app, k, &document.config)))
        .child(
            col()
                .w_full()
                .gap(6.0)
                .mt(8.0)
                .child(text("Never touch").font(k.ty.ui_medium).color(k.c.text_base))
                .child(ignore)
                .child(small(k, "Files and folders to leave alone, with commas between them. * stands for anything.")),
        );
    watch_scroll_viewport(scrolling(content).key(PAGE), RULES)
}

/// The commands of these rules that haven't been allowed on this computer, each with the button that does.
fn not_allowed(app: &App, k: &Kit, config: &Config) -> Option<El> {
    let waiting: Vec<_> = config.commands().into_iter().filter(|command| !app.sorta.command_allowed(command)).collect();
    if waiting.is_empty() {
        return None;
    }
    let title = text("Commands that don't run yet").font(k.ty.ui_medium).color(k.c.text_base).role("heading");
    let lead = "They came with these rules. Allow one only if you know what it does, because it can change or \
                delete any of your files.";
    let lines = waiting.into_iter().enumerate().map(|(n, command)| {
        let shown = command.to_owned();
        let allow = Button::new("Allow")
            .variant(ButtonVariant::Outline)
            .on_press(move |app: &mut App| app.allow_command(&shown))
            .build(k)
            .key(format!("allow-command:{n}"));
        let command = text(visible(command)).font(k.ty.mono).color(k.c.text_base).wrap();
        row().w_full().gap(12.0).center_y().child(command.grow(1.0).min_w(0.0)).child(allow)
    });
    let lines: Vec<El> = lines.collect();
    Some(col().w_full().gap(8.0).mt(8.0).child(title).child(small(k, lead).wrap()).children(lines))
}

/// Shows every character of a command, so that none can hide a part of it on the screen.
fn visible(command: &str) -> String {
    let hidden = |c: char| {
        c.is_control() && c != '\n'
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    command.chars().map(|c| if hidden(c) { c.escape_default().to_string() } else { c.to_string() }).collect()
}

fn file_buttons(k: &Kit) -> [El; 2] {
    let button = |name: &str, key: &str, act: fn(&mut App, &mut Tx)| {
        Button::new(name.to_owned()).variant(ButtonVariant::GhostMuted).on_press(act).build(k).key(key.to_owned())
    };
    [button("Import…", "import-rules", pick_import), button("Export…", "export-rules", pick_export)]
}

fn pick_import(_: &mut App, tx: &mut Tx) {
    let options = FileDialogOptions { title: "Choose a rules file".into(), ..Default::default() };
    tx.open_file(options, |app: &mut App, answer, _| match answer {
        Ok(Some(path)) => app.import_rules(&path),
        Ok(None) => {}
        Err(e) => app.notice = Some(format!("Couldn't open the file picker: {e}")),
    });
}

fn pick_export(_: &mut App, tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Save the rules".into(),
        file_name: Some("sorta-rules.yaml".into()),
        ..Default::default()
    };
    tx.save_file(options, |app: &mut App, answer, _| match answer {
        Ok(Some(path)) => app.export_rules(&path),
        Ok(None) => {}
        Err(e) => app.notice = Some(format!("Couldn't open the file picker: {e}")),
    });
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

const RIGHT_CLICK: &str = "Right-click a folder and choose Sort with Sorta. Nothing moves before you press Move.";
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

/// Which folder takes dropped files that come from elsewhere. Windows lets nobody drop files on its icons.
fn dropping(app: &App, k: &Kit, layer: &mut Vec<El>) -> Option<El> {
    let inbox = app.settings.inbox().filter(|_| cfg!(not(windows)) && app.settings.folders.len() > 1)?;
    let options: Vec<_> = app.settings.folders.iter().map(|folder| folder.path.to_string_lossy()).collect();
    let options: Vec<_> =
        options.iter().map(|path| SelectOption::new(path.clone(), file_name(path).to_owned())).collect();
    let shown = inbox.to_string_lossy();
    let picker = Select::options("inbox", options)
        .label("Folder for dropped files")
        .placement(Placement::BottomEnd)
        .current_label(Some(file_name(&shown).to_owned()))
        .current(Some(&shown))
        .open_state(&app.inbox_picker, |app: &mut App| &mut app.inbox_picker)
        .on_choose(|app: &mut App, id, _| app.set_inbox(id.into()))
        .build(k, layer);
    let detail = if cfg!(target_os = "macos") {
        "Drop files on the menu bar icon to sort them. This folder gets the ones from outside your folders."
    } else {
        "Drop files on Today's Files to sort them. This folder gets the ones from outside your folders."
    };
    Some(setting(k, "Dropped files", detail, picker))
}

/// The choices for how long a new file stays put, in seconds.
const WAITS: [(u64, &str); 5] =
    [(0, "No wait"), (60, "1 minute"), (5 * 60, "5 minutes"), (15 * 60, "15 minutes"), (60 * 60, "1 hour")];

fn waiting(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let chosen = app.settings.wait;
    let options: Vec<_> =
        WAITS.iter().map(|(seconds, name)| SelectOption::new(seconds.to_string(), (*name).to_owned())).collect();
    // The settings file may hold a time of its own.
    let label = WAITS.iter().find(|(seconds, _)| *seconds == chosen);
    let label = label.map_or_else(|| format!("{chosen} seconds"), |(_, name)| (*name).to_owned());
    let shown = chosen.to_string();
    let picker = Select::options("wait", options)
        .label("Wait before sorting")
        .placement(Placement::BottomEnd)
        .current_label(Some(label))
        .current(Some(&shown))
        .open_state(&app.wait_picker, |app: &mut App| &mut app.wait_picker)
        .on_choose(|app: &mut App, id, _| {
            if let Ok(seconds) = id.parse() {
                app.set_wait(seconds);
            }
        })
        .build(k, layer);
    let detail = "A new file stays put this long first, so it doesn't leave while you are using it.";
    setting(k, "Wait before sorting", detail, picker.key("wait"))
}

pub fn settings(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let waiting = (!app.settings.folders.is_empty()).then(|| waiting(app, k, layer));
    let dropping = dropping(app, k, layer).map(|line| col().w_full().gap(20.0).child(line).child(divider(k)));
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
    let shown = !app.settings.no_right_click;
    let right_click = Checkbox::new(shown)
        .label("Right-click menu")
        .hide_label()
        .on_toggle(move |app: &mut App| app.set_right_click(!shown))
        .build(k)
        .key("right-click");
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
    let again =
        Button::new("Run again").on_press(|app: &mut App| app.set_step(Step::Hello)).build(k).key("setup-again");
    let about_skill = format!("Teaches {} to sort files with Sorta when you ask.", app.agents.list());
    scrolling(
        sheet("settings-page")
            .child_if((!app.settings.folders.is_empty()).then(|| watching(app, k)))
            .child_if(waiting)
            .child_if((!app.settings.folders.is_empty()).then(|| divider(k)))
            .child_if(dropping)
            .child(setting(k, "Open at login", WATCHING, login))
            .child(divider(k))
            .child_if(right_click::is_offered().then(|| setting(k, "Right-click menu", RIGHT_CLICK, right_click)))
            .child_if(right_click::is_offered().then(|| divider(k)))
            .child(setting(k, "The sorta command", "Do the same things from a terminal or a script.", install))
            .child(divider(k))
            .child(setting(k, "Skill for AI agents", &about_skill, skill))
            .child(divider(k))
            .child(setting(
                k,
                "Setup",
                "See the first steps again. Your folders, rules and history stay as they are.",
                again,
            ))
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
