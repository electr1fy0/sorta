use sorta_core::i18n::{Lang, tr};
use sorta_core::t;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use rune::{Color, Cursor, El, Icon, ScrollSpec, ShortcutError, Tx, col, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, Kit, Menu, MenuItem, Placement, Progress, SegmentedControl,
    Select, SelectOption, ShortcutRecorder, SortableItem, SortableList, Switch, glyphs, watch_scroll_viewport,
};
use sorta_core::config::{Config, Rule};

use super::never;
use super::sidebar::pick_folder;
use super::{ChildIf, accent, divider, drawings, heading, label, muted, objects, small, templates};
use crate::app_icon;
use crate::global;
use crate::right_click;
use crate::rows::file_name;
use crate::rule::{also_words, exact_words, files_in_list, names_like, place_of, title_of};
use crate::settings::{SavedFolder, Theme};
use crate::settings_window::Section;
use crate::shortcuts::Command;
use crate::state::{App, Page, Step};

/// A page that scrolls, with a comfortable line length.
pub fn sheet(key: &str) -> El {
    col().key(key.to_owned()).w_full().max_w(720.0).px(24.0).py(20.0).gap(16.0)
}

pub fn scrolling(content: El) -> El {
    col().w_full().scroll(ScrollSpec { stick_bottom: false }).child(content)
}

pub fn welcome(k: &Kit) -> El {
    let choose = Button::new(t!("Choose a folder…"))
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
        .child(drawings::open_folder(108.0))
        .child(text(t!("Which folder needs sorting?")).font(heading(k)).color(k.c.text_base).role("heading").mt(6.0))
        .child(muted(k, t!("Pick one on the left, or drop one here.")).wrap().max_w(420.0).align(rune::Align::Center))
        .child(
            muted(k, t!("You see every change first. Nothing moves until you say so, and you can undo it."))
                .wrap()
                .max_w(420.0)
                .align(rune::Align::Center),
        )
        .child(choose.mt(12.0))
}

/// A long name keeps its start and its end, for a button that can't cut it off itself.
fn cut_middle(name: &str, most: usize) -> String {
    let count = name.chars().count();
    if count <= most {
        return name.to_owned();
    }
    let (start, end) = (most / 2, most - most / 2 - 1);
    let start: String = name.chars().take(start).collect();
    let end: String = name.chars().skip(count - end).collect();
    format!("{}\u{2026}{}", start.trim_end(), end.trim_start())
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
        .label(t!("Rules for"))
        .placement(Placement::BottomStart)
        .current_label(Some(cut_middle(file_name(&shown), 28)))
        .current(Some(&shown))
        .open_state(&app.rules.picker, |app: &mut App| &mut app.rules.picker)
        .on_choose(|app: &mut App, id, _| app.open_rules(Some(id.into())))
        .build(k, layer);
    row().gap(4.0).center_y().child(muted(k, t!("Rules for"))).child(picker)
}

static BACK: Icon = Icon {
    name: "sorta-back",
    view: 16.0,
    body: r#"<path d="M13 8H3M7.5 3.5L3 8L7.5 12.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Back to where the rules were opened from.
pub fn back_button(app: &App, k: &Kit) -> Option<El> {
    let name = match app.behind_rules()? {
        Page::All => t!("All folders"),
        Page::History => t!("History"),
        Page::Settings => t!("Settings"),
        _ => app.rules_owner(),
    };
    let words = t!("Back to {name}", name = name);
    let button = IconButton::new(&BACK)
        .variant(IconButtonVariant::GhostMuted)
        .help(words)
        .shortcut(Command::Back.keys())
        .on_press(|app: &mut App| app.leave_rules());
    Some(button.build(k).key("rules-back"))
}

/// The title of the rules: the folder, which leads to its files, and then this page.
pub fn rules_trail(app: &App, k: &Kit) -> El {
    let folder = Button::new(cut_middle(app.rules_owner(), 28))
        .variant(ButtonVariant::GhostMuted)
        .on_press(|app: &mut App| {
            app.save_ignore();
            app.open_folder(app.files_folder().to_owned());
        })
        .build(k)
        .key("rules-folder");
    let here = text(t!("Rules")).font(k.ty.ui_medium).color(k.c.text_base);
    let between = icon(&glyphs::CHEVRON_RIGHT, 14.0).color(k.c.icon_muted).a11y_hidden();
    row().key("title").gap(2.0).center_y().child(folder).child(between).child(here.pl(12.0))
}

/// The ending that stands for the kind of files a rule is about. Without one it is a plain page.
pub fn takes(rule: &Rule) -> String {
    let types = rule.words.iter().flatten().filter(|word| word.is_type());
    let endings = types.map(|word| word.text().trim_start_matches('.').to_lowercase());
    // Tables are documents here.
    let endings = endings.map(|ending| match ending.as_str() {
        "xls" | "xlsx" | "csv" | "tsv" | "numbers" | "ods" => "pdf".to_owned(),
        _ => ending,
    });
    // An ending that Sorta knows nothing about doesn't change what the others are.
    let plain = objects::file("");
    let mut known = endings.filter(|ending| !std::ptr::eq(objects::file(ending), plain));
    let Some(first) = known.next() else { return String::new() };
    let kind = objects::file(&first);
    if known.all(|other| std::ptr::eq(objects::file(&other), kind)) { first } else { String::new() }
}

/// What happens to them: the bin or a new name. None is a folder, which a rule with a command has too.
fn does(rule: &Rule) -> Option<&'static Icon> {
    match rule {
        Rule { trash: true, .. } => Some(&objects::BIN),
        Rule { compress: true, .. } => Some(objects::file("zip")),
        _ if rule.leaves() => Some(&super::rule::HOLD),
        Rule { stay: true, .. } => Some(&objects::TAG),
        _ => None,
    }
}

