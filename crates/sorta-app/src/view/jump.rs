//! The ⌘K bar over the window: the line to type in, and below it what Return would do.

use std::ops::Range;

use rune::{Color, Cx, El, Key, KeyEvent, Mods, ScrollSpec, Span, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Kit, TextInput, glyphs, headless};
use sorta_core::{Operation, Plan, shown, t};

use super::{ChildIf, divider, files, label, muted, small, theme};
use crate::global;
use crate::rows::{self, file_name};
use crate::state::App;

/// How wide the bar is, and how far below the top of the window it sits.
const WIDTH: f32 = 600.0;
const TOP: f32 = 64.0;
/// The field, the footer and the room around the list.
const AROUND: f32 = 150.0;
/// How many files the list shows. All of them are moved, and the last line says how many more there are.
const MOST: usize = 100;

/// The words that mean something.
pub fn lit(k: &Kit, known: &[Range<usize>]) -> Vec<Span> {
    let ink: Color = k.c.text_accent;
    known.iter().map(|range| Span::new(range.start, range.end).color(ink)).collect()
}

fn field(app: &App, k: &Kit) -> El {
    let jump = &app.jump;
    TextInput::new(&jump.query)
        .label(t!("Type what to sort"))
        .placeholder(t!("Move last week\u{2019}s PDFs to Work\u{2026}"))
        .spans(lit(k, &jump.read.known))
        .height(36.0)
        .width(None)
        .on_edit(|app: &mut App| &mut app.jump.query)
        .on_change(|app: &mut App, _| app.jump_typed())
        .on_submit(|app: &mut App, _: &mut Tx| app.jump_go())
        .on_key_preview(|app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let closes = event.key == Key::Escape && event.mods == Mods::NONE;
            if closes {
                if app.jump.window {
                    tx.close_window();
                }
                app.close_jump();
            }
            closes
        })
        .build(k)
        .key("jump-field")
}

fn line(app: &App, k: &Kit, plan: &Plan, op: &Operation) -> El {
    // Files that were only found have nothing to tick, and nowhere to go.
    let finds = app.jump.read.finds;
    let ticked = finds || !app.jump.is_out(op);
    let file = op.source.clone();
    let check = (!finds).then(|| {
        Checkbox::new(ticked)
            .label(t!("Do it to {name}", name = op.source))
            .hide_label()
            .on_toggle(move |app: &mut App| app.jump_tick(&file))
            .build(k)
            .key(format!("jump-tick:{}", op.source))
    });
    let to = match op.kind {
        sorta_core::Kind::Trash => t!("Trash").to_owned(),
        sorta_core::Kind::Tag => t!("Tag {tags}", tags = op.tags.join(", ")),
        _ => shown(&op.destination),
    };
    let ink = if ticked { k.c.text_muted } else { k.c.text_faint };
    let name = label(k, op.source.clone()).truncate_middle().shrink();
    let name = if ticked { name } else { name.color(k.c.text_faint) };
    let arrow = icon(&glyphs::ARROW_RIGHT, 12.0).color(if ticked { k.c.icon_accent } else { k.c.icon_muted });
    let to = text(to).font(k.ty.small).color(ink).truncate_middle().shrink().min_w(0.0);
    let to = row().w_full().gap(5.0).center_y().child(arrow).child(to);
    let words = col().grow(1.0).min_w(0.0).gap(1.0).child(name).child_if((!finds).then_some(to));
    let path = std::path::Path::new(&plan.root).join(&op.source).to_string_lossy().into_owned();
    row()
        .w_full()
        .min_h(36.0)
        .px(8.0)
        .py(5.0)
        .gap(10.0)
        .center_y()
        .radius(k.radius.md)
        .hover_fill(k.c.hover)
        .role("listitem")
        .key(format!("jump-hit:{}", op.source))
        .child_if(check)
        .child(files::thumbnail(app, k, &path))
        .child(words)
}

