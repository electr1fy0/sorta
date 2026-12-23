//! The rule builder: the search, the files that fit, and the rule as a few lines next to them.

use std::ops::Range;

use rune::{El, FileDialogOptions, Icon, Key, KeyEvent, Mods, ScrollSpec, Span, Tx, col, icon, row, text};
use rune_kit::{
    Button, ButtonVariant, Checkbox, IconButton, IconButtonVariant, Kit, Menu, MenuItem, Placement, Select,
    SelectOption, Spinner, TextInput, glyphs,
};
use sorta_core::Trial;
use sorta_core::case::Case;
use sorta_core::config::Config;

use super::{ChildIf, SEARCH, centered_under, divider, drawings, files, folder, label, muted, rename, small};
use crate::builder::{Act, Ask, Hit, Line, Menu as Open, PAGE, Preview, Split};
use crate::ideas::Idea;
use crate::rows::{self, file_name};
use crate::rule::{rule_sentence, title_of, trial_sentence};
use crate::state::App;

/// A line of the rule, and the room for what it is about.
const LINE: f32 = 36.0;
const FIELD: f32 = 74.0;
/// How wide the rule is next to the files.
const PANEL: f32 = 400.0;
/// In a narrower window the files go below the rule.
const WIDE: f32 = 900.0;

macro_rules! symbol {
    ($name:ident, $id:literal, $path:literal) => {
        static $name: Icon = Icon {
            name: $id,
            view: 16.0,
            body: concat!(
                r#"<path d=""#,
                $path,
                r#"" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#
            ),
        };
    };
}

symbol!(SCALE, "sorta-size", "M2.5 13.5V9.5H5.5V13.5M6.5 13.5V6H9.5V13.5M10.5 13.5V2.5H13.5V13.5");
symbol!(
    GLOBE,
    "sorta-website",
    "M8 2A6 6 0 1 1 8 14A6 6 0 1 1 8 2M2 8H14M8 2C10.5 4.5 10.5 11.5 8 14C5.5 11.5 5.5 4.5 8 2"
);
symbol!(SWAP, "sorta-swap", "M2.5 5.5H13M10.5 3L13 5.5L10.5 8M13.5 10.5H3M5.5 8L3 10.5L5.5 13");
symbol!(BROOM, "sorta-clean", "M8 2V7M4.5 7H11.5L12.5 13.5H3.5L4.5 7ZM6.5 10.5V13.5M9.5 10.5V13.5");
symbol!(
    LETTERS,
    "sorta-case",
    "M2 12.5L5 4L8 12.5M3 9.75H7M13.5 7.5V12.5M13.5 10A2 2.25 0 1 1 9.5 10A2 2.25 0 1 1 13.5 10"
);
symbol!(BOX, "sorta-unzip", "M2 3H14V6H2V3ZM3 6V13H13V6M8 7.75V11M6.5 9.5L8 11L9.5 9.5");
symbol!(PROMPT, "sorta-run", "M2.5 3H13.5V13H2.5V3ZM5 6.25L7 8L5 9.75M8.5 10H11");
symbol!(UP, "sorta-up", "M8 13V3.5M4.5 7L8 3.5L11.5 7");
symbol!(DOWN, "sorta-down", "M8 3V12.5M4.5 9L8 12.5L11.5 9");

fn ask_icon(ask: Ask) -> &'static Icon {
    match ask.field() {
        "Name" => &glyphs::CURSOR_TEXT,
        "Type" => &glyphs::FILE,
        "Age" | "Not used for" => &glyphs::CLOCK,
        "Size" => &SCALE,
        "Website" => &GLOBE,
        "Text inside" => &glyphs::FILE_TEXT,
        "Is an extra copy" => &glyphs::COPY,
        _ => &glyphs::CHECK,
    }
}

fn act_icon(act: Act) -> &'static Icon {
    match act {
        Act::CleanUp => &BROOM,
        Act::Replace => &SWAP,
        Act::Rename => &super::PENCIL,
        Act::Case => &LETTERS,
        Act::Move => &glyphs::FOLDER,
        Act::Trash => &super::TRASH,
        Act::Copy => &glyphs::COPY,
        Act::Unzip => &BOX,
        Act::Run => &PROMPT,
    }
}

// The search

fn idea_words(idea: &Idea) -> String {
    match idea.ask {
        ask if !ask.takes_text() => ask.field().to_owned(),
        Ask::Unused => format!("{} {}", Ask::Unused.field(), idea.text),
        ask if ask.field() == "Age" || ask.field() == "Size" => format!("{} {}", capital(ask.words()), idea.text),
        ask => format!("{} {} {}", ask.field(), ask.words(), idea.text),
    }
}

fn capital(words: &str) -> String {
    words.get(..1).map(|first| first.to_uppercase() + &words[1..]).unwrap_or_default()
}

fn idea_line(k: &Kit, i: usize, idea: &Idea, picked: bool) -> El {
    let count = idea.count.map(|count| small(k, rows::files(count)));
    let hint = picked.then(|| small(k, "\u{21a9}").color(k.c.text_faint).a11y_hidden());
    let line = row()
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(k.radius.md)
        .role("option")
        .checked(picked)
        .label(idea_words(idea))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.take_idea(i);
            tx.focus("rule-search", false);
        })
        .key(format!("idea:{i}"))
        .child(icon(ask_icon(idea.ask), 16.0).color(k.c.icon_muted))
        .child(label(k, idea_words(idea)).truncate().shrink().min_w(0.0))
        .child(row().grow(1.0))
        .child_if(count)
        .child_if(hint);
    if picked { line.fill(k.c.text_accent.alpha(0.14)) } else { line.hover_fill(k.c.hover) }
}