/// Drawings in a square have room around them, and a folder fills its box. These two look the same size.
const DRAWN: f32 = 24.0;
pub const FOLDER: f32 = 22.0;

/// A rule drawn as what it does: the kind of files, an arrow and the result.
pub fn mark(k: &Kit, rule: &Rule) -> El {
    let place = |content: El, width: f32| row().w(width).min_w(width).center_y().justify_center().child(content);
    let result = match does(rule) {
        Some(symbol) => icon(symbol, DRAWN),
        None => drawings::folder(FOLDER, 3, false),
    };
    let drawing = row().w(68.0).min_w(68.0).h(28.0).center_y().a11y_hidden();
    drawing
        .child(place(
            if rule.folders { drawings::folder(FOLDER, 2, false) } else { drawings::file_kind(&takes(rule), DRAWN) },
            26.0,
        ))
        .child(place(icon(&ARROW, 10.0).color(k.c.icon_muted.alpha(0.6)), 12.0))
        .child(place(result, 30.0))
}

pub static ARROW: Icon = Icon {
    name: "sorta-arrow",
    view: 16.0,
    body: r#"<path d="M1.5 8H14M9 3L14 8L9 13" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// A name, and below it what it is about. Rules and templates both read like this.
pub fn two_lines(k: &Kit, title: String, detail: El) -> El {
    let title = text(title).font(k.ty.ui_medium).color(k.c.text_base).truncate().shrink();
    col().grow(1.0).min_w(0.0).gap(1.0).child(row().child(title)).child(row().child(detail))
}

/// What a rule takes, and what else it does, in one line.
pub fn summary(rule: &Rule, subfolders: bool) -> String {
    // The name doesn't say where the files go.
    let to = rule
        .name
        .as_ref()
        .filter(|_| !rule.stay)
        .map(|_| t!(", to {folder}", folder = place_of(rule)))
        .unwrap_or_default();
    let names = match names_like(rule) {
        Some(name) => Some(t!("Named like {name}", name = name)),
        None => rule.names.clean.then(|| t!("Names cleaned up").to_owned()),
    };
    let also = also_words(&Rule { subfolders: rule.subfolders && subfolders, ..rule.clone() });
    let more: Vec<String> = [files_in_list(rule) + &to].into_iter().chain(names).chain(also).collect();
    more.join(" · ")
}

/// A button that only shows while its line is pointed at or has the keyboard.
pub fn when_near(button: El) -> El {
    row().group_opacity(0.0, 1.0).child(button)
}

/// The templates that a rule can go into, for a menu.
pub fn template_items(
    menu: Menu,
    app: &App,
    key: &str,
    keep: impl Fn(&mut App, Option<usize>) + Clone + 'static,
) -> Menu {
    let new = keep.clone();
    let item = MenuItem::new(t!("New template")).key(format!("{key}-new"));
    let mut menu = menu.item(item.on_select_tx(move |app: &mut App, _| new(app, None)));
    if !app.templates.list.is_empty() {
        menu = menu.separator();
    }
    for (i, template) in app.templates.list.iter().enumerate() {
        let keep = keep.clone();
        let item = MenuItem::new(t!("Add to {name}", name = template.title())).key(format!("{key}-{i}"));
        menu = menu.item(item.on_select_tx(move |app: &mut App, _| keep(app, Some(i))));
    }
    menu
}

/// Puts a rule of the folder into the templates.
fn keep_button(app: &App, k: &Kit, i: usize, rule: &Rule, layer: &mut Vec<El>) -> El {
    let button = IconButton::new(&KEEP)
        .variant(IconButtonVariant::GhostMuted)
        .help(t!("Keep the {rule} rule as a template", rule = title_of(rule)))
        .on_press(move |app: &mut App| app.templates.keep = (app.templates.keep != Some(i)).then_some(i))
        .build(k)
        .key(format!("keep-rule:{i}-trigger"));
    if app.templates.keep != Some(i) {
        return when_near(button);
    }
    let menu = Menu::new(format!("keep-rule:{i}"))
        .label(t!("Keep as a template"))
        .placement(Placement::BottomEnd)
        .open(true)
        .on_close(|app: &mut App| app.templates.keep = None);
    template_items(menu, app, "keep-into", move |app, into| {
        app.templates.keep = None;
        app.keep_folder_rule(i, into);
    })
    .build_overlay(k, layer);
    row().child(button)
}

static KEEP: Icon = Icon {
    name: "sorta-keep",
    view: 16.0,
    body: r#"<path d="M4 2.5H12V13.5L8 10.5L4 13.5V2.5Z" stroke="currentColor" stroke-linejoin="round"/>"#,
};

/// `subfolders` says whether a rule that looks into folders inside says so. It doesn't when they all do.
fn rule_line(
    k: &Kit,
    i: usize,
    rule: &Rule,
    handle: Option<El>,
    keep: El,
    (subfolders, refused): (bool, Option<String>),
) -> El {
    let words = summary(rule, subfolders);
    // A rule from before, or from a file, says on its line why it does nothing.
    let words = refused.unwrap_or(words);
    let remove = IconButton::new(&glyphs::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .help(t!("Delete the {rule} rule", rule = title_of(rule)))
        .on_press(move |app: &mut App| app.delete_rule(i))
        .build(k)
        .key(format!("delete-rule:{i}"));
    // The kit draws a switch that is off almost like the page.
    let mut switches = k.clone();
    switches.c.layer_04 = k.c.text_muted.alpha(0.4);
    let on = !rule.off;
    let switch = Switch::new(on)
        .label(t!("Use the {rule} rule", rule = title_of(rule)))
        .hide_label()
        .on_toggle(move |app: &mut App| app.switch_rule(i, !on))
        .build(&switches)
        .key(format!("switch-rule:{i}"));
    let detail = small(k, words.clone())
        .color(k.c.text_muted)
        .truncate()
        .shrink()
        .min_w(0.0)
        .key("words")
        .help(exact_words(rule));
    let open = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .center_y()
        .py(9.0)
        .role("button")
        .focusable(true)
        .label(match rule.off {
            true => t!("Change the {rule} rule, which is off: {words}", rule = title_of(rule), words = words),
            false => t!("Change the {rule} rule: {words}", rule = title_of(rule), words = words),
        })
        .key(format!("rule:{i}"))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.change_rule(i);
            tx.focus("rule-search", false);
        })
        .child(mark(k, rule))
        .child(two_lines(k, title_of(rule), detail));
    let open = if rule.off { open.opacity(0.55) } else { open };
    let line = row().w_full().pl(if handle.is_some() { 4.0 } else { 12.0 }).pr(12.0).gap(6.0).center_y();
    let line = line
        .hover_fill(k.c.hover)
        .hover_group()
        .child_if(handle)
        .child(open)
        .child(keep)
        .child(when_near(remove))
        .child(switch);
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

/// Whether every rule looks into folders inside, which is then said once and not on each line.
fn all_look_inside(config: &Config) -> bool {
    config.rules.len() > 1 && config.rules.iter().all(|rule| rule.subfolders)
}

fn rule_list(app: &App, k: &Kit, config: &Config, layer: &mut Vec<El>) -> El {
    let each = !all_look_inside(config);
    let ids = rule_ids(&config.rules);
    let root = app.rules.root.clone();
    let movable = if config.movable() > 1 { config.movable() } else { 0 };
    let (sorted, fixed) = config.rules.split_at(movable);
    // Made up front, because a list draws its lines later, when the menu can't be put on the page any more.
    let mut keeps: Vec<Option<El>> =
        config.rules.iter().enumerate().map(|(i, rule)| Some(keep_button(app, k, i, rule, layer))).collect();
    let items = sorted.iter().enumerate().map(|(i, rule)| {
        let (kit, own) = (k.clone(), rule.clone());
        let keep = keeps.get_mut(i).and_then(Option::take).unwrap_or_else(row);
        let refused = sorta_core::refused_rule(root.as_deref(), rule);
        SortableItem::with_handle(ids[i].clone(), title_of(rule), move |handle| {
            let keys = if cfg!(target_os = "macos") {
                t!("\u{2325}\u{2191} and \u{2325}\u{2193}")
            } else {
                t!("Alt+Up and Alt+Down")
            };
            let grip = row()
                .w(24.0)
                .h(28.0)
                .center_y()
                .justify_center()
                .radius(kit.radius.sm)
                .cursor(Cursor::Grab)
                .label(t!("Move the {rule} rule", rule = title_of(&own)))
                .help(t!("Drag to move, or use {keys}", keys = keys))
                .child(icon(&super::GRIP, 16.0).color(kit.c.icon_muted));
            rule_line(&kit, i, &own, Some(handle.bind(grip)), keep, (each, refused.clone()))
        })
    });
    let list = SortableList::new(RULES)
        .label(t!("Rules, the one that wins first"))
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
        rule_line(
            k,
            movable + i,
            rule,
            space,
            keeps.get_mut(movable + i).and_then(Option::take).unwrap_or_else(row),
            (each, sorta_core::refused_rule(app.rules.root.as_deref(), rule)),
        )
    });
    let list = (movable > 0).then_some(list);
    col().w_full().radius(k.radius.lg).border(1.0, k.c.border_base).child_if(list).children(fixed)
}

