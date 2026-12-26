//! The rule builder: the search, the files that fit, and the rule as a few lines next to them.

use sorta_core::i18n::{Lang, language, tr};
use sorta_core::{Format, t, tn};
use std::collections::HashSet;
use std::ops::Range;

use rune::{
    Cursor, Drag, El, FileDialogOptions, Icon, Key, KeyEvent, Mods, Phase, ScrollSpec, Span, TextEdit, Tx, col, icon,
    row, text,
};
use rune_kit::{
    Button, ButtonVariant, Checkbox, IconButton, IconButtonVariant, Kit, Menu, MenuItem, Placement, Select,
    SelectOption, Spinner, TextInput, glyphs,
};
use sorta_core::FolderCopy;
use sorta_core::Kind as Change;
use sorta_core::case::Case;

use super::{ChildIf, Quiet, SEARCH, centered_under, divider, drawings, files, folder, label, muted, rename, small};
use crate::builder::{Act, Hit, Line, Menu as Open, NONE, PAGE, Preview, RuleEditor};
use crate::ideas::Idea;
use crate::parts::Host;
use crate::rows::{self, GroupIcon, file_name};
use crate::rule::rule_sentence;
use crate::state::App;
use sorta_words::sentence::Slot;
use sorta_words::{Ask, Split};

/// A line of the rule, and the room for what it is about.
const LINE: f32 = 36.0;
const FIELD: f32 = 74.0;

/// Room for longer words. What a condition is about, and the rule's panel, are this much wider for them.
fn longer() -> (f32, f32) {
    match language() {
        Lang::Spanish | Lang::German | Lang::French | Lang::Portuguese => (34.0, 56.0),
        Lang::English | Lang::Hindi | Lang::Japanese | Lang::Chinese => (0.0, 0.0),
    }
}
/// How wide the rule is next to the files.
const PANEL: f32 = 400.0;
const NARROW: f32 = 380.0;
/// In a narrower window the files go below the rule.
const WIDE: f32 = 900.0;

macro_rules! symbol {
    ($vis:vis $name:ident, $id:literal, $path:literal) => {
        $vis static $name: Icon = Icon {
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
symbol!(
    TURN,
    "sorta-convert",
    "M13 6.5A5.25 5.25 0 0 0 3.5 5.5M3 2.5V5.75H6.25M3 9.5A5.25 5.25 0 0 0 12.5 10.5M13 13.5V10.25H9.75"
);
symbol!(BROOM, "sorta-clean", "M8 2V7M4.5 7H11.5L12.5 13.5H3.5L4.5 7ZM6.5 10.5V13.5M9.5 10.5V13.5");
symbol!(
    LETTERS,
    "sorta-case",
    "M2 12.5L5 4L8 12.5M3 9.75H7M13.5 7.5V12.5M13.5 10A2 2.25 0 1 1 9.5 10A2 2.25 0 1 1 13.5 10"
);
symbol!(LABEL, "sorta-tag", "M2.5 2.5H8L13.5 8L8 13.5L2.5 8ZM5.6 5.5V5.6");
symbol!(PROMPT, "sorta-run", "M2.5 3H13.5V13H2.5V3ZM5 6.25L7 8L5 9.75M8.5 10H11");
symbol!(NO_LABEL, "sorta-untag", "M2.5 2.5H8L13.5 8L8 13.5L2.5 8ZM6 8H10");
symbol!(ZIP, "sorta-zip", "M3.5 2.5H12.5V13.5H3.5ZM8 3V4M8 6V7M8 9V10M7 12H9");
symbol!(pub(super) HOLD, "sorta-leave", "M6 4V12M10 4V12");

fn ask_icon(ask: Ask) -> &'static Icon {
    match ask.field() {
        "Name" => &glyphs::CURSOR_TEXT,
        "Type" => &glyphs::FILE,
        "Age" => &glyphs::CLOCK,
        "Size" => &SCALE,
        "Website" => &GLOBE,
        "Text inside" => &glyphs::FILE_TEXT,
        "Is an extra copy" => &glyphs::COPY,
        "Files inside" => &glyphs::FILE,
        "Is empty" => &glyphs::FOLDER,
        "Tag" => &LABEL,
        _ => &glyphs::CHECK,
    }
}

fn act_icon(act: Act) -> &'static Icon {
    match act {
        Act::CleanUp => &BROOM,
        Act::Replace => &SWAP,
        Act::Rename => &super::PENCIL,
        Act::Case => &LETTERS,
        Act::Convert => &TURN,
        Act::Move => &glyphs::FOLDER,
        Act::Trash => &super::TRASH,
        Act::Copy => &glyphs::COPY,
        Act::Run => &PROMPT,
        Act::Tag => &LABEL,
        Act::Untag => &NO_LABEL,
        Act::Compress => &ZIP,
        Act::Leave => &HOLD,
    }
}

// The search

fn idea_words(idea: &Idea) -> String {
    match idea.ask {
        ask if !ask.takes_text() => tr(ask.field()).to_owned(),
        ask if ask.field() == "Age" || ask.field() == "Size" => format!("{} {}", capital(tr(ask.words())), idea.text),
        ask => format!("{} {} {}", tr(ask.field()), tr(ask.words()), idea.text),
    }
}

fn capital(words: &str) -> String {
    let mut chars = words.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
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
        .label(t!("Search for files"))
        .placeholder(if rule.is_blank() {
            t!("Find files, or type a rule: pdfs older than 30 days to Trash\u{2026}")
        } else {
            t!("Add another condition\u{2026}")
        })
        .leading_icon(&glyphs::SEARCH)
        .height(SEARCH)
        .width(None)
        .spans(rule.lit().iter().map(|part| Span::new(part.start, part.end).color(k.c.text_accent)).collect::<Vec<_>>())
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
            if event.key == Key::Tab && !app.rule.completions.is_empty() {
                app.take_completion(0);
                tx.focus("rule-search", false);
                return true;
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
            app.rule.picked = match app.rule.picked {
                NONE if step == 1 => 0,
                NONE => count - 1,
                picked => (picked + step) % count,
            };
            app.try_rule();
            true
        });
    let field = if rule.query.text.is_empty() { field } else { field.clear_button() };
    let field = field.on_action(|app: &mut App, tx: &mut Tx| {
        app.clear_search();
        tx.focus("rule-search", false);
    });
    let field = field.quiet(k).key("rule-search");
    let ideas = rule.ideas.iter().enumerate().map(|(i, idea)| idea_line(k, i, idea, i == rule.picked));
    let ideas = (!rule.ideas.is_empty()).then(|| {
        let list = col().w_full().key("ideas").role("listbox").label(t!("What it can mean")).children(ideas);
        list.padding(4.0).radius(k.radius.lg).border(1.0, k.c.border_muted)
    });
    let hints = (!rule.completions.is_empty()).then(|| completions(app, k));
    let unused = rule.not_understood();
    let unused = (!unused.is_empty()).then(|| {
        let words = t!("Not used: {words}", words = unused.join(tr(", ")));
        small(k, words).wrap().px(10.0).role("status").key("said-unused")
    });
    let parts = super::parts::row_of(app, k, Host::Rule);
    let elsewhere = rule.typed.as_ref().and_then(|typed| typed.elsewhere.clone());
    let elsewhere = elsewhere.map(|why| small(k, why).wrap().px(10.0).role("status").key("said-elsewhere"));
    let column = col().w_full().gap(8.0).child(field).child_if(hints).child_if(parts).child_if(elsewhere);
    column.child_if(unused).child_if(ideas)
}