fn search(app: &App, k: &Kit) -> El {
    let rule = &app.rule;
    let field = TextInput::new(&rule.query)
        .label("Search for files")
        .placeholder(if rule.is_blank() {
            "Find files: invoice, pdf, older than 30 days\u{2026}"
        } else {
            "Add another condition\u{2026}"
        })
        .leading_icon(&glyphs::SEARCH)
        .height(SEARCH)
        .width(None)
        .on_edit(|app: &mut App| &mut app.rule.query)
        .on_change(|app: &mut App, _| app.search_changed())
        .on_submit(|app: &mut App, tx: &mut Tx| {
            app.take_idea(app.rule.picked);
            tx.focus("rule-search", false);
        })
        .on_key_preview(|app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            if event.mods != Mods::NONE {
                return false;
            }
            if event.key == Key::Escape && app.rule.query.text.is_empty() {
                return app.leave_rule();
            }
            let count = app.rule.ideas.len();
            let step = match event.key {
                Key::Down if count > 0 => 1,
                Key::Up if count > 0 => count - 1,
                Key::Escape => {
                    app.clear_search();
                    tx.focus("rule-search", false);
                    return true;
                }
                _ => return false,
            };
            app.rule.picked = (app.rule.picked + step) % count;
            app.try_rule();
            true
        });
    let field = if rule.query.text.is_empty() { field } else { field.clear_button() };
    let field = field.build(k).key("rule-search");
    let ideas = rule.ideas.iter().enumerate().map(|(i, idea)| idea_line(k, i, idea, i == rule.picked));
    let ideas = (!rule.ideas.is_empty()).then(|| {
        let list = col().w_full().key("ideas").role("listbox").label("What it can mean").children(ideas);
        list.padding(4.0).radius(k.radius.lg).border(1.0, k.c.border_muted)
    });
    col().w_full().gap(8.0).child(field).child_if(ideas)
}

// The files

/// How a file is shown besides what the rule does with it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Look<'a> {
    Plain,
    /// Nothing happens to it.
    Quiet,
    /// The one of its group that stays.
    Kept,
    /// It is in a group with this id, and could be the one that stays.
    Copy(&'a str),
}

/// The new name of a file, while someone types it.
fn typed_name(app: &App, k: &Kit, file: &str) -> Option<El> {
    let typed = app.rule.typing.as_ref().filter(|typed| typed.path == file)?;
    let input = TextInput::new(&typed.text)
        .label(format!("New name for {}", file_name(file)))
        .placeholder("The proposed name")
        .width(None)
        .select_all_on_focus(true)
        .on_edit_opt(|app: &mut App| app.rule.typing.as_mut().map(|typed| &mut typed.text))
        .on_submit(|app: &mut App, _| app.use_typed_name())
        .on_blur(|app: &mut App, _| app.use_typed_name())
        .on_key_preview(|app: &mut App, event, _| {
            let escape = event.key == Key::Escape;
            if escape {
                app.rule.typing = None;
            }
            escape
        })
        .build(k)
        .key("typed-name");
    Some(row().w_full().gap(6.0).center_y().child(input.grow(1.0).min_w(0.0)).child(small(k, typed.ending.clone())))
}

fn hit(app: &App, k: &Kit, hit: &Hit, look: Look) -> El {
    let rule = &app.rule;
    let path = rule.root.join(&hit.file).to_string_lossy().into_owned();
    let ticked = rule.is_ticked(&hit.file);
    let check = (hit.changes && !rule.template).then(|| {
        let file = hit.file.clone();
        Checkbox::new(ticked)
            .label(format!("Do it to {}", hit.file))
            .hide_label()
            .on_toggle(move |app: &mut App| app.tick_file(&file))
            .build(k)
            .key(format!("tick:{}", hit.file))
    });
    // A faint tint and no other ink, so the new names stay what the eye goes to. It also shows spaces.
    let start = hit.file.len() - file_name(&hit.file).len();
    let mark =
        |range: Range<usize>| Span::new(start + range.start, start + range.end).bg(k.c.text_base.alpha(0.1), 0.0);
    let found: Vec<Span> = rule.found(file_name(&hit.file)).into_iter().map(mark).collect();
    let name = label(k, hit.file.clone()).spans(found).truncate_middle().shrink();
    let name = if ticked { name } else { name.color(k.c.text_faint) };
    let to = typed_name(app, k, &hit.file).or_else(|| {
        let to = hit.to.as_ref()?;
        let arrow = icon(&glyphs::ARROW_RIGHT, 12.0).color(if ticked { k.c.icon_accent } else { k.c.icon_muted });
        let ink = if ticked { k.c.text_muted } else { k.c.text_faint };
        let to = text(to.clone()).font(k.ty.small).color(ink).truncate_middle().shrink().min_w(0.0);
        let typed = rule.names.contains_key(&hit.file).then(|| small(k, "Typed").color(k.c.text_faint));
        Some(row().w_full().gap(5.0).center_y().child(arrow).child(to).child_if(typed))
    });
    let note = hit.note.as_ref().map(|note| small(k, note.clone()).color(k.c.text_faint).truncate().shrink());
    let words = col().grow(1.0).min_w(0.0).gap(1.0).child(name).child_if(to).child_if(note);
    let end = match look {
        Look::Kept => Some(folder::kept(k)),
        Look::Copy(group) => {
            let (group, file) = (group.to_owned(), hit.file.clone());
            let keep = Button::new("Keep").variant(ButtonVariant::GhostMuted);
            let keep = keep.on_press(move |app: &mut App| app.keep_copy(&group, &file)).build(k);
            Some(keep.help("Keep this one instead").key(format!("keep:{}", hit.file)))
        }
        Look::Plain | Look::Quiet => rule.can_type().then(|| {
            let file = hit.file.clone();
            IconButton::new(&super::PENCIL)
                .variant(IconButtonVariant::GhostMuted)
                .help("Type a name for this file")
                .on_press(move |app: &mut App, tx: &mut Tx| app.type_name(&file, tx))
                .build(k)
                .key(format!("type:{}", hit.file))
        }),
    };
    let quiet = look == Look::Quiet;
    let picture = files::thumbnail(app, k, &path);
    let content = row().grow(1.0).min_w(0.0).gap(10.0).center_y().child(picture).child(words);
    row()
        .w_full()
        .min_h(LINE)
        .px(8.0)
        .py(5.0)
        .gap(10.0)
        .center_y()
        .radius(k.radius.md)
        .hover_fill(k.c.hover)
        .role("listitem")
        .key(format!("hit:{}", hit.file))
        .child_if(check)
        .child(if quiet { content.opacity(0.5) } else { content })
        .child_if(end)
}

