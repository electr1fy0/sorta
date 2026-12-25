//! What each part of a typed sentence became, below the box it is typed in. A part is pressed to change it, to
//! take it out, or to have its words looked for in names instead.
//!
//! In the rule box this opens as a card over the page. In the bar it opens inside the bar, because the bar can
//! be the system's glass, which only ever lies behind what a window draws: a card on top could never be glass.

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row};
use rune_kit::{Button, ButtonVariant, Kit, Popover, TextInput};
use sorta_core::i18n::tr;
use sorta_core::t;

use super::{ChildIf, Quiet, label, small};
use crate::builder::Act;
use crate::parts::{self, Host};
use crate::state::App;
use sorta_words::Ask;
use sorta_words::name_of;
use sorta_words::sentence::{Part, What};

fn key(host: Host) -> &'static str {
    match host {
        Host::Rule => "rule",
        Host::Bar => "jump",
    }
}

fn places(app: &App, host: Host) -> &sorta_words::Spots {
    match host {
        Host::Rule => &app.rule.spots,
        Host::Bar => &app.jump.spots,
    }
}

/// What a part says, as the quiet words before it and what was meant.
fn says(app: &App, host: Host, what: &What) -> (String, String) {
    let plain = |words: &str| (words.to_owned(), String::new());
    match what {
        What::Files(ask @ (Ask::ExtraCopy | Ask::Every | Ask::Empty), _) => (String::new(), tr(ask.field()).to_owned()),
        What::Files(ask, value) => (format!("{} {}", tr(ask.field()), tr(ask.words())), value.clone()),
        What::Places(found, out) => {
            let spots = places(app, host);
            let mut names: Vec<String> =
                found.iter().filter_map(|at| spots.all.get(*at)).map(|spot| name_of(&spot.path)).collect();
            names.dedup();
            let words = if *out { t!("Not in") } else { t!("Look in") };
            (words.to_owned(), names.join(tr(", ")))
        }
        What::MoveTo(folder) => (t!("Move to").to_owned(), sorta_core::shown(folder)),
        What::CopyTo(folder) => (t!("Copy to").to_owned(), sorta_core::shown(folder)),
        What::Trash => (String::new(), tr(Act::Trash.label()).to_owned()),
        What::TagWith(tags) => (t!("Tag").to_owned(), tags.clone()),
        What::RenameTo(pattern) => (t!("Rename").to_owned(), pattern.clone()),
        What::Replace(old, new) => (t!("Replace text").to_owned(), format!("{old} \u{2192} {new}")),
        What::Clean => (String::new(), t!("Clean up").to_owned()),
        What::Case(case) => (t!("Letter case").to_owned(), case.as_str().to_owned()),
        What::Split(split) => (String::new(), tr(split.label()).to_owned()),
        What::Subfolders(true) => plain(t!("Include subfolders")),
        What::Subfolders(false) => plain(t!("Without subfolders")),
        What::Folders => plain(t!("Folders")),
    }
}

fn chip(app: &App, k: &Kit, host: Host, index: usize, part: &Part) -> El {
    let (before, value) = says(app, host, &part.what);
    let open = match host {
        Host::Rule => app.rule.picked_part.part,
        Host::Bar => app.jump.picked_part.part,
    } == Some(index);
    let spoken = format!("{before} {value}");
    let before = (!before.is_empty()).then(|| small(k, before).color(k.c.text_muted));
    let value = (!value.is_empty()).then(|| small(k, value).color(k.c.text_base).truncate().max_w(240.0));
    let line = row().h(26.0).px(8.0).gap(5.0).center_y().radius(k.radius.md).border(1.0, k.c.border_muted);
    let line = if open { line.fill(k.c.pressed) } else { line.hover_fill(k.c.hover) };
    line.role("button")
        .label(spoken.trim().to_owned())
        .focusable(true)
        .press_on_return()
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.open_part(host, index);
            tx.focus("part-edit", false);
        })
        .on_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| escape(app, event, tx, host))
        .key(format!("part-{}:{index}", key(host)))
        .child_if(before)
        .child_if(value)
}

/// The parts in the order in which they were said, or nothing while no part is understood.
pub fn row_of(app: &App, k: &Kit, host: Host) -> Option<El> {
    let parts = app.parts_of(host);
    if parts.is_empty() {
        return None;
    }
    let chips = row().w_full().gap(6.0).center_y().flex_wrap().role("group").label(t!("What the words mean"));
    let each = parts.iter().enumerate().map(|(index, part)| chip(app, k, host, index, part));
    Some(chips.key(format!("parts-{}", key(host))).children(each))
}

