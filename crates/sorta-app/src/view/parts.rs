//! What each part of a typed sentence became, below the box it is typed in. A part is pressed to change it, to
//! take it out, or to have its words looked for in names instead.

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, icon, row};
use rune_kit::{Button, ButtonVariant, Kit, Popover, TextInput, glyphs};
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
        What::ConvertTo(format) => (t!("Convert to").to_owned(), format.name().to_owned()),
        What::Trash => (String::new(), tr(Act::Trash.label()).to_owned()),
        What::TagWith(tags) => (t!("Tag").to_owned(), tags.clone()),
        What::Untag(tags) => (String::new(), t!("Remove tag {tags}", tags = tags)),
        What::Compress => (String::new(), tr(Act::Compress.label()).to_owned()),
        What::Leave => (String::new(), tr(Act::Leave.label()).to_owned()),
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
    // Read from left to right: where to look, which files, and then what happens to them.
    let rank = |what: &What| match what {
        What::Places(..) => 0,
        What::Files(..) | What::Folders | What::Subfolders(..) => 1,
        _ => 2,
    };
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by_key(|at| rank(&parts[*at].what));
    let acts = order.iter().position(|at| rank(&parts[*at].what) == 2);
    let mut each: Vec<El> = order.iter().map(|&at| chip(app, k, host, at, &parts[at])).collect();
    if let Some(acts) = acts.filter(|at| *at > 0) {
        each.insert(acts, icon(&glyphs::ARROW_RIGHT, 12.0).color(k.c.icon_muted));
    }
    Some(chips.key(format!("parts-{}", key(host))).children(each))
}

fn item(k: &Kit, name: &str, key: String, act: impl Fn(&mut App) + 'static) -> El {
    Button::new(name.to_owned()).variant(ButtonVariant::GhostMuted).on_press(act).build(k).key(key)
}

/// The open part: what else it could be, and how to be rid of it. Over a bar that is glass, it is `frosted`.
pub fn overlay(app: &App, k: &Kit, host: Host, frosted: bool, layer: &mut Vec<El>) {
    let (picked, folders, sites, tags) = match host {
        Host::Rule => {
            let rule = &app.rule;
            let sites = rule.sites.as_deref().unwrap_or_default();
            (&rule.picked_part, rule.known_folders.as_slice(), sites, rule.known_tags.as_slice())
        }
        Host::Bar => (&app.jump.picked_part, app.jump.folders.as_slice(), &[][..], &[][..]),
    };
    let Some((index, part)) = picked.part.and_then(|at| Some((at, app.parts_of(host).get(at)?))) else { return };
    let spots = places(app, host);
    let saved: Vec<&std::path::Path> =
        spots.saved().filter_map(|at| spots.all.get(at)).map(|s| s.path.as_path()).collect();
    // Two folders of one name are told apart by the folder that each is in.
    let near: Vec<String> = saved
        .iter()
        .map(|path| {
            let same = saved.iter().filter(|other| name_of(other).eq_ignore_ascii_case(&name_of(path))).count();
            if same > 1 { sorta_words::longer_name(path) } else { name_of(path) }
        })
        .collect();
    let (before, value) = says(app, host, &part.what);
    // As near to the system's glass as a card inside a window gets: clear, rounder, with a light edge.
    let mut glass = k.clone();
    if frosted {
        glass.radius.md = k.radius.lg;
        glass.c.std_border = k.c.text_base.alpha(0.4);
        glass.c.bg_base = k.c.text_base.alpha(0.06);
    }
    let title = format!("{before} {value}").trim().to_owned();
    let swappable = parts::swappable(part);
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
            .quiet(&glass)
            .key("part-edit")
    });
    let choices = if swappable { parts::choices(&part.what, folders, sites, tags, &near) } else { Vec::new() };
    let choices = choices.into_iter().enumerate().map(|(i, choice)| {
        let new = choice.clone();
        item(k, &choice, format!("choice:{i}"), move |app| app.change_part(host, index, &new))
    });
    let choices: Vec<El> = choices.collect();
    let choices = (!choices.is_empty()).then(|| row().w_full().gap(2.0).flex_wrap().children(choices));
    let plain = parts::can_be_plain(part)
        .then(|| item(k, t!("Use as a name"), "part-plain".into(), move |app| app.plain_part(host, index)));
    let remove = item(k, t!("Remove"), "part-remove".into(), move |app| app.remove_part(host, index));
    let foot = row().w_full().gap(2.0).child_if(plain).child(remove);
    let head = label(k, title.clone()).truncate();
    let mut body = col().w(260.0).gap(8.0).child(head).child_if(field).child_if(choices).child(foot);
    // The bar's own window has to be tall enough for it.
    if let Host::Bar = host {
        body = body.on_layout_tx(|app: &mut App, [_, _, _, height], _: &mut Tx| {
            app.hotkey.card = height;
            app.fit_bar();
        });
    }
    let mut card = Popover::new("part");
    if frosted {
        card = card.backdrop_blur(30.0).surface_fill(k.c.surface_raised.alpha(0.42));
    }
    card.label(title)
        .anchor_key(format!("part-{}:{index}", key(host)))
        .open(true)
        .padding(10.0)
        .on_close(move |app: &mut App| app.close_part(host))
        .child(body)
        .build_overlay(&glass, layer);
}

/// Escape closes an open part first, and what is around it the next time.
fn escape(app: &mut App, event: &KeyEvent, tx: &mut Tx, host: Host) -> bool {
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