fn group(k: &Kit, title: El, lines: Vec<El>, count: usize) -> El {
    let more = count.saturating_sub(lines.len());
    let more = (more > 0).then(|| {
        let more = Button::new(format!("Show {} more", rows::files(more.min(PAGE)))).variant(ButtonVariant::GhostMuted);
        row().child(more.on_press(|app: &mut App| app.rule.shown += PAGE).build(k).key("rule-more"))
    });
    col().w_full().child(title.pb(4.0)).children(lines).child_if(more)
}

/// Files that are the same, with the one that stays on top.
fn copies(app: &App, k: &Kit, preview: &Preview) -> Vec<El> {
    let rule = &app.rule;
    let groups = preview.plan.duplicate_groups.iter().take(rule.shown).map(|group| {
        let kept = Hit { file: group.keeper.clone(), to: None, note: None, changes: false };
        let others = preview.hits.iter().filter(|one| one.file != group.keeper && group.members.contains(&one.file));
        let others = others.map(|one| hit(app, k, one, if one.changes { Look::Copy(&group.id) } else { Look::Quiet }));
        let others: Vec<El> = others.collect();
        let key = format!("same:{}", group.id);
        let others = col().w_full().pl(28.0).children(others);
        col().w_full().pb(8.0).key(key).child(hit(app, k, &kept, Look::Kept)).child(others)
    });
    groups.collect()
}

fn found(app: &App, k: &Kit, preview: &Preview) -> El {
    let rule = &app.rule;
    let name = file_name(&rule.root.to_string_lossy()).to_owned();
    let count = preview.hits.len();
    let groups = &preview.plan.duplicate_groups;
    let asks_copies = rule.lines.iter().any(|line| line.ask == Ask::ExtraCopy);
    let title = match count {
        _ if preview.everything => format!("{} in {name}", rows::files(count)),
        0 => String::new(),
        _ if !groups.is_empty() => {
            let bytes = preview.plan.operations.iter().map(|op| op.size).sum();
            let copies = if count == 1 { "1 extra copy".to_owned() } else { format!("{count} extra copies") };
            format!("{copies}, {}", rows::size(bytes))
        }
        1 => "1 file fits".to_owned(),
        _ => format!("{} fit", rows::files(count)),
    };
    let mut list = col().w_full().gap(16.0);
    if count > 0 {
        let changing = preview.plan.operations.len();
        let chosen = rule.ready();
        let all =
            (preview.hits.iter().any(|hit| hit.changes) && !rule.template && rule.query.text.is_empty()).then(|| {
                Checkbox::new(rule.unticked.is_empty())
                    .indeterminate(!rule.unticked.is_empty() && chosen > 0 && chosen < changing)
                    .label("All of them")
                    .hide_label()
                    .on_toggle(App::tick_files)
                    .build(k)
                    .key("tick-all")
            });
        let words = small(k, title).role("heading");
        let head = row().w_full().px(8.0).gap(10.0).center_y().child_if(all).child(words);
        let list_of_files = if groups.is_empty() {
            let lines = preview.hits.iter().take(rule.shown).map(|one| hit(app, k, one, Look::Plain)).collect();
            group(k, head, lines, count)
        } else {
            group(k, head, copies(app, k, preview), groups.len())
        };
        list = list.child(list_of_files.key("rule-matches"));
    } else if asks_copies && preview.settled.is_empty() {
        let nothing =
            centered_under(k, drawings::twins(92.0).mb(4.0), "No extra copies", "Every file here is different.");
        list = list.child(nothing.pt(48.0).key("rule-nothing"));
    } else {
        let why = if preview.settled.is_empty() {
            format!("Nothing in {name} fits now. The rule can still wait for new files.")
        } else if rule.moves || rule.trash {
            "Nothing left to do. Every file that fits is in its place.".to_owned()
        } else {
            "Nothing to rename. Every name already looks like that.".to_owned()
        };
        list = list.child(muted(k, why).wrap().px(8.0).key("rule-nothing"));
    }
    if !preview.settled.is_empty() {
        let quiet = |file: &String| {
            let settled = Hit { file: file.clone(), to: None, note: None, changes: false };
            hit(app, k, &settled, Look::Quiet)
        };
        let count = preview.settled.len();
        let open = rule.settled_open;
        let words = if rule.moves || rule.trash { "already in place, left alone" } else { "won't change" };
        let arrow = if open { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_RIGHT };
        let head = row()
            .w_full()
            .px(8.0)
            .py(4.0)
            .gap(6.0)
            .center_y()
            .radius(k.radius.md)
            .hover_fill(k.c.hover)
            .role("button")
            .label(format!("{} {words}", rows::files(count)))
            .expanded(open)
            .on_press(|app: &mut App| app.rule.settled_open = !app.rule.settled_open)
            .key("rule-settled")
            .child(icon(arrow, 16.0).color(k.c.icon_muted))
            .child(small(k, format!("{} {words}", rows::files(count))));
        let lines: Vec<El> =
            if open { preview.settled.iter().take(rule.shown).map(quiet).collect() } else { Vec::new() };
        list = list.child(if open { group(k, head, lines, count) } else { head });
    }
    list
}