fn item(k: &Kit, host: Host, name: &str, key: String, act: impl Fn(&mut App) + 'static) -> El {
    let act = move |app: &mut App, tx: &mut Tx| {
        act(app);
        refocus(host, tx);
    };
    Button::new(name.to_owned()).variant(ButtonVariant::GhostMuted).build(k).on_press(act).key(key)
}

/// The open part of a sentence in a rule, in a card below it.
pub fn overlay(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let host = Host::Rule;
    let Some((index, title, body)) = open(app, k, host) else { return };
    Popover::new("part")
        .label(title.clone())
        .anchor_key(format!("part-{}:{index}", key(host)))
        .open(true)
        .padding(10.0)
        .on_close(move |app: &mut App| app.close_part(host))
        .child(col().w(260.0).gap(8.0).child(label(k, title).truncate()).child(body))
        .build_overlay(k, layer);
}

/// The open part of a sentence in the bar, below the parts.
pub fn inside(app: &App, k: &Kit) -> Option<El> {
    let (_, title, body) = open(app, k, Host::Bar)?;
    Some(body.w_full().pt(2.0).role("group").label(title).key("part-card"))
}

/// What else the open part could be, and how to be rid of it. With it, which part it is and what it says.
fn open(app: &App, k: &Kit, host: Host) -> Option<(usize, String, El)> {
    let (picked, folders, sites, tags) = match host {
        Host::Rule => {
            let rule = &app.rule;
            let sites = rule.sites.as_deref().unwrap_or_default();
            (&rule.picked_part, rule.known_folders.as_slice(), sites, rule.known_tags.as_slice())
        }
        Host::Bar => (&app.jump.picked_part, app.jump.folders.as_slice(), &[][..], &[][..]),
    };
    let (index, part) = picked.part.and_then(|at| Some((at, app.parts_of(host).get(at)?)))?;
    let spots = places(app, host);
    let near: Vec<String> = spots.saved().filter_map(|at| spots.all.get(at)).map(|spot| name_of(&spot.path)).collect();
    let (before, value) = says(app, host, &part.what);
    let title = format!("{before} {value}").trim().to_owned();
    let swappable = parts::swappable(part);
    // In the bar, the box lets the glass through like all that is around it.
    let mut in_box = k.clone();
    if host == Host::Bar {
        in_box.c.bg_base = k.c.text_base.alpha(0.06);
    }
    let field = swappable.then(|| {
        let edit: &TextEdit = &picked.edit;
        TextInput::new(edit)
            .label(title.clone())
            .width(None)
            .on_edit_opt(move |app: &mut App| {
                Some(match host {
                    Host::Rule => &mut app.rule.picked_part.edit,
                    Host::Bar => &mut app.jump.picked_part.edit,
                })
            })
            .on_submit(move |app: &mut App, tx: &mut Tx| {
                let new = match host {
                    Host::Rule => app.rule.picked_part.edit.text.clone(),
                    Host::Bar => app.jump.picked_part.edit.text.clone(),
                };
                app.change_part(host, index, &new);
                refocus(host, tx);
            })
            .on_key_preview(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| escape(app, event, tx, host))
            .quiet(&in_box)
            .key("part-edit")
    });
    let choices = if swappable { parts::choices(&part.what, folders, sites, tags, &near) } else { Vec::new() };
    let choices = choices.into_iter().enumerate().map(|(i, choice)| {
        let new = choice.clone();
        item(k, host, &choice, format!("choice:{i}"), move |app| app.change_part(host, index, &new))
    });
    let choices: Vec<El> = choices.collect();
    let choices = (!choices.is_empty()).then(|| row().w_full().gap(2.0).flex_wrap().children(choices));
    let plain = parts::can_be_plain(part)
        .then(|| item(k, host, t!("Use as a name"), "part-plain".into(), move |app| app.plain_part(host, index)));
    let remove = item(k, host, t!("Remove"), "part-remove".into(), move |app| app.remove_part(host, index));
    let foot = row().w_full().gap(2.0).child_if(plain).child(remove);
    let body = col().gap(8.0).child_if(field.map(|field| col().w(260.0).child(field))).child_if(choices).child(foot);
    Some((index, title, body))
}

/// Escape closes an open part first, and what is around it the next time.
pub fn escape(app: &mut App, event: &KeyEvent, tx: &mut Tx, host: Host) -> bool {
    let picked = match host {
        Host::Rule => app.rule.picked_part.part,
        Host::Bar => app.jump.picked_part.part,
    };
    let closes = event.key == Key::Escape && picked.is_some();
    if closes {
        app.close_part(host);
        refocus(host, tx);
    }
    closes
}

/// Back to the box that the sentence is typed in.
fn refocus(host: Host, tx: &mut Tx) {
    let field = match host {
        Host::Rule => "rule-search",
        Host::Bar => "jump-field",
    };
    tx.focus(field, false);
}