/// The key of what scrolls on the page with rules.
const PAGE: &str = "rules-scroll";

/// The things that are rarely done.
fn more_button(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let button = IconButton::new(&super::MORE)
        .variant(IconButtonVariant::GhostMuted)
        .help(t!("More"))
        .on_press(|app: &mut App| app.rules.more = !app.rules.more)
        .build(k)
        .key("rules-more-trigger");
    if app.rules.more {
        let item = |name: &str, key: &str, act: fn(&mut App, &mut Tx)| {
            MenuItem::new(name.to_owned()).key(key.to_owned()).on_select_tx(move |app: &mut App, tx| {
                app.rules.more = false;
                act(app, tx);
            })
        };
        let mut menu = Menu::new("rules-more")
            .label(t!("More"))
            .placement(Placement::BottomEnd)
            .open(true)
            .on_close(|app: &mut App| app.rules.more = false);
        // Without rules there is nothing to make one of.
        if app.rules.document.as_ref().is_some_and(|document| !document.config.rules.is_empty()) {
            menu = menu.item(item(t!("Save these rules as a template\u{2026}"), "save-folder-template", |app, tx| {
                app.name_folder_template();
                tx.focus("template-new-name", true);
            }));
        }
        if app.rules.document.as_ref().is_some_and(|document| !document.config.ignore.is_empty()) {
            menu = menu.item(item(t!("Copy Never touch list"), "copy-ignore", |app, tx| {
                if let Some(document) = &app.rules.document {
                    tx.copy(document.config.ignore.join(", "));
                }
            }));
        }
        menu.separator().item(item(t!("Start over"), "start-over", |app, _| app.start_over())).build_overlay(k, layer);
    }
    button
}