fn results(app: &App, k: &Kit) -> El {
    let rule = &app.rule;
    let tried = rule.tried.as_ref().filter(|_| !rule.is_blank() && rule.is_fresh).map(|path| {
        let name = file_name(&path.to_string_lossy()).to_owned();
        let words = match &rule.misfit {
            Some(why) => format!("{name} doesn't fit: {why}."),
            None => format!("{name} fits."),
        };
        let stop = IconButton::new(&glyphs::CLOSE)
            .variant(IconButtonVariant::GhostMuted)
            .help("Stop trying this file")
            .on_press(|app: &mut App| app.stop_trying())
            .build(k)
            .key("stop-trying");
        let key = if rule.misfit.is_some() { "rule-misfit" } else { "rule-tried" };
        row()
            .w_full()
            .px(8.0)
            .gap(8.0)
            .center_y()
            .child(label(k, words).wrap().grow(1.0).min_w(0.0).key(key))
            .child(stop)
    });
    let list = match (&rule.stuck, &rule.preview) {
        (Some(why), _) => muted(k, why.clone()).wrap().px(8.0).key("rule-stuck"),
        (None, Some(preview)) => found(app, k, preview),
        (None, None) => row().px(8.0).child(Spinner::new().build(k)),
    };
    col().w_full().gap(12.0).child_if(tried).child(list)
}

// The rule

/// A line of the rule: what it is about, what it says, and the button that removes it.
fn line(k: &Kit, symbol: &'static Icon, content: El, remove: Option<El>) -> El {
    row()
        .w_full()
        .min_h(LINE)
        .pl(10.0)
        .pr(4.0)
        .gap(8.0)
        .center_y()
        .radius(k.radius.md)
        .fill(k.c.bg_base)
        .border(1.0, k.c.border_muted)
        .child(icon(symbol, 16.0).color(k.c.icon_muted))
        .child(content.grow(1.0).min_w(0.0))
        .child_if(remove)
}