/// The folders, websites or tags that would finish the word at the end of the box.
fn completions(app: &App, k: &Kit) -> El {
    let words = app.rule.completions.iter().enumerate().map(|(i, completion)| {
        let symbol = match completion.slot {
            Slot::Folder => &glyphs::FOLDER_OPEN,
            Slot::Site => ask_icon(Ask::From),
            Slot::Tag => ask_icon(Ask::Tagged),
        };
        row()
            .h(26.0)
            .px(8.0)
            .gap(6.0)
            .center_y()
            .radius(k.radius.md)
            .border(1.0, k.c.border_muted)
            .hover_fill(k.c.hover)
            .role("button")
            .label(completion.word.clone())
            .on_press(move |app: &mut App, tx: &mut Tx| {
                app.take_completion(i);
                tx.focus("rule-search", false);
            })
            .key(format!("finish:{i}"))
            .child(icon(symbol, 14.0).color(k.c.icon_muted))
            .child(small(k, completion.word.clone()).color(k.c.text_base).truncate().max_w(220.0))
    });
    let key = small(k, "\u{21e5}").color(k.c.text_faint).a11y_hidden();
    row().w_full().gap(6.0).center_y().flex_wrap().key("finish").children(words).child(key)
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
        .label(t!("New name for {name}", name = file_name(file)))
        .placeholder(t!("The proposed name"))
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
        .quiet(k)
        .key("typed-name");
    Some(row().w_full().gap(6.0).center_y().child(input.grow(1.0).min_w(0.0)).child(small(k, typed.ending.clone())))
}