/// The rules of a folder, with the templates next to them, or below them in a narrow window.
pub fn rules(app: &App, k: &Kit, width: f32, layer: &mut Vec<El>) -> El {
    let page = &app.rules;
    if page.root.is_none() {
        let add = Button::new(t!("Add folder…")).on_press(pick_folder).build(k).key("add-first-folder");
        let sheet =
            sheet("rules-page").child(muted(k, t!("Every folder has its own rules. Add a folder first.")).wrap());
        return scrolling(sheet.child(row().child(add)));
    }
    let add = Button::new(t!("New rule"))
        .icon(&glyphs::PLUS)
        .variant(ButtonVariant::Contrast)
        .shortcut(Command::NewRule.keys())
        .on_press(|app: &mut App, tx: &mut Tx| {
            app.new_rule();
            tx.focus("rule-search", false);
        })
        .build(k)
        .key("add-rule");
    let head = row()
        .w_full()
        .flex_wrap()
        .gap(8.0)
        .center_y()
        .child(rules_picker(app, k, layer))
        .child(row().grow(1.0))
        .child(row().gap(8.0).center_y().child(more_button(app, k, layer)).child(add));
    let list = page.document.as_ref().map(|document| rule_list(app, k, &document.config, layer));
    let inside = page.document.as_ref().is_some_and(|document| all_look_inside(&document.config));
    let mut about = t!("When two rules fit a file, the top one wins.").to_owned();
    if inside {
        about.push(' ');
        about += t!("All of them look into folders inside too.");
    }
    let content = sheet("rules-page")
        .gap(12.0)
        .child(head)
        .child(never::section(app, k))
        .child(small(k, about).wrap())
        .child_if(list)
        .child_if(page.document.as_ref().and_then(|document| not_allowed(app, k, &document.config)));
    let beside = width >= BESIDE;
    let tint = k.c.text_base.alpha(0.03);
    let templates = templates::panel(app, k, layer);
    if !beside {
        let below = templates.fill(tint).border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_muted);
        let all = col().w_full().child(content).child(below);
        return watch_scroll_viewport(scrolling(all).key(PAGE), RULES);
    }
    // The rules stay in the middle of the room that is theirs.
    let middle = col().w_full().items_center().child(content);
    let rules = col().grow(1.0).flex_basis(0.0).min_w(0.0).h_full();
    let rules = rules.child(watch_scroll_viewport(scrolling(middle).key(PAGE), RULES).grow(1.0).min_h(0.0));
    let panel = (width * 0.31).clamp(290.0, 340.0);
    let side = col().w(panel).min_w(panel).h_full().fill(tint).border_sides([0.0, 0.0, 0.0, 1.0], k.c.border_muted);
    let side = side.scroll(ScrollSpec { stick_bottom: false }).child(templates);
    row().w_full().h_full().child(rules).child(side)
}