fn remover(k: &Kit, what: &str, key: String, act: impl Fn(&mut App) + 'static) -> El {
    IconButton::new(&glyphs::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .help(format!("Remove \u{201c}{what}\u{201d}"))
        .on_press(act)
        .build(k)
        .key(key)
}

fn title(k: &Kit, words: impl Into<String>) -> El {
    text(words.into()).font(k.ty.ui_medium).color(k.c.text_base).role("heading")
}

/// A button that opens a menu below it.
fn opens(app: &App, k: &Kit, name: &str, key: &str, menu: Open) -> El {
    let ink = k.c.text_muted;
    Button::new(name.to_owned())
        .icon(&glyphs::PLUS)
        .variant(ButtonVariant::GhostMuted)
        .skin_with(move |skin| skin.ink(ink))
        .expanded(app.rule.menu == Some(menu))
        .on_press(move |app: &mut App| {
            app.rule.menu = if app.rule.menu == Some(menu) { None } else { Some(menu) };
        })
        .build(k)
        .key(format!("{key}-trigger"))
}

fn words_select(line: &Line) -> Select {
    let key = line.key.clone();
    let chosen = line.key.clone();
    let options: Vec<_> = line.ask.others().map(|ask| SelectOption::new(ask.words(), ask.words())).collect();
    let ask = line.ask;
    Select::options(format!("how-{}", line.key), options)
        .label(format!("{}: how to compare", line.ask.field()))
        .placement(Placement::BottomStart)
        .current(Some(line.ask.words()))
        .open_state(&line.menu, move |app: &mut App| app.rule.line_menu(&key))
        .on_choose(move |app: &mut App, id, _| {
            if let Some(ask) = ask.others().find(|ask| ask.words() == id) {
                app.change_ask(&chosen, ask);
            }
        })
}

fn condition(k: &Kit, asked: &Line) -> El {
    let (ask, key) = (asked.ask, asked.key.clone());
    let field = text(ask.field()).font(k.ty.ui_medium).color(k.c.text_base);
    let removes = key.clone();
    let remove = remover(k, ask.field(), format!("remove-{key}"), move |app| app.remove_line(&removes));
    if !ask.takes_text() {
        return line(k, ask_icon(ask), field, Some(remove)).key(format!("line:{key}"));
    }
    let input = TextInput::new(&asked.edit)
        .label(format!("{} {}", ask.field(), ask.words()))
        .placeholder(ask.placeholder())
        .plain()
        .width(None)
        .on_edit_opt({
            let key = key.clone();
            move |app: &mut App| app.rule.line_mut(&key)
        })
        .on_change(|app: &mut App, _| app.try_rule())
        .on_submit(|app: &mut App, _| app.enter_rule())
        .build(k)
        .key(key.clone());
    // There is only one way to ask some things.
    let how = (!ask.words().is_empty()).then(|| words_select(asked).build_trigger(k));
    let content = row()
        .gap(2.0)
        .center_y()
        .child(row().w(FIELD).min_w(FIELD).child(field))
        .child_if(how)
        .child(input.grow(1.0).min_w(0.0));
    let line = line(k, ask_icon(ask), content, Some(remove)).key(format!("line:{key}"));
    if ask != Ask::Unused {
        return line;
    }
    // Only a Mac notes every file that someone opens.
    let counts = if cfg!(target_os = "macos") {
        "Counts from when it came, changed or was last opened."
    } else {
        "Counts from when it came or changed. Not every opening is noticed."
    };
    col().w_full().gap(4.0).key(format!("line:{key}:note")).child(line).child(small(k, counts).px(10.0))
}

fn which_files(app: &App, k: &Kit) -> El {
    let rule = &app.rule;
    let words = if rule.any && rule.lines.len() > 1 { "Files with any of these" } else { "Which files" };
    let empty = rule.lines.is_empty().then(|| {
        let hint = "Search on the left, or add a condition.";
        row().w_full().h(LINE).px(10.0).center_y().child(small(k, hint))
    });
    col()
        .w_full()
        .gap(6.0)
        .child(title(k, words).pb(2.0))
        .child_if(empty)
        .children(rule.lines.iter().map(|line| condition(k, line)))
        .child(row().child(opens(app, k, "Condition", "add-condition", Open::Conditions)))
}

fn split_select(app: &App) -> Select {
    let options = Split::ALL.map(|split| SelectOption::new(split.label(), split.label()));
    Select::options("rule-split", options)
        .label("Split by")
        .current(Some(app.rule.split.label()))
        .open_state(&app.rule.split_menu, |app: &mut App| &mut app.rule.split_menu)
        .on_choose(|app: &mut App, id, _| {
            app.rule.split = Split::ALL.into_iter().find(|split| split.label() == id).unwrap_or_default();
            app.try_rule();
        })
}

fn case_select(app: &App) -> Select {
    let options = rename::CASES.map(|(case, example)| SelectOption::new(case.as_str(), example));
    Select::options("rule-case", options)
        .label("Letter case")
        .placement(Placement::BottomStart)
        .current(app.rule.case.map(Case::as_str))
        .open_state(&app.rule.case_menu, |app: &mut App| &mut app.rule.case_menu)
        .on_choose(|app: &mut App, id, _| {
            app.rule.case = rename::CASES.iter().map(|(case, _)| *case).find(|case| case.as_str() == id);
            app.try_rule();
        })
}

/// A text field that is a part of a line.
fn part(k: &Kit, input: TextInput, key: &str) -> El {
    input
        .plain()
        .width(None)
        .on_change(|app: &mut App, _| app.try_rule())
        .on_submit(|app: &mut App, _| app.enter_rule())
        .build(k)
        .key(key.to_owned())
        .grow(1.0)
        .flex_basis(0.0)
        .min_w(0.0)
}

fn act(app: &App, k: &Kit, act: Act) -> El {
    let rule = &app.rule;
    let verb = |words: &str| text(words.to_owned()).font(k.ty.ui_medium).color(k.c.text_base);
    let content = row().gap(2.0).center_y();
    let mut below = None;
    let content = match act {
        Act::Move => {
            let folder = TextInput::new(&rule.folder)
                .label("Folder")
                .placeholder("Folder name")
                .on_edit(|app: &mut App| &mut app.rule.folder);
            let choose = IconButton::new(&glyphs::FOLDER_OPEN)
                .variant(IconButtonVariant::GhostMuted)
                .help("Choose a folder, here or anywhere else")
                .on_press(|_: &mut App, tx: &mut Tx| {
                    let options = FileDialogOptions { title: "Choose where the files go".into(), ..Default::default() };
                    tx.open_folder(options, |app: &mut App, answer, _| match answer {
                        Ok(Some(path)) => app.choose_place(&path),
                        Ok(None) => {}
                        Err(e) => app.notice = Some(format!("Couldn't open the folder picker: {e}")),
                    });
                })
                .build(k)
                .key("choose-place");
            let split = (rule.split != Split::None).then(|| split_select(app).build_trigger(k));
            content.child(verb("Move to")).child(part(k, folder, "rule-folder")).child_if(split).child(choose)
        }
        Act::Rename => {
            let name = rename::pieces(k, &rule.name)
                .placeholder("Press + for a part, or type")
                .on_edit(|app: &mut App| &mut app.rule.name.edit);
            let parts = IconButton::new(&glyphs::PLUS)
                .variant(IconButtonVariant::GhostMuted)
                .help("Add a part, such as the date")
                .on_press(|app: &mut App| {
                    app.rule.menu = if app.rule.menu == Some(Open::Parts) { None } else { Some(Open::Parts) };
                })
                .build(k)
                .key("add-part-trigger");
            content.child(verb("Rename to")).child(part(k, name, "rule-pattern")).child(parts)
        }
        Act::Replace => {
            let Some(swap) = &rule.replace else { return row() };
            let find = TextInput::new(&swap.find).label("Text to replace").placeholder("IMG_");
            let find = find.on_edit(|app: &mut App| &mut app.rule.replace.get_or_insert_default().find);
            let with = TextInput::new(&swap.with).label("Replace with").placeholder("nothing");
            let with = with.on_edit(|app: &mut App| &mut app.rule.replace.get_or_insert_default().with);
            content.child(verb("Replace")).child(part(k, find, "rule-find")).child(muted(k, "with")).child(part(
                k,
                with,
                "rule-with",
            ))
        }
        Act::CleanUp => {
            below = Some("\u{201c}Report copy (1)\u{201d} becomes \u{201c}Report\u{201d}.");
            content.child(verb(act.label()))
        }
        Act::Case => content.child(verb(act.label())).child(case_select(app).build_trigger(k)),
        Act::Trash => content.child(verb(act.label())),
        Act::Copy => {
            let folder =
                TextInput::new(rule.copy_to.as_ref().unwrap_or(&rule.folder)).label("Copy to").placeholder("~/Backup");
            let folder = folder.on_edit(|app: &mut App| app.rule.copy_to.get_or_insert_default());
            content.child(verb("Keep a copy in")).child(part(k, folder, "rule-copy"))
        }
        Act::Unzip => {
            below = Some("Each .zip gets a new folder next to it, and the file itself is kept.");
            content.child(verb("Unzip it"))
        }
        Act::Run => {
            let hint = if cfg!(windows) { "magick $env:SORTA_FILE out.png" } else { "ocrmypdf \"$1\" \"$1\"" };
            below = Some(if cfg!(windows) {
                "$env:SORTA_FILE is the file. Undo can't take back what a command did."
            } else {
                "$1 is the file. Undo can't take back what a command did."
            });
            let command = TextInput::new(rule.run.as_ref().unwrap_or(&rule.folder)).label("Command").placeholder(hint);
            let command = command.on_edit(|app: &mut App| app.rule.run.get_or_insert_default());
            content.child(verb("Run")).child(part(k, command, "rule-command"))
        }
    };
    let remove = remover(k, act.label(), format!("remove-act:{}", act.key()), move |app| app.set_act(act, false));
    let below = below.map(|words| small(k, words).wrap().pl(10.0));
    col()
        .w_full()
        .gap(4.0)
        .child(line(k, act_icon(act), content, Some(remove)))
        .child_if(below)
        .key(format!("act:{}", act.key()))
}

fn what_happens(app: &App, k: &Kit) -> El {
    let rule = &app.rule;
    let acts: Vec<El> = Act::ALL.into_iter().filter(|one| rule.has(*one)).map(|one| act(app, k, one)).collect();
    let regex = rule.replace.as_ref().map(|swap| {
        Checkbox::new(swap.regex)
            .label(rename::REGEX)
            .on_toggle(|app: &mut App| {
                if let Some(swap) = &mut app.rule.replace {
                    swap.regex = !swap.regex;
                }
                app.try_rule();
            })
            .build(k)
            .key("rule-regex")
            .help(rename::REGEX_HELP)
    });
    let regex = regex.filter(|_| rule.advanced).map(|regex| row().pl(10.0).child(regex));
    col()
        .w_full()
        .gap(6.0)
        .child(title(k, "What happens").pb(2.0))
        .children(acts)
        .child_if(regex)
        .child(row().child(opens(app, k, "Action", "add-act", Open::Acts)))
}

/// A question with a few answers side by side.
fn setting(k: &Kit, name: &str, answer: El) -> El {
    let name = row().w(84.0).min_w(84.0).min_h(24.0).center_y().child(small(k, name.to_owned()));
    row().w_full().gap(8.0).items_start().child(name).child(answer.grow(1.0).min_w(0.0))
}

fn pick(k: &Kit, name: &str, on: bool, key: &str, act: impl Fn(&mut App) + 'static) -> El {
    let (fill, ink) = (k.c.text_base.alpha(0.1), if on { k.c.text_base } else { k.c.text_muted });
    Button::new(name.to_owned())
        .variant(ButtonVariant::Outline)
        .skin_with(move |skin| if on { skin.fill(fill).ink(ink).ring(None) } else { skin.ink(ink) })
        .pressed(on)
        .on_press(act)
        .build(k)
        .key(key.to_owned())
}

/// What is set below "Advanced", for when that is closed.
fn advanced_summary(app: &App) -> String {
    let rule = &app.rule;
    let set = [
        (!rule.title.text.trim().is_empty()).then(|| format!("called {}", rule.title.text.trim())),
        rule.any.then(|| "any condition".to_owned()),
        rule.subfolders.then(|| "includes subfolders".to_owned()),
    ];
    set.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn advanced(app: &App, k: &Kit) -> El {
    let rule = &app.rule;
    let open = rule.advanced;
    let summary = Some(advanced_summary(app)).filter(|words| !open && !words.is_empty());
    let head = row()
        .gap(6.0)
        .h(28.0)
        .center_y()
        .role("button")
        .expanded(open)
        .label("Advanced")
        .key("rule-advanced")
        .on_press(|app: &mut App| app.rule.advanced = !app.rule.advanced)
        .child(icon(if open { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_RIGHT }, 16.0).color(k.c.icon_muted))
        .child(text("Advanced").font(k.ty.ui_medium).color(k.c.text_muted))
        .child_if(summary.map(|words| small(k, words).truncate().shrink().min_w(0.0)));
    let all = col().w_full().gap(10.0).child(divider(k)).child(head);
    if !open {
        return all;
    }
    let choices = || row().w_full().gap(6.0).flex_wrap();
    let set_any = |any| {
        move |app: &mut App| {
            app.rule.any = any;
            app.try_rule();
        }
    };
    let fit = choices().child(pick(k, "All conditions", !rule.any, "fit-all", set_any(false))).child(pick(
        k,
        "Any of them",
        rule.any,
        "fit-any",
        set_any(true),
    ));
    let deep = Checkbox::new(rule.subfolders)
        .label("Include subfolders")
        .on_toggle(App::toggle_rule_subfolders)
        .build(k)
        .key("rule-subfolders")
        .help(if rule.trash || rule.moves {
            "Projects and the folders that your rules fill are left alone."
        } else {
            "Projects are left alone."
        });
    let deep = row().min_h(24.0).center_y().child(deep);
    let also = Act::RARE.into_iter().filter(|act| rule.allows(*act)).map(|act| {
        let on = rule.has(act);
        let name = act.label().to_owned();
        let key = format!("also-{}", act.key());
        let button = Button::new(name).variant(ButtonVariant::Outline).pressed(on).on_press(
            move |app: &mut App, tx: &mut Tx| {
                app.set_act(act, !on);
                if let Some(field) = act.field().filter(|_| !on) {
                    tx.focus(field, true);
                }
            },
        );
        let (fill, muted) = (k.c.text_base.alpha(0.1), k.c.text_muted);
        button.skin_with(move |skin| if on { skin.fill(fill).ring(None) } else { skin.ink(muted) }).build(k).key(key)
    });
    let also = choices().children(also);
    let split = rule.moves.then(|| setting(k, "Split by", row().child(split_buttons(app, k))));
    let name = TextInput::new(&rule.title)
        .label("Name of the rule")
        .placeholder(Some(rule.usual_title()).filter(|name| !name.is_empty()).unwrap_or_else(|| "Optional".into()))
        .width(None)
        .on_edit(|app: &mut App| &mut app.rule.title)
        .on_change(|app: &mut App, _| app.rule.note = None)
        .on_submit(|app: &mut App, _| app.enter_rule())
        .build(k)
        .key("rule-name");
    let template = (!rule.template).then(|| {
        let save = Button::new("Save as template").variant(ButtonVariant::Outline);
        let save = save.on_press(|app: &mut App| app.save_as_template()).build(k).key("save-as-template");
        let note = rule.note.map(|note| small(k, note).role("status").key("rule-note"));
        setting(k, "Reuse", row().gap(8.0).center_y().child(save).child_if(note))
    });
    all.child(
        col()
            .w_full()
            .gap(10.0)
            .child(setting(k, "Fit", fit))
            .child(setting(k, "Look in", deep))
            .child_if(split)
            .child(setting(k, "Also", also))
            .child(setting(k, "Name", name))
            .child_if((!rule.template).then(|| order(app, k)).flatten())
            .child_if(template),
    )
}

fn split_buttons(app: &App, k: &Kit) -> El {
    let split = app.rule.split;
    let buttons = Split::ALL.into_iter().map(|one| {
        pick(k, one.short(), split == one, &format!("split:{}", one.label()), move |app: &mut App| {
            app.rule.split = one;
            app.try_rule();
        })
    });
    row().w_full().gap(6.0).flex_wrap().children(buttons)
}

/// Which rules get a file before this one.
fn order(app: &App, k: &Kit) -> Option<El> {
    let others = app.other_rules();
    if others.is_empty() {
        return None;
    }
    let at = app.rule.at.min(others.len());
    let words = match at.checked_sub(1).map(|i| title_of(&others[i])) {
        None => "First, before every other rule".to_owned(),
        Some(above) => format!("Number {} of {}, after {above}", at + 1, others.len() + 1),
    };
    let step = |symbol: &'static Icon, help: &str, key: &str, to: Option<usize>| {
        IconButton::new(symbol)
            .variant(IconButtonVariant::GhostMuted)
            .help(help.to_owned())
            .disabled(to.is_none())
            .on_press(move |app: &mut App| {
                app.rule.at = to.unwrap_or_default();
                app.try_rule();
            })
            .build(k)
            .key(key.to_owned())
    };
    let up = step(&UP, "Earlier. When two rules fit a file, the first one gets it", "rule-earlier", at.checked_sub(1));
    let down = step(&DOWN, "Later", "rule-later", Some(at + 1).filter(|to| *to <= others.len()));
    let words = small(k, words).truncate().shrink().min_w(0.0).grow(1.0).key("rule-order");
    Some(setting(k, "Order", row().min_h(28.0).gap(2.0).center_y().child(words).child(up).child(down)))
}

fn footer(app: &App, k: &Kit) -> El {
    let rule = &app.rule;
    let button = |name: String, variant, key: &str, act: fn(&mut App)| {
        Button::new(name).variant(variant).on_press(act).build(k).key(key.to_owned())
    };
    let error = rule.error.as_ref().map(|error| {
        text(error.clone()).font(k.ty.small).color(k.c.danger.fg).wrap().shrink().role("alert").key("rule-error")
    });
    let ready = rule.ready();
    let now = rule.for_now;
    let once = (!rule.template).then(|| {
        Button::new(rule.once_label())
            .variant(if now { ButtonVariant::Contrast } else { ButtonVariant::default() })
            .disabled(ready == 0 || app.is_applying())
            .help("Does this to the files that are here now, and keeps no rule. You can undo it.")
            .on_press(|app: &mut App| app.do_once())
            .build(k)
            .key("rule-once")
    });
    let save = match (rule.template, rule.index) {
        (true, _) => "Save template",
        (_, Some(_)) => "Save",
        _ => "Save as rule",
    };
    let kind = if now { ButtonVariant::default() } else { ButtonVariant::Contrast };
    let save = button(save.into(), kind, "rule-save", App::save_rule);
    row()
        .w_full()
        .min_h(52.0)
        .px(16.0)
        .py(10.0)
        .gap(8.0)
        .center_y()
        .child(button("Cancel".into(), ButtonVariant::Ghost, "rule-cancel", App::close_rule))
        .child(row().grow(1.0).min_w(0.0).justify_end().child_if(error))
        .children(if now { [Some(save), once] } else { [once, Some(save)] }.into_iter().flatten())
}

/// What the builder is open for.
pub fn heading(app: &App) -> String {
    let owner = file_name(&app.rule.root.to_string_lossy()).to_owned();
    match app.rule.index {
        _ if app.rule.template => "Change template".to_owned(),
        Some(_) => format!("Change rule for {owner}"),
        None if app.rule.for_now => owner,
        None => format!("New rule for {owner}"),
    }
}

pub fn page(app: &App, k: &Kit, width: f32) -> El {
    let form = col()
        .w_full()
        .padding(16.0)
        .gap(18.0)
        .child(which_files(app, k))
        .child(what_happens(app, k))
        .child(advanced(app, k))
        .role("group")
        .label(app.rule.rule(false).map_or_else(|_| "The rule".to_owned(), |rule| rule_sentence(&rule)));
    let tint = k.c.text_base.alpha(0.03);
    let body = if width >= WIDE {
        let found = col().w_full().grow(1.0).min_h(0.0).mx(-8.0).pb(16.0).child(results(app, k));
        let files = col().key("rule-files").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false });
        let left = col().grow(1.0).flex_basis(0.0).min_w(0.0).h_full().px(16.0).pt(12.0).gap(12.0);
        // The names of files need the room more than the rule does.
        let panel = PANEL.min(width * 0.36);
        let side = col().key("rule-form").w(panel).min_w(panel).h_full().fill(tint);
        let side = side.border_sides([0.0, 0.0, 0.0, 1.0], k.c.border_muted).scroll(ScrollSpec { stick_bottom: false });
        row()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(left.child(search(app, k)).child(files.child(found)))
            .child(side.child(form))
    } else {
        let top = col().w_full().px(16.0).py(12.0).child(search(app, k));
        let form = form.fill(tint).border_sides([1.0, 0.0, 1.0, 0.0], k.c.border_muted);
        let files = col().key("rule-files").w_full().px(8.0).py(12.0).child(results(app, k));
        let all = col().key("rule-form").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false });
        all.child(top).child(form).child(files)
    };
    let escape = |app: &mut App, event: &KeyEvent, _: &mut Tx| {
        event.key == Key::Escape && event.mods == Mods::NONE && app.leave_rule()
    };
    col().w_full().h_full().key("rule-builder").on_key(escape).child(body).child(divider(k)).child(footer(app, k))
}