fn hit(app: &App, k: &Kit, hit: &Hit, look: Look) -> El {
    let rule = &app.rule;
    let path = rule.root.join(&hit.file).to_string_lossy().into_owned();
    let ticked = rule.is_ticked(&hit.file);
    let called = if rule.all { app.in_folder(&hit.file) } else { hit.file.clone() };
    let check = (hit.changes && !rule.template).then(|| {
        let file = hit.file.clone();
        Checkbox::new(ticked)
            .label(t!("Do it to {name}", name = called))
            .hide_label()
            .on_toggle(move |app: &mut App| app.tick_file(&file))
            .build(k)
            .key(format!("tick:{}", hit.file))
    });
    // A faint tint and no other ink, so the new names stay what the eye goes to. It also shows spaces.
    let start = called.len() - file_name(&hit.file).len();
    let mark =
        |range: Range<usize>| Span::new(start + range.start, start + range.end).bg(k.c.text_base.alpha(0.1), 0.0);
    let found: Vec<Span> = rule.found(file_name(&hit.file)).into_iter().map(mark).collect();
    let name = label(k, called.clone()).spans(found).truncate_middle().shrink();
    let name = if ticked { name } else { name.color(k.c.text_faint) };
    let to = typed_name(app, k, &hit.file).or_else(|| {
        let to = hit.to.as_ref()?;
        let arrow = icon(&glyphs::ARROW_RIGHT, 12.0).color(if ticked { k.c.icon_accent } else { k.c.icon_muted });
        let ink = if ticked { k.c.text_muted } else { k.c.text_faint };
        let to = text(to.clone()).font(k.ty.small).color(ink).truncate_middle().shrink().min_w(0.0);
        let typed = rule.names.contains_key(&hit.file).then(|| small(k, t!("Typed")).color(k.c.text_faint));
        Some(row().w_full().gap(5.0).center_y().child(arrow).child(to).child_if(typed))
    });
    let note = hit.note.as_ref().map(|note| small(k, note.clone()).color(k.c.text_faint).truncate().shrink());
    let words = col().grow(1.0).min_w(0.0).gap(1.0).child(name).child_if(to).child_if(note);
    let end = match look {
        Look::Kept => Some(folder::kept(k)),
        Look::Copy(group) => {
            let (group, file) = (group.to_owned(), hit.file.clone());
            let keep = Button::new(t!("Keep")).variant(ButtonVariant::GhostMuted);
            let keep = keep.on_press(move |app: &mut App| app.keep_copy(&group, &file)).build(k);
            Some(keep.help(t!("Keep this one instead")).key(format!("keep:{}", hit.file)))
        }
        Look::Plain | Look::Quiet => rule.can_type().then(|| {
            let file = hit.file.clone();
            IconButton::new(&super::PENCIL)
                .variant(IconButtonVariant::GhostMuted)
                .help(t!("Type a name for this file"))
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
        let more = Button::new(t!("Show {files} more", files = rows::files(more.min(PAGE))))
            .variant(ButtonVariant::GhostMuted);
        row().child(more.on_press(|app: &mut App| app.rule.shown += PAGE).build(k).key("rule-more"))
    });
    col().w_full().child(title.pb(4.0)).children(lines).child_if(more)
}

/// Files that are the same, with the one that stays on top. `optional` asks for those that may be there on
/// purpose instead of the clear extras. The files of copied folders aren't listed again.
fn copies(app: &App, k: &Kit, preview: &Preview, optional: bool) -> (Vec<El>, usize) {
    let in_folders: HashSet<&str> =
        preview.plan.folder_copies.iter().flat_map(|copy| &copy.files).map(String::as_str).collect();
    let groups = preview.plan.duplicate_groups.iter().filter_map(|group| {
        let others: Vec<&Hit> = preview
            .hits
            .iter()
            .filter(|one| one.optional == optional && one.file != group.keeper && group.members.contains(&one.file))
            .filter(|one| !in_folders.contains(one.file.as_str()))
            .collect();
        (!others.is_empty()).then_some((group, others))
    });
    let groups: Vec<_> = groups.collect();
    let count = groups.len();
    let lines = groups.into_iter().take(app.rule.shown).map(|(group, others)| {
        let kept = Hit { file: group.keeper.clone(), to: None, note: None, changes: false, optional: false };
        let others = others
            .into_iter()
            .map(|one| hit(app, k, one, if one.changes { Look::Copy(&group.id) } else { Look::Quiet }));
        let others: Vec<El> = others.collect();
        let kind = if optional { "also" } else { "same" };
        let others = col().w_full().pl(28.0).children(others);
        col().w_full().pb(8.0).key(format!("{kind}:{}", group.id)).child(hit(app, k, &kept, Look::Kept)).child(others)
    });
    (lines.collect(), count)
}

/// A folder that is a copy of another one, on one line. Its files are below it when it is open.
fn copied_folder(app: &App, k: &Kit, preview: &Preview, copy: &FolderCopy) -> El {
    let rule = &app.rule;
    let ticked = copy.files.iter().filter(|file| rule.is_ticked(file)).count();
    let open = rule.open_copies.contains(&copy.folder);
    let title = rows::copied_folder_title(copy);
    let detail = rows::copied_folder_detail(copy, copy.files.len());
    let changes = !rule.template && preview.hits.iter().any(|one| one.changes);
    let check = changes.then(|| {
        let files = copy.files.clone();
        Checkbox::new(ticked == files.len())
            .indeterminate(ticked > 0 && ticked < files.len())
            .label(t!("Do it to {name}", name = copy.folder))
            .hide_label()
            .on_toggle(move |app: &mut App| app.tick_these(&files))
            .build(k)
            .key(format!("tick-folder:{}", copy.folder))
    });
    let folder = copy.folder.clone();
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(label(k, title.clone()).truncate_middle())
        .child(small(k, detail.clone()));
    let head = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .center_y()
        .role("button")
        .focusable(true)
        .expanded(open)
        .label(format!("{title}, {detail}"))
        .on_press(move |app: &mut App| {
            if !app.rule.open_copies.remove(&folder) {
                app.rule.open_copies.insert(folder.clone());
            }
        })
        .key(format!("folder-copy:{}", copy.folder))
        .child(icon(if open { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_RIGHT }, 16.0).color(k.c.icon_muted))
        .child(folder::symbol(k, GroupIcon::CopiedFolder, copy.files.len(), false, false))
        .child(words);
    let line = row()
        .w_full()
        .min_h(LINE)
        .px(8.0)
        .py(5.0)
        .gap(10.0)
        .center_y()
        .radius(k.radius.md)
        .hover_fill(k.c.hover)
        .role("listitem")
        .child_if(check)
        .child(head);
    let files = open.then(|| {
        let gone = preview.hits.iter().filter(|one| copy.files.contains(&one.file));
        let gone = gone.map(|one| hit(app, k, one, Look::Plain));
        let stay = copy.differ.iter().map(|file| {
            let note = Some(t!("Different, so it stays").to_owned());
            let stays = Hit { file: file.clone(), to: None, note, changes: false, optional: false };
            hit(app, k, &stays, Look::Quiet)
        });
        let lines: Vec<El> = gone.chain(stay).take(rule.shown).collect();
        col().w_full().pl(28.0).children(lines)
    });
    col().w_full().child(line).child_if(files)
}

/// Whether some of the same files are in more than one of the folders.
fn in_several(app: &App, preview: &Preview) -> bool {
    let rule = &app.rule;
    let names: Vec<String> = rule.folders_searched.iter().map(|(_, root)| root.clone()).collect();
    let mut groups = preview.plan.duplicate_groups.iter();
    rule.all
        && groups.any(|group| {
            let mut owners = group.members.iter().map(|member| sorta_core::owner(&names, member));
            let first = owners.next();
            owners.any(|owner| Some(owner) != first)
        })
}

/// Which folder's copies to keep. None is picked until someone does.
fn keep_select(app: &App) -> Select {
    let rule = &app.rule;
    let folders: Vec<_> = rule.folders_searched.iter().map(|(path, _)| path.clone()).collect();
    let none = SelectOption::new("", t!("Ask me for each"));
    let options = folders
        .iter()
        .enumerate()
        .map(|(i, path)| SelectOption::new(i.to_string(), file_name(&path.to_string_lossy()).to_owned()));
    let selected = rule.keep.as_ref().and_then(|keep| folders.iter().position(|path| path == keep));
    Select::options("rule-keep-folder", std::iter::once(none).chain(options))
        .label(t!("Keep the one in"))
        .current(Some(&selected.map_or_else(String::new, |i| i.to_string())))
        .open_state(&rule.keep_menu, |app: &mut App| &mut app.rule.keep_menu)
        .on_choose(move |app: &mut App, value, _| {
            let folder = value.parse::<usize>().ok().and_then(|i| folders.get(i).cloned());
            app.keep_folder(folder);
        })
}

/// What the preview shows for rules about extra copies: copied folders, then the clear extras, and last what may
/// be there on purpose.
fn same_files(app: &App, k: &Kit, preview: &Preview, head: El) -> El {
    let folders: Vec<El> = preview.plan.folder_copies.iter().map(|copy| copied_folder(app, k, preview, copy)).collect();
    let (sure, sure_count) = copies(app, k, preview, false);
    let (also, also_count) = copies(app, k, preview, true);
    let shown = app.rule.shown;
    let open = preview.plan.folder_copies.iter().filter(|copy| app.rule.open_copies.contains(&copy.folder));
    let inside = open.map(|copy| {
        let gone = preview.hits.iter().filter(|one| copy.files.contains(&one.file)).count();
        gone + copy.differ.len()
    });
    let longest = inside.fold(sure_count.max(also_count), usize::max);
    let more = longest.saturating_sub(shown);
    let more = (more > 0).then(|| {
        let more = Button::new(t!("Show {files} more", files = rows::files(more.min(PAGE))))
            .variant(ButtonVariant::GhostMuted);
        row().child(more.on_press(|app: &mut App| app.rule.shown += PAGE).build(k).key("rule-more"))
    });
    let also = (also_count > 0).then(|| {
        let why = if app.rule.all {
            t!("Not picked, as they may be needed where they are.")
        } else {
            t!("Not picked, as they may be needed where they are. A saved rule leaves them.")
        };
        col()
            .w_full()
            .pt(12.0)
            .key("rule-also")
            .child(col().w_full().px(8.0).pb(4.0).child(label(k, t!("Also identical"))).child(muted(k, why).wrap()))
            .children(also)
    });
    let keep = in_several(app, preview).then(|| {
        let words = small(k, t!("Keep the one in")).color(k.c.text_base);
        let row = row().w_full().px(8.0).py(4.0).gap(8.0).center_y().child(words);
        row.child(keep_select(app).build_trigger(k)).key("rule-keep")
    });
    col().w_full().child(head.pb(4.0)).child_if(keep).children(folders).children(sure).child_if(also).child_if(more)
}

fn found(app: &App, k: &Kit, preview: &Preview) -> El {
    let rule = &app.rule;
    let name = file_name(&rule.root.to_string_lossy()).to_owned();
    let count = preview.hits.len();
    let groups = &preview.plan.duplicate_groups;
    let sure = preview.hits.iter().filter(|hit| !hit.optional).count();
    let asks_copies = rule.lines.iter().any(|line| line.ask == Ask::ExtraCopy);
    let name = if rule.all { t!("All folders").to_owned() } else { name };
    let title = match count {
        _ if preview.everything && rule.folders => {
            t!("{files} in {folder}", files = rows::count_items(0, count), folder = name)
        }
        _ if preview.everything => t!("{files} in {folder}", files = rows::files(count), folder = name),
        0 => String::new(),
        _ if !groups.is_empty() => {
            let bytes = preview.plan.operations.iter().filter(|op| !op.optional).map(|op| op.size).sum();
            match sure {
                0 if rule.all => tn!(
                    groups.len(),
                    "1 file that is in more than one place",
                    "{n} files that are in more than one place"
                ),
                0 => t!("Nothing here is clearly an extra copy").to_owned(),
                _ => tn!(sure, "1 extra copy, {size}", "{n} extra copies, {size}", size = rows::size(bytes)),
            }
        }
        // Nothing says yet what happens to them, or a template, which does nothing by itself.
        _ if rule.template || !preview.hits.iter().any(|hit| hit.changes) => {
            if rule.folders {
                tn!(count, "1 folder fits", "{n} folders fit")
            } else {
                tn!(count, "1 file fits", "{n} files fit")
            }
        }
        _ => what_will_happen(preview, rule),
    };
    let mut list = col().w_full().gap(16.0);
    if count > 0 {
        let changing = preview.plan.operations.iter().filter(|op| !op.optional).count();
        let chosen = preview.plan.operations.iter().filter(|op| !op.optional && rule.is_ticked(&op.source)).count();
        let all = (preview.hits.iter().any(|hit| hit.changes && !hit.optional) && !rule.template && rule.is_said())
            .then(|| {
                // Not by what was unticked, which can name files that the rule has since stopped taking.
                Checkbox::new(chosen == changing)
                    .indeterminate(chosen > 0 && chosen < changing)
                    .label(t!("All of them"))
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
            same_files(app, k, preview, head)
        };
        list = list.child(list_of_files.key("rule-matches"));
    } else if asks_copies && preview.settled.is_empty() && preview.stayed.is_empty() {
        let nothing = centered_under(
            k,
            drawings::twins(92.0).mb(4.0),
            t!("No extra copies"),
            t!("Every file here is different."),
        );
        list = list.child(nothing.pt(48.0).key("rule-nothing"));
    } else {
        let why = if !preview.stayed.is_empty() {
            t!("Nothing will change.").to_owned()
        } else if preview.settled.is_empty() {
            t!("Nothing in {folder} fits now. The rule can still wait for new files.", folder = name)
        } else if !rule.stays() {
            let done = match rule.folders {
                true => t!("Nothing left to do. Every folder that fits is in its place."),
                false => t!("Nothing left to do. Every file that fits is in its place."),
            };
            done.to_owned()
        } else {
            t!("Nothing to rename. Every name already looks like that.").to_owned()
        };
        list = list.child(muted(k, why).wrap().px(8.0).key("rule-nothing"));
    }
    for (folder, why) in &preview.left_out {
        let said = t!("{names} left out: {reason}", names = folder, reason = why);
        list = list.child(muted(k, said).wrap().px(8.0).key(format!("left-out:{folder}")));
    }
    let stays = preview.stayed.len() + preview.settled.len();
    if stays > 0 {
        let open = rule.settled_open;
        let said = tn!(stays, "1 stays", "{n} stay");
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
            .focusable(true)
            .label(said.clone())
            .expanded(open)
            .on_press(|app: &mut App| app.rule.settled_open = !app.rule.settled_open)
            .key("rule-settled")
            .child(icon(arrow, 16.0).color(k.c.icon_muted))
            .child(small(k, said));
        list = list.child(if open {
            // Those with something in the way come first, as the others are fine as they are.
            let why = if rule.stays() { t!("Already has that name") } else { t!("Already in place") };
            let settled = preview.settled.iter().map(|file| {
                let note = Some(why.to_owned());
                Hit { file: file.clone(), to: None, note, changes: false, optional: false }
            });
            let lines = preview.stayed.iter().cloned().chain(settled).take(rule.shown);
            let lines = lines.map(|one| hit(app, k, &one, Look::Quiet)).collect();
            group(k, head, lines, stays)
        } else {
            head
        });
    }
    list
}

/// How many files the list will change, and in which way. Those that are unticked stay out.
fn what_will_happen(preview: &Preview, rule: &RuleEditor) -> String {
    let ops = || preview.plan.operations.iter().filter(|op| !op.optional);
    let count = ops().filter(|op| rule.is_ticked(&op.source)).count();
    if ops().all(|op| op.kind == Change::Rename) {
        tn!(count, "1 will be renamed", "{n} will be renamed")
    } else if ops().all(|op| op.kind == Change::Trash && !op.zip.is_empty()) {
        tn!(count, "1 will be compressed", "{n} will be compressed")
    } else if ops().all(|op| op.kind == Change::Trash) {
        tn!(count, "1 will go to the Trash", "{n} will go to the Trash")
    } else if ops().all(|op| op.kind == Change::Tag) {
        tn!(count, "1 will get a tag", "{n} will get a tag")
    } else {
        tn!(count, "1 will move", "{n} will move")
    }
}

fn results(app: &App, k: &Kit) -> El {
    let rule = &app.rule;
    let list = match (&rule.stuck, &rule.preview) {
        (Some(why), _) => muted(k, why.clone()).wrap().px(8.0).key("rule-stuck"),
        (None, Some(preview)) => found(app, k, preview),
        (None, None) => row().px(8.0).child(Spinner::new().build(k)),
    };
    col().w_full().child(list)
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
        .help(t!("Remove \u{201c}{what}\u{201d}", what = what))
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
        .on_press(move |app: &mut App| app.rule.toggle_menu(menu))
        .build(k)
        .key(format!("{key}-trigger"))
}

fn words_select(line: &Line, folders: bool) -> Select {
    let key = line.key.clone();
    let chosen = line.key.clone();
    let options: Vec<_> = line
        .ask
        .others()
        .filter(|ask| ask.fits(folders))
        .map(|ask| SelectOption::new(ask.words(), tr(ask.words())))
        .collect();
    let ask = line.ask;
    Select::options(format!("how-{}", line.key), options)
        .label(t!("{field}: how to compare", field = tr(line.ask.field())))
        .placement(Placement::BottomStart)
        .current(Some(line.ask.words()))
        .open_state(&line.menu, move |app: &mut App| app.rule.line_menu(&key))
        .on_choose(move |app: &mut App, id, _| {
            if let Some(ask) = ask.others().find(|ask| ask.words() == id) {
                app.change_ask(&chosen, ask);
            }
        })
}

fn condition(k: &Kit, asked: &Line, folders: bool) -> El {
    let (ask, key) = (asked.ask, asked.key.clone());
    let field = text(tr(ask.field())).font(k.ty.ui_medium).color(k.c.text_base);
    let removes = key.clone();
    let remove = remover(k, tr(ask.field()), format!("remove-{key}"), move |app| app.remove_line(&removes));
    if !ask.takes_text() {
        return line(k, ask_icon(ask), field, Some(remove)).key(format!("line:{key}"));
    }
    let input = TextInput::new(&asked.edit)
        .label(format!("{} {}", tr(ask.field()), tr(ask.words())))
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
    let how = (!ask.words().is_empty()).then(|| words_select(asked, folders).build_trigger(k));
    // "not opened for" is long, and what is typed after it needs the room.
    let column = if ask == Ask::Unused { FIELD - 34.0 } else { FIELD + longer().0 };
    let content = row()
        .gap(2.0)
        .center_y()
        .child(row().w(column).min_w(column).child(field))
        .child_if(how)
        .child(input.grow(1.0).min_w(0.0))
        .child_if(crate::scrub::number(ask, &asked.edit.text).map(|_| handle(k, ask, &key)));
    let line = line(k, ask_icon(ask), content, Some(remove)).key(format!("line:{key}"));
    let age = folders && ask.field() == "Age";
    if ask != Ask::Unused && !age {
        return line;
    }
    // Only a Mac notes every file that someone opens.
    let counts = if age {
        t!("Counted from when anything inside was last added or changed.")
    } else if cfg!(target_os = "macos") {
        t!("Since it came, changed or was opened.")
    } else {
        t!("Since the last change. Opening may not count.")
    };
    col().w_full().gap(4.0).key(format!("line:{key}:note")).child(line).child(small(k, counts).wrap().px(10.0))
}

/// Beside a number: drag it sideways, or press the arrow keys on it, and the files follow.
fn handle(k: &Kit, ask: Ask, key: &str) -> El {
    let (dragged, stepped) = (key.to_owned(), key.to_owned());
    IconButton::new(&super::SIDEWAYS)
        .variant(IconButtonVariant::GhostMuted)
        .help(t!("Drag to change the number"))
        .build(k)
        .key(format!("scrub-{key}"))
        .cursor(Cursor::ResizeEw)
        // Narrow, so that the whole of "12 months" still shows beside it.
        .w(20.0)
        .min_w(20.0)
        .on_drag(move |app: &mut App, drag: &mut Drag, _| {
            let Some(line) = app.rule.line_mut(&dragged) else { return };
            if drag.phase == Phase::Down {
                drag.data = crate::scrub::number(ask, &line.text).unwrap_or_default();
            }
            let steps = if drag.cancelled { 0 } else { (drag.dx / crate::scrub::STEP).round() as i32 };
            app.scrub(&dragged, ask, drag.data, steps);
        })
        .on_key(move |app: &mut App, event: &KeyEvent, _| {
            let steps = match event.key {
                Key::Right | Key::Up => 1,
                Key::Left | Key::Down => -1,
                _ => return false,
            };
            let Some(from) = app.rule.line_mut(&stepped).and_then(|line| crate::scrub::number(ask, &line.text)) else {
                return false;
            };
            app.scrub(&stepped, ask, from, steps);
            true
        })
}

/// What the rule is called. It looks like a title until someone clicks it to type another one.
fn name(app: &App, k: &Kit) -> El {
    let usual = app.rule.place().map(|_| app.rule.usual_title());
    let field = TextInput::new(&app.rule.title)
        .plain()
        .label(t!("Name of the rule"))
        .placeholder(usual.unwrap_or_else(|| t!("Name this rule").to_owned()))
        .width(None)
        .on_edit(|app: &mut App| &mut app.rule.title)
        .on_change(|app: &mut App, _| app.rule.note = None)
        .on_submit(|app: &mut App, _| app.enter_rule())
        .build(k)
        .key("rule-name");
    let pencil = icon(&super::PENCIL, 16.0).color(k.c.icon_muted);
    row().w_full().mb(-6.0).center_y().child(pencil).child(field.grow(1.0).min_w(0.0))
}

/// A question with two answers side by side.
fn pick(k: &Kit, name: &str, on: bool, key: &str, act: impl Fn(&mut App) + 'static) -> El {
    let (fill, ink) = (k.c.text_base.alpha(0.1), if on { k.c.text_base } else { k.c.text_muted });
    Button::new(name.to_owned())
        .variant(ButtonVariant::GhostMuted)
        .skin_with(move |skin| if on { skin.fill(fill).ink(ink) } else { skin.ink(ink) })
        .pressed(on)
        .on_press(act)
        .build(k)
        .key(key.to_owned())
}

fn which_files(app: &App, k: &Kit) -> El {
    let rule = &app.rule;
    let empty = rule.lines.is_empty().then(|| {
        let hint = t!("Search for files, or add a condition.");
        row().w_full().h(LINE).px(10.0).center_y().child(small(k, hint))
    });
    let set_any = |any| {
        move |app: &mut App| {
            app.rule.any = any;
            app.try_rule();
        }
    };
    // One condition has nothing to choose between.
    let fit = (rule.lines.len() > 1 || rule.any).then(|| {
        row().gap(2.0).child(pick(k, t!("All fit"), !rule.any, "fit-all", set_any(false))).child(pick(
            k,
            t!("Any fits"),
            rule.any,
            "fit-any",
            set_any(true),
        ))
    });
    let deep = Checkbox::new(rule.subfolders)
        .label(t!("Include subfolders"))
        .on_toggle(App::toggle_rule_subfolders)
        .build(k)
        .key("rule-subfolders")
        .help(if !rule.stays() {
            t!("Projects and the folders that your rules fill are left alone.")
        } else {
            t!("Projects are left alone.")
        });
    let about = |folders| move |app: &mut App| app.set_rule_folders(folders);
    let what = row()
        .gap(2.0)
        .center_y()
        .child(title(k, t!("Which")).pr(6.0))
        .child(pick(k, t!("Files"), !rule.folders, "about-files", about(false)))
        .child(pick(k, t!("Folders"), rule.folders, "about-folders", about(true)));
    let head = row().w_full().h(26.0).center_y().child(what).child(row().grow(1.0)).child_if(fit);
    let foot =
        row().w_full().gap(8.0).center_y().child(opens(app, k, t!("Condition"), "add-condition", Open::Conditions));
    col()
        .w_full()
        .gap(6.0)
        .child(head)
        .child_if(empty)
        .children(rule.lines.iter().map(|line| condition(k, line, rule.folders)))
        .child(foot.child(row().grow(1.0)).child_if((!rule.folders).then_some(deep)))
        .child_if(rule.folders.then(|| {
            let note = t!("Each folder moves as one piece. Projects, apps and your own home folders stay. Watching doesn't move folders.");
            small(k, note).wrap().px(10.0).key("rule-folders-note")
        }))
}

fn split_select(app: &App) -> Select {
    let options = Split::ALL.map(|split| SelectOption::new(split.label(), tr(split.label())));
    Select::options("rule-split", options)
        .label(t!("Split by"))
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
        .label(t!("Letter case"))
        .placement(Placement::BottomStart)
        .current(app.rule.case.map(Case::as_str))
        .open_state(&app.rule.case_menu, |app: &mut App| &mut app.rule.case_menu)
        .on_choose(|app: &mut App, id, _| {
            app.rule.case = rename::CASES.iter().map(|(case, _)| *case).find(|case| case.as_str() == id);
            app.try_rule();
        })
}

fn convert_select(app: &App) -> Select {
    let options = Format::ALL.map(|format| SelectOption::new(format.ending(), format.name()));
    Select::options("rule-convert", options)
        .label(t!("Convert pictures to"))
        .placement(Placement::BottomStart)
        .current(app.rule.convert.map(Format::ending))
        .open_state(&app.rule.convert_menu, |app: &mut App| &mut app.rule.convert_menu)
        .on_choose(|app: &mut App, id, _| {
            app.rule.convert = Format::parse(id);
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

/// Which way a line renames. Another line can't be the same way.
fn way_select(app: &App, act: Act) -> Option<Select> {
    let i = Act::NAMING.iter().position(|one| *one == act)?;
    let offered = Act::NAMING.into_iter().filter(|one| *one == act || !app.rule.has(*one));
    let options: Vec<_> =
        offered.filter_map(|one| one.way().map(|way| SelectOption::new(one.key(), tr(way)))).collect();
    let select = Select::options(format!("way-{}", act.key()), options)
        .label(t!("Rename"))
        .placement(Placement::BottomStart)
        .current(Some(act.key()))
        .open_state(&app.rule.way_menus[i], move |app: &mut App| &mut app.rule.way_menus[i])
        .on_choose(move |app: &mut App, id, tx| {
            let Some(other) = Act::NAMING.into_iter().find(|one| one.key() == id && *one != act) else { return };
            app.set_act(act, false);
            app.set_act(other, true);
            if let Some(field) = other.field() {
                tx.focus(field, true);
            }
        });
    Some(select)
}

fn act(app: &App, k: &Kit, act: Act) -> El {
    let rule = &app.rule;
    let verb = |words: &str| text(words.to_owned()).font(k.ty.ui_medium).color(k.c.text_base);
    let mut content = row().gap(2.0).center_y();
    if let Some(way) = way_select(app, act) {
        content = content.child(verb(t!("Rename"))).child(way.build_trigger(k));
    }
    let note = |words: &str| small(k, words.to_owned()).wrap().pl(10.0);
    let mut below = None;
    let content = match act {
        Act::Move | Act::Compress => {
            let folder = TextInput::new(&rule.folder)
                .label(t!("Folder"))
                .placeholder(if rule.stays() { t!("the same folder") } else { t!("Folder name") })
                .on_edit(|app: &mut App| &mut app.rule.folder);
            let choose = IconButton::new(&glyphs::FOLDER_OPEN)
                .variant(IconButtonVariant::GhostMuted)
                .help(t!("Choose a folder, here or anywhere else"))
                .on_press(|_: &mut App, tx: &mut Tx| {
                    let options =
                        FileDialogOptions { title: t!("Choose where the files go").into(), ..Default::default() };
                    tx.open_folder(options, |app: &mut App, answer, _| match answer {
                        Ok(Some(path)) => app.choose_place(&path),
                        Ok(None) => {}
                        Err(e) => app.notice = Some(t!("Couldn't open the folder picker: {error}", error = e)),
                    });
                })
                .build(k)
                .key("choose-place");
            // Next to the folder there would be no room for a longer path.
            let refused = app.rule.refused_in(&rule.folder.text).map(|why| warning(k, why));
            let zipped = (act == Act::Compress)
                .then(|| note(t!("A zip with this name. The files go to the Trash, so Undo can bring them back.")));
            let split = row().child(split_select(app).build_trigger(k));
            below = Some(col().w_full().child(split).child_if(refused).child_if(zipped));
            let words = if act == Act::Compress { t!("Compress into") } else { t!("Move to") };
            content.child(verb(words)).child(part(k, folder, "rule-folder")).child(choose)
        }
        Act::Rename => {
            let name = rename::pieces(k, &rule.name)
                .placeholder(t!("Press + for a part, or type"))
                .on_edit(|app: &mut App| &mut app.rule.name.edit);
            let parts = IconButton::new(&glyphs::PLUS)
                .variant(IconButtonVariant::GhostMuted)
                .help(t!("Add a part, such as the date"))
                .on_press(|app: &mut App| app.rule.toggle_menu(Open::Parts))
                .build(k)
                .key("add-part-trigger");
            content.child(part(k, name, "rule-pattern")).child(parts)
        }
        Act::Replace => {
            let Some(swap) = &rule.replace else { return row() };
            let find = TextInput::new(&swap.find).label(t!("Text to replace")).placeholder("IMG_");
            let find = find.on_edit(|app: &mut App| &mut app.rule.replace.get_or_insert_default().find);
            let with = TextInput::new(&swap.with).label(t!("Replace with")).placeholder(t!("nothing"));
            let with = with.on_edit(|app: &mut App| &mut app.rule.replace.get_or_insert_default().with);
            let regex = Checkbox::new(swap.regex).label(tr(rename::REGEX)).on_toggle(|app: &mut App| {
                if let Some(swap) = &mut app.rule.replace {
                    swap.regex = !swap.regex;
                }
                app.try_rule();
            });
            let regex = regex.build(k).key("rule-regex").help(tr(rename::REGEX_HELP));
            below = Some(row().pl(10.0).py(2.0).child(regex));
            content.child(part(k, find, "rule-find")).child(muted(k, t!("with"))).child(part(k, with, "rule-with"))
        }
        Act::CleanUp => {
            below = Some(note(t!("\u{201c}Report copy (1)\u{201d} becomes \u{201c}Report\u{201d}.")));
            content
        }
        Act::Case => content.child(case_select(app).build_trigger(k)),
        Act::Convert => {
            below = Some(note(t!("The first picture goes to the Trash, so Undo can bring it back.")));
            content.child(verb(t!("Convert pictures to"))).child(convert_select(app).build_trigger(k))
        }
        Act::Trash => content.child(verb(tr(act.label()))),
        Act::Leave => {
            below = Some(note(t!("These files stay as they are, and the rules below don't get them.")));
            content.child(verb(tr(act.label())))
        }
        Act::Untag => {
            let empty = TextEdit::default();
            let tags =
                TextInput::new(rule.untags.as_ref().unwrap_or(&empty)).label(t!("Tag")).placeholder(t!("Red, Work"));
            let tags = tags.on_edit(|app: &mut App| app.rule.untags.get_or_insert_default());
            content.child(verb(t!("Remove the tag"))).child(part(k, tags, "rule-untag"))
        }
        Act::Tag => {
            let empty = TextEdit::default();
            let tags =
                TextInput::new(rule.tags.as_ref().unwrap_or(&empty)).label(t!("Tag")).placeholder(t!("Red, Work"));
            let tags = tags.on_edit(|app: &mut App| app.rule.tags.get_or_insert_default());
            content.child(verb(t!("Add the tag"))).child(part(k, tags, "rule-tag"))
        }
        Act::Copy => {
            let folder = TextInput::new(rule.copy_to.as_ref().unwrap_or(&rule.folder))
                .label(t!("Copy to"))
                .placeholder(t!("~/Backup"));
            let folder = folder.on_edit(|app: &mut App| app.rule.copy_to.get_or_insert_default());
            let typed = app.rule.copy_to.as_ref().map(|folder| folder.text.as_str());
            below = typed.and_then(|typed| app.rule.refused_in(typed)).map(|why| warning(k, why));
            content.child(verb(t!("Keep a copy in"))).child(part(k, folder, "rule-copy"))
        }
        Act::Run => {
            let hint = if cfg!(windows) { "magick $env:SORTA_FILE out.png" } else { "ocrmypdf \"$1\" \"$1\"" };
            below = Some(note(if cfg!(windows) {
                t!("$env:SORTA_FILE is the file. Undo can't take back what a command did.")
            } else {
                t!("$1 is the file. Undo can't take back what a command did.")
            }));
            let command =
                TextInput::new(rule.run.as_ref().unwrap_or(&rule.folder)).label(t!("Command")).placeholder(hint);
            let command = command.on_edit(|app: &mut App| app.rule.run.get_or_insert_default());
            content.child(verb(t!("Run"))).child(part(k, command, "rule-command"))
        }
    };
    let remove = remover(k, tr(act.way().unwrap_or(act.label())), format!("remove-act:{}", act.key()), move |app| {
        app.set_act(act, false)
    });
    col()
        .w_full()
        .gap(4.0)
        .child(line(k, act_icon(act), content, Some(remove)))
        .child_if(below)
        .key(format!("act:{}", act.key()))
}

/// What is wrong with a line, right under it.
fn warning(k: &Kit, words: String) -> El {
    text(words).font(k.ty.small).color(k.c.danger.fg).wrap().pl(10.0).role("alert").key("rule-refused")
}

fn what_happens(app: &App, k: &Kit) -> El {
    let rule = &app.rule;
    col()
        .w_full()
        .gap(6.0)
        .child(title(k, t!("What happens")).pb(2.0))
        .children(Act::ALL.into_iter().filter(|one| rule.has(*one)).map(|one| act(app, k, one)))
        .child(row().child(opens(app, k, t!("Action"), "add-act", Open::Acts)))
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
            .help(t!("Does this to the files that are here now, and keeps no rule. You can undo it."))
            .on_press(|app: &mut App| app.do_once())
            .build(k)
            .key("rule-once")
    });
    let save = match (rule.template, rule.index) {
        (true, None) if rule.into.is_some() => t!("Add to template"),
        (true, _) => t!("Save template"),
        (_, Some(_)) => t!("Save"),
        _ => t!("Save as rule"),
    };
    let kind = if now { ButtonVariant::default() } else { ButtonVariant::Contrast };
    let save = button(save.into(), kind, "rule-save", App::save_rule);
    let more = (!rule.template && !rule.all).then(|| {
        IconButton::new(&super::MORE)
            .variant(IconButtonVariant::GhostMuted)
            .help(t!("Keep as a template"))
            .on_press(|app: &mut App| app.rule.toggle_menu(Open::More))
            .build(k)
            .key("rule-more-trigger")
    });
    let note = rule.note.filter(|_| error.is_none()).map(|note| small(k, note).role("status").key("rule-note"));
    row()
        .w_full()
        .min_h(52.0)
        .px(16.0)
        .py(10.0)
        .gap(8.0)
        .center_y()
        .child(button(t!("Cancel").into(), ButtonVariant::Ghost, "rule-cancel", App::close_rule))
        .child(row().grow(1.0).min_w(0.0).justify_end().child_if(error).child_if(note))
        .child_if(more)
        // A rule belongs to one folder.
        .children(
            if rule.all {
                [None, once]
            } else if now {
                [Some(save), once]
            } else {
                [once, Some(save)]
            }
            .into_iter()
            .flatten(),
        )
}

/// What the builder is open for.
pub fn heading(app: &App) -> String {
    let owner = file_name(&app.rule.root.to_string_lossy()).to_owned();
    if app.rule.all {
        return t!("All folders").to_owned();
    }
    match app.rule.index {
        None if app.rule.template => {
            let template = app.rule.into.and_then(|into| app.templates.list.get(into));
            template.map_or_else(|| t!("New template").to_owned(), |one| t!("Add a rule to {name}", name = one.title()))
        }
        _ if app.rule.template => t!("Change template").to_owned(),
        Some(_) => t!("Change rule for {folder}", folder = owner),
        None if app.rule.for_now => owner,
        None => t!("New rule for {folder}", folder = owner),
    }
}

pub fn page(app: &App, k: &Kit, width: f32) -> El {
    let form = col()
        .w_full()
        .padding(16.0)
        .gap(18.0)
        .child(name(app, k))
        .child(which_files(app, k))
        .child(what_happens(app, k))
        .role("group")
        .label(app.rule.rule(false).map_or_else(|_| t!("The rule").to_owned(), |rule| rule_sentence(&rule)));
    let tint = k.c.text_base.alpha(0.03);
    let body = if width >= WIDE {
        // As high as its files, or there would be nothing to scroll.
        let found = col().w_full().mx(-8.0).pb(16.0).child(results(app, k));
        let files = col().key("rule-files").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false });
        let left = col().grow(1.0).flex_basis(0.0).min_w(0.0).h_full().px(16.0).pt(12.0).gap(12.0);
        // The names of files need the room more than the rule does.
        let panel = (width * 0.36).clamp(NARROW, PANEL) + longer().1;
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
    for way in Act::NAMING.into_iter().filter(|act| rule.has(*act)).filter_map(|act| way_select(app, act)) {
        way.build_overlay(k, layer);
    }
    for line in rule.lines.iter().filter(|line| !line.ask.words().is_empty()) {
        words_select(line, rule.folders).build_overlay(k, layer);
    }
    if rule.moves || rule.compress {
        split_select(app).build_overlay(k, layer);
    }
    if rule.case.is_some() {
        case_select(app).build_overlay(k, layer);
    }
    if rule.has(Act::Convert) {
        convert_select(app).build_overlay(k, layer);
    }
    if rule.all {
        keep_select(app).build_overlay(k, layer);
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
            let mut menu = menu("add-condition", t!("Add a condition"));
            for ask in Ask::FIRST.into_iter().filter(|ask| ask.fits(rule.folders)) {
                let add = move |app: &mut App, tx: &mut Tx| {
                    let key = app.add_ask(ask);
                    tx.focus(key, true);
                };
                let item = MenuItem::new(tr(ask.field())).key(format!("ask-{}", ask.field())).icon(ask_icon(ask));
                menu = menu.item(item.on_select_tx(add));
            }
            menu.build_overlay(k, layer);
        }
        Open::Acts => {
            let mut menu = menu("add-act", t!("Add an action"));
            for (i, acts) in [&Act::USUAL[..], &Act::RARE[..]].into_iter().enumerate() {
                // Renaming is offered as long as there is another way to do it.
                let next = |act: Act| {
                    let ways = if act == Act::Rename { &Act::NAMING[..] } else { std::slice::from_ref(&act) };
                    ways.iter().copied().find(|act| !rule.has(*act) && rule.allows(*act))
                };
                let offered: Vec<(Act, Act)> =
                    acts.iter().filter_map(|act| next(*act).map(|next| (*act, next))).collect();
                if i > 0 && !offered.is_empty() {
                    menu = menu.separator();
                }
                for (entry, act) in offered {
                    let add = move |app: &mut App, tx: &mut Tx| {
                        app.set_act(act, true);
                        if let Some(field) = act.field() {
                            tx.focus(field, true);
                        }
                    };
                    let item =
                        MenuItem::new(tr(entry.label())).key(format!("add-{}", entry.key())).icon(act_icon(entry));
                    menu = menu.item(item.on_select_tx(add));
                }
            }
            menu.build_overlay(k, layer);
        }
        Open::Parts => {
            let mut menu = menu("add-part", t!("Parts of the name")).placement(Placement::BottomEnd);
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
        Open::More => {
            let more = menu("rule-more", t!("Keep as a template")).placement(Placement::TopEnd);
            super::pages::template_items(more, app, "save-as-template", |app, into| {
                app.rule.menu = None;
                app.save_as_template(into);
            })
            .build_overlay(k, layer);
        }
    }
}