/// In a narrower window the templates go below the rules.
const BESIDE: f32 = 900.0;

/// The commands of these rules that haven't been allowed on this computer, each with the button that does.
fn not_allowed(app: &App, k: &Kit, config: &Config) -> Option<El> {
    let waiting: Vec<_> = config.commands().into_iter().filter(|command| !app.sorta.command_allowed(command)).collect();
    if waiting.is_empty() {
        return None;
    }
    let title = text(t!("Commands that don't run yet")).font(k.ty.ui_medium).color(k.c.text_base).role("heading");
    let lead = t!(
        "They came with these rules. Allow one only if you know what it does, because it can change or delete any of your files."
    );
    let lines = waiting.into_iter().enumerate().map(|(n, command)| {
        let shown = command.to_owned();
        let allow = Button::new(t!("Allow"))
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

/// One line of a group: what it is, maybe a word about it, and what changes it.
fn setting(k: &Kit, title: &str, detail: &str, control: El) -> El {
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(label(k, title).truncate())
        .child_if((!detail.is_empty()).then(|| small(k, detail).wrap()));
    row().w_full().min_h(52.0).px(16.0).py(10.0).gap(16.0).center_y().child(words).child(control)
}

/// Lines that belong together, under one heading.
fn group(k: &Kit, title: &str, lines: impl IntoIterator<Item = El>) -> El {
    let mut card = col().w_full().radius(k.radius.lg).border(1.0, k.c.border_base);
    for (i, line) in lines.into_iter().enumerate() {
        card = card.child_if((i > 0).then(|| divider(k))).child(line);
    }
    let heading = title.is_empty();
    let title = text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_base).role("heading");
    col().w_full().gap(8.0).child_if((!heading).then_some(title)).child(card)
}

fn switch(k: &Kit, name: &str, on: bool, toggle: impl Fn(&mut App) + 'static) -> El {
    Switch::new(on).label(name.to_owned()).hide_label().on_toggle(toggle).build(&switch_kit(k))
}

/// The kit's track is white in the light look when off, which can't be seen on a white page.
pub fn switch_kit(k: &Kit) -> Kit {
    let mut k = k.clone();
    if !k.dark {
        k.c.layer_04 = k.c.text_muted.alpha(0.3);
    }
    k
}

fn stays() -> &'static str {
    if cfg!(target_os = "macos") {
        t!("Sorta stays in the menu bar after you close its window.")
    } else {
        t!("Sorta stays in the system tray after you close its window.")
    }
}

/// The keys that open the bar from any app.
fn hotkey(app: &App, k: &Kit) -> El {
    let problem = app.hotkey.problem.as_ref();
    let detail = match problem {
        Some(problem) => global::problem_text(problem),
        None if cfg!(target_os = "linux") => {
            t!("Type what to sort, from any app. Your desktop may ask first, or use other keys.")
        }
        None => t!("Type what to sort, from any app."),
    };
    let recorder = ShortcutRecorder::new("hotkey", &app.hotkey.recorder, |app: &mut App| &mut app.hotkey.recorder)
        .label(t!("Sort from any app"))
        .width(150.0)
        .disabled(matches!(problem, Some(ShortcutError::Unsupported)))
        .error_message(|problem, _| global::problem_text(problem).to_owned())
        .on_change(|app: &mut App, keys, _| app.change_hotkey(keys.cloned()))
        .build(k);
    setting(k, t!("Sort from any app"), detail, recorder.key("hotkey"))
}

fn shortcuts(app: &App, k: &Kit) -> El {
    let open = app.shortcuts_shown;
    let show = Button::new(if open { t!("Hide") } else { t!("Show") })
        .on_press(move |app: &mut App| app.shortcuts_shown = !open)
        .build(k)
        .key("show-shortcuts");
    let lines = open.then(|| {
        let lines = Command::ALL.map(|command| {
            row()
                .w_full()
                .gap(24.0)
                .center_y()
                .child(row().grow(1.0).child(small(k, command.name())))
                .child(small(k, command.label()))
        });
        col().key("shortcuts").w_full().px(16.0).pb(14.0).gap(8.0).children(lines)
    });
    col().w_full().child(setting(k, t!("Keyboard shortcuts"), "", show)).child_if(lines)
}

/// Which folder takes dropped files that come from elsewhere.
fn dropping(app: &App, k: &Kit, layer: &mut Vec<El>) -> Option<El> {
    let inbox = app.settings.inbox().filter(|_| app.settings.folders.len() > 1)?;
    let options: Vec<_> = app.settings.folders.iter().map(|folder| folder.path.to_string_lossy()).collect();
    let options: Vec<_> =
        options.iter().map(|path| SelectOption::new(path.clone(), file_name(path).to_owned())).collect();
    let shown = inbox.to_string_lossy();
    let picker = Select::options("inbox", options)
        .label(t!("Folder for dropped files"))
        .placement(Placement::BottomEnd)
        .current_label(Some(cut_middle(file_name(&shown), 28)))
        .current(Some(&shown))
        .open_state(&app.inbox_picker, |app: &mut App| &mut app.inbox_picker)
        .on_choose(|app: &mut App, id, _| app.set_inbox(id.into()))
        .build(k, layer);
    let detail = if cfg!(target_os = "macos") {
        t!("Files dropped on the menu bar icon or the window from elsewhere go here.")
    } else {
        t!("Files dropped on Sorta from elsewhere go here.")
    };
    Some(setting(k, t!("Dropped files"), detail, picker))
}

pub fn settings(app: &App, k: &Kit, system: Color, layer: &mut Vec<El>) -> El {
    scrolling(
        sheet("settings-page")
            .gap(24.0)
            .child(general(app, k, layer, t!("General")))
            .child(appearance(app, k, system, layer, t!("Appearance")))
            .child(agents(app, k, t!("Integrations")))
            .child(about(app, k, t!("About"))),
    )
}

/// One section of the window with Settings, which names it in its toolbar.
pub fn section(app: &App, k: &Kit, system: Color, layer: &mut Vec<El>, section: Section) -> El {
    let lines = match section {
        Section::General => general(app, k, layer, ""),
        Section::Appearance => appearance(app, k, system, layer, ""),
        Section::Integrations => agents(app, k, ""),
        Section::About => about(app, k, ""),
    };
    // Each keeps its own place when it is scrolled.
    scrolling(sheet("settings-page").child(lines)).key(format!("settings:{section:?}"))
}

fn agents(app: &App, k: &Kit, heading: &str) -> El {
    let copy = Button::new(t!("Copy setup prompt"))
        .disabled(app.changing_skill)
        .on_press(App::copy_skill_prompt)
        .build(k)
        .key("copy-prompt");
    let detail = t!("Paste the prompt into any agent, and it adds the skill itself.");
    let mut lines = vec![setting(k, t!("Skill for AI agents"), detail, copy)];
    if !app.skills.is_empty() {
        let remove = Button::new(t!("Remove"))
            .disabled(app.changing_skill)
            .on_press(|app: &mut App| app.remove_skill())
            .build(k)
            .key("remove-skill");
        let folders: Vec<_> = app.skills.iter().map(|folder| crate::state::short(folder, &app.home)).collect();
        let detail = t!("In {folder}.", folder = folders.join(t!(", ")));
        lines.push(setting(k, t!("Skill on this computer"), &detail, remove));
    }
    let install = Button::new(if app.settings.command.is_some() { t!("Install again") } else { t!("Install") })
        .on_press(|app: &mut App| app.install_command())
        .build(k)
        .key("install-command");
    lines.push(setting(k, t!("The sorta command"), t!("Sorta in a terminal or a script."), install));
    group(k, heading, lines)
}

/// The system's language, or one that someone picks.
fn language_setting(app: &App, k: &Kit, layer: &mut Vec<El>) -> El {
    let system = t!("System");
    let chosen = app.settings.language.clone().unwrap_or_default();
    let mut options = vec![SelectOption::new(String::new(), system.to_owned())];
    options.extend(Lang::ALL.map(|lang| SelectOption::new(lang.code().to_owned(), lang.name().to_owned())));
    let shown = app.settings.language.as_deref().and_then(Lang::of).map_or(system, Lang::name);
    let picker = Select::options("language", options)
        .label(t!("Language"))
        .placement(Placement::BottomEnd)
        .current_label(Some(shown.to_owned()))
        .current(Some(&chosen))
        .open_state(&app.language_picker, |app: &mut App| &mut app.language_picker)
        .on_choose(|app: &mut App, id, tx| {
            app.set_app_language(id.to_string());
            // The name of the window with Settings is worded in it too.
            if app.settings_window.is_open() {
                tx.set_title(t!("Settings"));
            }
        })
        .build(k, layer);
    setting(k, t!("Language"), t!("Menus outside the window change when Sorta next starts."), picker)
}

fn appearance(app: &App, k: &Kit, system: Color, layer: &mut Vec<El>, heading: &str) -> El {
    let names = [t!("System"), t!("Light"), t!("Dark")];
    let chosen = Theme::ALL.iter().position(|theme| *theme == app.settings.theme);
    let theme = SegmentedControl::new(&names, chosen)
        .label(t!("Theme"))
        .key("theme")
        .segment_key(0, "theme:system")
        .segment_key(1, "theme:light")
        .segment_key(2, "theme:dark")
        .fit()
        .on_pick(|app: &mut App, i, _| app.set_theme(Theme::ALL[i]))
        .build(k);
    let accent = setting(k, t!("Accent color"), "", accent::picker(app, k, system));
    let icon = app_icon::is_offered().then(|| icon_setting(app, k));
    let lines = [Some(setting(k, t!("Theme"), "", theme)), Some(accent), icon, Some(language_setting(app, k, layer))];
    group(k, heading, lines.into_iter().flatten())
}

/// Sorta's own icons, to pick one.
fn icon_setting(app: &App, k: &Kit) -> El {
    let picked = app_icon::of(app.settings.app_icon.as_deref()).key;
    let mut line = row().role("radiogroup").label(t!("App icon")).gap(2.0).center_y().shrink();
    for choice in &app_icon::CHOICES {
        let on = choice.key == picked;
        let cell = row().size(40.0, 40.0).center_y().justify_center().radius(k.radius.lg);
        let cell = if on { cell.border(1.5, k.c.border_focus) } else { cell.hover_fill(k.c.hover) };
        let cell = cell
            .cursor(Cursor::Pointer)
            .role("radio")
            .checked(on)
            .label(tr(choice.name))
            .focusable(true)
            .on_press(|app: &mut App| app.set_app_icon(choice.key))
            .child(icon(&choice.drawing, 38.0).a11y_hidden());
        line = line.child(cell.key(format!("app-icon:{}", choice.key)));
    }
    let detail = if cfg!(windows) {
        t!("On the taskbar, from the next time you open a window.")
    } else {
        t!("In the Dock, while Sorta is open.")
    };
    setting(k, t!("App icon"), detail, line)
}

fn general(app: &App, k: &Kit, layer: &mut Vec<El>, heading: &str) -> El {
    let login = app.open_at_login == Some(true);
    let open_at_login = switch(k, t!("Open at login"), login, move |app| app.set_open_at_login(!login));
    let mut lines = vec![setting(k, t!("Open at login"), stays(), open_at_login.key("open-at-login"))];
    if right_click::is_offered() {
        let shown = !app.settings.no_right_click;
        let control = switch(k, t!("Right-click menu"), shown, move |app| app.set_right_click(!shown));
        let detail = t!("Sort with Sorta, when you right-click a folder.");
        lines.push(setting(k, t!("Right-click menu"), detail, control.key("right-click")));
    }
    let renamed = app.settings.sort_renamed;
    let control = switch(k, t!("Sort renamed files"), renamed, move |app| app.set_sort_renamed(!renamed));
    let detail = t!("In watched folders, a file that you rename is sorted again.");
    lines.push(setting(k, t!("Sort renamed files"), detail, control.key("sort-renamed")));
    lines.extend(dropping(app, k, layer));
    lines.push(hotkey(app, k));
    lines.push(shortcuts(app, k));
    let again = Button::new(t!("Run again")).on_press(|app: &mut App| app.set_step(Step::Hello));
    let detail = t!("Your folders, rules and history stay as they are.");
    lines.push(setting(k, t!("Setup"), detail, again.build(k).key("setup-again")));
    group(k, heading, lines)
}

fn about(app: &App, k: &Kit, heading: &str) -> El {
    let automatic = !app.settings.no_updates;
    let updates = switch(k, t!("Update automatically"), automatic, move |app| app.set_updates(!automatic));
    let check = if app.updates.is_ready() {
        Button::new(t!("Restart to update")).on_press(|app: &mut App| app.restart_to_update())
    } else {
        Button::new(t!("Check now")).disabled(app.updates.is_busy()).on_press(|app: &mut App| app.check_for_updates())
    };
    let mark = app_icon::of(app.settings.app_icon.as_deref());
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(format!("Sorta {}", env!("CARGO_PKG_VERSION"))).font(k.ty.ui_medium).color(k.c.text_base))
        .child(small(k, app.updates.describe()).wrap());
    let version = row()
        .w_full()
        .min_h(64.0)
        .px(16.0)
        .py(10.0)
        .gap(12.0)
        .center_y()
        .child(icon(&mark.drawing, 40.0).a11y_hidden())
        .child(words)
        .child(check.build(k).key("check-for-updates"));
    let bar = app.updates.progress().map(|part| {
        let bar = Progress::new(part).build(k).label(app.updates.describe()).w_full();
        col().key("update-progress").w_full().px(16.0).pb(14.0).child(bar)
    });
    let version = col().w_full().child(version).child_if(bar);
    let automatic = setting(k, t!("Update automatically"), "", updates.key("update-automatically"));
    let links = [
        ("help", t!("Help"), "https://trysorta.app/help"),
        ("whats-new", t!("What's new"), "https://trysorta.app/new"),
        ("report", t!("Report a problem"), "https://github.com/electr1fy0/sorta/issues/new"),
        ("website", t!("Website"), "https://trysorta.app"),
        ("source", t!("Source code"), "https://github.com/electr1fy0/sorta"),
    ];
    let links = links.map(|(key, name, url)| link(k, key, name, url));
    col().w_full().gap(16.0).child(group(k, heading, [version, automatic])).child(group(k, "", links))
}

/// Drawn like the glyphs of the kit: the arrow of a link that leaves the app.
static OUT: Icon = Icon {
    name: "sorta-out",
    view: 16.0,
    body: r#"<path d="M5 11L11 5M6 5H11V10" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// A whole line that opens a page in the browser.
fn link(k: &Kit, key: &str, name: &str, url: &'static str) -> El {
    let line = row().w_full().min_h(40.0).px(16.0).gap(16.0).center_y().radius(k.radius.lg);
    line.hover_fill(k.c.hover)
        .cursor(Cursor::Pointer)
        .role("link")
        .label(name.to_owned())
        .focusable(true)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            if let Err(e) = tx.open_url(url) {
                app.settings_note = Some(t!("Couldn't open the page: {error}", error = e));
            }
        })
        .child(row().grow(1.0).min_w(0.0).child(label(k, name).truncate()))
        .child(icon(&OUT, 16.0).color(k.c.icon_muted).a11y_hidden())
        .key(format!("link:{key}"))
}