/// The menus of the builder.
pub fn menus(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let rule = &app.rule;
    for line in rule.lines.iter().filter(|line| !line.ask.words().is_empty()) {
        words_select(line).build_overlay(k, layer);
    }
    if rule.moves && rule.split != Split::None {
        split_select(app).build_overlay(k, layer);
    }
    if rule.case.is_some() {
        case_select(app).build_overlay(k, layer);
    }
    let Some(open) = rule.menu else { return };
    let menu = |key: &str, name: &str| {
        Menu::new(key.to_owned())
            .label(name.to_owned())
            .placement(Placement::BottomStart)
            .open(true)
            .on_close(|app: &mut App| app.rule.menu = None)
    };
    match open {
        Open::Conditions => {
            let mut menu = menu("add-condition", "Add a condition");
            for ask in Ask::FIRST {
                let add = move |app: &mut App, tx: &mut Tx| {
                    let key = app.add_ask(ask);
                    tx.focus(key, true);
                };
                let item = MenuItem::new(ask.field()).key(format!("ask-{}", ask.field())).icon(ask_icon(ask));
                menu = menu.item(item.on_select_tx(add));
            }
            menu.build_overlay(k, layer);
        }
        Open::Acts => {
            let mut menu = menu("add-act", "Add an action");
            for act in Act::USUAL.into_iter().filter(|act| !rule.has(*act) && (rule.allows(*act))) {
                let add = move |app: &mut App, tx: &mut Tx| {
                    app.set_act(act, true);
                    if let Some(field) = act.field() {
                        tx.focus(field, true);
                    }
                };
                let item = MenuItem::new(act.label()).key(format!("add-{}", act.key())).icon(act_icon(act));
                menu = menu.item(item.on_select_tx(add));
            }
            menu.build_overlay(k, layer);
        }
        Open::Parts => {
            let mut menu = menu("add-part", "Parts of the name").placement(Placement::BottomEnd);
            for block in rule.name.kind.blocks().iter().copied() {
                let name = crate::rename::part_name(block, rule.name.kind);
                let item = MenuItem::new(name).key(format!("part:{}", block.word())).checked(rule.name.has(block));
                menu = menu.item(item.on_select_tx(move |app: &mut App, tx| {
                    app.rule.menu = None;
                    app.toggle_rule_block(block);
                    tx.focus("rule-pattern", false);
                }));
            }
            menu.build_overlay(k, layer);
        }
    }
}