/// The files, and those that stay where they are with the reason.
fn found(app: &App, k: &Kit, plan: &Plan, height: f32) -> Option<El> {
    let skipped: &[_] = if app.jump.read.finds { &[] } else { &plan.skipped };
    if plan.operations.is_empty() && skipped.is_empty() {
        return None;
    }
    let lines = plan.operations.iter().take(MOST).map(|op| line(app, k, plan, op));
    let stays = skipped.iter().take(MOST.saturating_sub(plan.operations.len())).map(|skipped| {
        let why = small(k, t!("Stays: {reason}", reason = skipped.reason)).color(k.c.text_faint).truncate();
        let name = muted(k, skipped.path.clone()).truncate_middle();
        col().w_full().px(8.0).py(5.0).gap(1.0).role("listitem").child(name).child(why)
    });
    let left = (plan.operations.len() + skipped.len()).saturating_sub(MOST);
    let left = (left > 0).then(|| small(k, t!("And {n} more", n = left)).px(8.0).py(5.0));
    let list = col().w_full().padding(8.0).role("list").children(lines).children(stays).child_if(left);
    let scroll = col().key("jump-files").w_full().max_h(height).scroll(ScrollSpec { stick_bottom: false });
    Some(scroll.child(list))
}

fn footer(app: &App, k: &Kit) -> El {
    let jump = &app.jump;
    let folder = file_name(&jump.root.to_string_lossy()).to_owned();
    let place = row()
        .gap(6.0)
        .center_y()
        .min_w(0.0)
        .child(icon(&glyphs::FOLDER, 14.0).color(k.c.icon_muted))
        .child(small(k, folder).truncate())
        .child_if(jump.found().map(|count| small(k, rows::files(count)).key("jump-count")));
    let keep = jump.read.rule.as_ref().filter(|_| !jump.read.finds).map(|_| {
        Button::new(t!("Keep as a rule"))
            .variant(ButtonVariant::GhostMuted)
            .on_press(|app: &mut App| app.jump_keep())
            .build(k)
            .key("jump-keep")
    });
    let go = jump.label().map(|words| {
        Button::new(words)
            .variant(ButtonVariant::Contrast)
            .on_press(|app: &mut App| app.jump_go())
            .build(k)
            .key("jump-go")
    });
    row()
        .w_full()
        .min_h(48.0)
        .px(14.0)
        .py(8.0)
        .gap(8.0)
        .center_y()
        .child(place)
        .child(row().grow(1.0))
        .child_if(keep)
        .child_if(go)
}

/// The bar by itself, in the window that the keys open from any app.
pub fn window(app: &App, cx: &mut Cx<App>) -> El {
    crate::tray::set_still(cx.system_reduced_motion());
    let k = theme(app.settings.theme.dark(cx.system_dark()));
    let found = app.jump.plan.as_ref().and_then(|plan| found(app, &k, plan, global::SIZE.1));
    let note = app.jump_note().map(|why| muted(&k, why).wrap().px(16.0).pb(12.0).key("jump-note"));
    let found = found.map(|found| col().w_full().grow(1.0).min_h(0.0).child(divider(&k)).child(found.grow(1.0)));
    let body = col()
        .w_full()
        .h_full()
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_muted)
        .radius(global::RADIUS)
        .child(col().w_full().padding(12.0).child(field(app, &k)))
        .child_if(note)
        .child(found.unwrap_or_else(|| col().w_full().grow(1.0).min_h(0.0)))
        .child(divider(&k))
        .child(footer(app, &k));
    rune_kit::root(body, Vec::new())
}

pub fn overlay(app: &App, k: &Kit, window: f32, layer: &mut Vec<El>) {
    if !app.jump.open || app.jump.window {
        return;
    }
    let height = (window - TOP - AROUND).max(80.0);
    let found = app.jump.plan.as_ref().and_then(|plan| found(app, k, plan, height));
    let note = app.jump_note().map(|why| muted(k, why).wrap().px(16.0).pb(12.0).key("jump-note"));
    let mut panel = col()
        .w_full()
        .max_w(WIDTH)
        .radius(k.radius.lg)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_muted)
        .token_motion(k.motion.overlay)
        .child(col().w_full().padding(12.0).child(field(app, k)))
        .child_if(note);
    if let Some(found) = found {
        panel = panel.child(divider(k)).child(found);
    }
    let panel = panel.child(divider(k)).child(footer(app, k));
    headless::Dialog::new("jump")
        .open(true)
        .label(t!("Type what to sort"))
        .scrim(el().fill(k.c.scrim).token_motion(k.motion.overlay))
        .layer_box(col().padding(16.0).pt(TOP).items_center())
        .content(k.elevate(panel, &k.elevation.overlay))
        .on_close(|app: &mut App| app.close_jump())
        .build(layer);
}