pub fn try_button(k: &Kit) -> El {
    Button::new("Try a file\u{2026}")
        .variant(ButtonVariant::Outline)
        .on_press(|_: &mut App, tx: &mut Tx| {
            let options = FileDialogOptions { title: "Choose a file to try".into(), ..Default::default() };
            tx.open_file(options, |app: &mut App, answer, _| match answer {
                Ok(Some(path)) => app.try_file(path),
                Ok(None) => {}
                Err(e) => app.notice = Some(format!("Couldn't open the file picker: {e}")),
            });
        })
        .help("See what happens to a file. You can also drop it here. It stays where it is.")
        .build(k)
        .key("try-file")
}

/// What the rules do with the file that someone tries.
pub fn trial(app: &App, k: &Kit, trial: &Trial, config: &Config) -> El {
    let path = app.rules.tried.as_ref().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
    let words = text(trial_sentence(trial, config)).font(k.ty.ui_medium).color(k.c.text_base).wrap();
    let close = IconButton::new(&glyphs::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .help("Stop trying this file")
        .on_press(|app: &mut App| app.stop_trying())
        .build(k)
        .key("stop-trying");
    let words = row().role("status").grow(1.0).min_w(0.0).child(words);
    row()
        .key("trial")
        .w_full()
        .gap(10.0)
        .center_y()
        .child(files::small_picture(app, k, &path))
        .child(words)
        .child(close)
}
