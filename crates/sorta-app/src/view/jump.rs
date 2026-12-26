//! The ⌘K bar over the window: the line to type in, and below it what Return would do.

use std::ops::Range;
use std::path::Path;

use rune::{Color, Cx, El, Key, KeyEvent, Mods, ScrollSpec, Span, SystemMaterial, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, Kit, TextInput, glyphs, headless};
use sorta_core::{Operation, Plan, t};
use sorta_words::name_of;

use super::{ChildIf, accent, divider, files, label, muted, parts, small, theme};
use crate::global;
use crate::jump;
use crate::parts::Host;
use crate::rows;
use crate::state::App;

/// How wide the bar is, and how far below the top of the window it sits.
const WIDTH: f32 = 600.0;
const TOP: f32 = 64.0;
/// The field, the footer and the room around the list.
const AROUND: f32 = 150.0;
/// How much of the bar's own color is over the system's glass.
const TINT: f32 = 0.72;
/// How many files the list shows. All of them are moved, and the last line says how many more there are.
const MOST: usize = 100;

/// The words that mean something.
pub fn lit(k: &Kit, known: &[Range<usize>]) -> Vec<Span> {
    let ink: Color = k.c.text_accent;
    known.iter().map(|range| Span::new(range.start, range.end).color(ink)).collect()
}

fn field(app: &App, k: &Kit) -> El {
    let jump = &app.jump;
    // The bar itself is the box. Only the cursor says where the words go.
    TextInput::new(&jump.query)
        .plain()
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

fn line(app: &App, k: &Kit, at: usize, plan: &Plan, op: &Operation) -> El {
    // Files that were only found have nothing to tick, and nowhere to go.
    let finds = app.jump.read.finds;
    let ticked = finds || !app.jump.is_out(at, op);
    // The same name can be in two folders.
    let which = match app.jump.roots.len() {
        1 => op.source.clone(),
        _ => format!("{at}:{}", op.source),
    };
    let file = op.source.clone();
    let check = (!finds).then(|| {
        Checkbox::new(ticked)
            .label(t!("Do it to {name}", name = op.source))
            .hide_label()
            .on_toggle(move |app: &mut App| app.jump_tick(at, &file))
            .build(k)
            .key(format!("jump-tick:{which}"))
    });
    let name = label(k, op.source.clone()).truncate_middle().shrink();
    let name = if ticked { name } else { name.color(k.c.text_faint) };
    // Where the file goes is said once, above. This is only what else happens to it.
    let also = jump::also(op).filter(|_| !finds).map(|also| {
        let ink = if ticked { k.c.text_muted } else { k.c.text_faint };
        text(also).font(k.ty.small).color(ink).truncate_middle().shrink().min_w(0.0)
    });
    let words = col().grow(1.0).min_w(0.0).gap(1.0).child(name).child_if(also);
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
        .key(format!("jump-hit:{which}"))
        .child_if(check)
        // The window of the bar has no room for a preview. Elsewhere than on a Mac, where the system shows it, a
        // press would open one in Sorta's other window, which may be closed.
        .child(if app.jump.window && !cfg!(target_os = "macos") {
            files::small_picture(app, k, &path)
        } else {
            files::thumbnail(app, k, &path)
        })
        .child(words)
}

/// What stands above a group of files: the folder they are in and where they go.
fn heading(k: &Kit, from: &str, to: &str, ticked: bool) -> El {
    let ink = if ticked { k.c.text_base } else { k.c.text_faint };
    let arrow = (!to.is_empty()).then(|| icon(&glyphs::ARROW_RIGHT, 12.0).color(k.c.icon_muted));
    let to_words = (!to.is_empty()).then(|| label(k, to.to_owned()).color(ink).truncate_middle().shrink().min_w(0.0));
    let from = small(k, from.to_owned()).color(k.c.text_muted).truncate().shrink();
    row()
        .w_full()
        .px(8.0)
        .pt(6.0)
        .pb(2.0)
        .gap(6.0)
        .center_y()
        .role("heading")
        .child(from)
        .child_if(arrow)
        .child_if(to_words)
}

/// The files, grouped by where they go, and those that stay where they are with the reason.
fn found(app: &App, k: &Kit, height: f32) -> Option<El> {
    let (mut lines, mut shown_files, mut all) = (Vec::new(), 0, 0);
    let groups = app.jump.groups();
    for (number, group) in groups.iter().enumerate() {
        let (at, plan) = (group.plan, &app.jump.plans[group.plan]);
        // Those that stay are told after the last group of their folder.
        let ends = groups.get(number + 1).is_none_or(|next| next.plan != at);
        let skipped: &[_] = if app.jump.read.finds || !ends { &[] } else { &plan.skipped };
        all += group.ops.len() + skipped.len();
        if shown_files < MOST {
            let moves = group.ops.is_empty() || group.ops.iter().any(|op| !app.jump.is_out(at, op));
            let head = heading(k, &name_of(Path::new(&plan.root)), &group.to, moves || app.jump.read.finds);
            lines.push(head.key(format!("jump-group:{number}")));
        }
        for op in group.ops.iter().take(MOST - shown_files) {
            lines.push(line(app, k, at, plan, op));
            shown_files += 1;
        }
        for skipped in skipped.iter().take(MOST - shown_files) {
            let why = small(k, t!("Stays: {reason}", reason = skipped.reason)).color(k.c.text_faint).truncate();
            let name = muted(k, skipped.path.clone()).truncate_middle();
            lines.push(col().w_full().px(8.0).py(5.0).gap(1.0).role("listitem").child(name).child(why));
            shown_files += 1;
        }
    }
    if all == 0 {
        return None;
    }
    let left = (all > shown_files).then(|| small(k, t!("And {n} more", n = all - shown_files)).px(8.0).py(5.0));
    let list = col().w_full().padding(8.0).role("list").children(lines).child_if(left);
    let scroll = col().key("jump-files").w_full().max_h(height).scroll(ScrollSpec { stick_bottom: false });
    Some(scroll.child(list))
}

/// What the files that were sent off did, and the way back.
fn done(k: &Kit, words: &str, can_undo: bool) -> El {
    let undo = can_undo.then(|| {
        Button::new(t!("Undo"))
            .variant(ButtonVariant::Ghost)
            .on_press(|app: &mut App| app.jump_undo())
            .build(k)
            .key("jump-undo")
    });
    let words = label(k, words.to_owned()).wrap().grow(1.0).min_w(0.0);
    row()
        .w_full()
        .h_full()
        .px(16.0)
        .gap(10.0)
        .center_y()
        .role("status")
        .key("jump-done")
        .child(icon(&glyphs::CHECK, 16.0).color(k.c.icon_accent))
        .child(words)
        .child_if(undo)
}

fn footer(app: &App, k: &Kit) -> El {
    let jump = &app.jump;
    let place = row()
        .gap(6.0)
        .center_y()
        .min_w(0.0)
        .child(icon(&glyphs::FOLDER, 14.0).color(k.c.icon_muted))
        .child(small(k, jump.place()).truncate())
        .child_if(jump.found().map(|count| small(k, rows::files(count)).key("jump-count")));
    let keepable = !jump.read.finds && jump.rule_folder().is_some();
    let keep = jump.read.rule.as_ref().filter(|_| keepable).map(|_| {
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
        .child(row().grow(1.0).window_drag_only().preserve_focus_on_press(true))
        .child_if(keep)
        .child_if(go)
}

/// Whether the bar is glass, like the menu bar window: on a Mac, unless someone turned transparency off.
/// Windows has Acrylic, but on CI's machine a window with it opened without the keyboard.
pub fn is_see_through(cx: &Cx<App>) -> bool {
    cfg!(target_os = "macos") && !cx.system_reduced_transparency()
}

/// The last line and the line above it.
const FOOT: f32 = 50.0;

/// The bar by itself, in the window that the keys open from any app.
pub fn window(app: &App, cx: &mut Cx<App>) -> El {
    crate::tray::set_still(cx.system_reduced_motion());
    let mut k = theme(app, cx);
    if is_see_through(cx) {
        // Grays get lost on glass, which can be any color. These take some of it on, as the system's do.
        k.c.text_muted = k.c.text_base.alpha(0.75);
        k.c.text_faint = k.c.text_base.alpha(0.6);
        k.c.border_muted = k.c.text_base.alpha(0.14);
        accent::on_glass(&mut k);
    }
    if let Some((words, changes)) = &app.jump.done {
        let body =
            frame(&k, cx).window_drag_only().preserve_focus_on_press(true).child(done(&k, words, !changes.is_empty()));
        return rune_kit::root(body, Vec::new());
    }
    // What the field and the last line leave of the tallest window.
    let found = found(app, &k, (global::SIZE.1 - app.hotkey.top - FOOT).max(80.0));
    let note = app.jump_note().map(|why| muted(&k, why).wrap().px(16.0).pb(12.0).key("jump-note"));
    let found = found.map(|found| col().w_full().child(divider(&k)).child(found).key("jump-list"));
    let top = col()
        .key("jump-top")
        .window_drag_only()
        .preserve_focus_on_press(true)
        .w_full()
        .px(6.0)
        .py(8.0)
        .gap(8.0)
        .child(field(app, &k))
        .child_if(parts::row_of(app, &k, Host::Bar))
        .on_layout_tx(|app: &mut App, [_, _, _, height], _: &mut Tx| {
            app.hotkey.top = height;
            app.fit_bar();
        });
    // As tall as what is in it, whatever the window is, and the window follows.
    let content = col()
        .absolute(0.0, 0.0)
        .w(global::SIZE.0)
        .child(top)
        .child_if(note)
        .child_if(found)
        .child(divider(&k).key("jump-line"))
        .child(footer(app, &k).key("jump-foot").window_drag_only().preserve_focus_on_press(true))
        .window_drag_only()
        .preserve_focus_on_press(true)
        .on_layout_tx(|app: &mut App, [_, _, _, height], _: &mut Tx| {
            app.hotkey.content = height;
            app.fit_bar();
        });
    // It moves by dragging anywhere that isn't a control.
    let body = frame(&k, cx).window_drag_only().preserve_focus_on_press(true).child(content);
    let mut layer = Vec::new();
    parts::overlay(app, &k, Host::Bar, is_see_through(cx), &mut layer);
    rune_kit::root(body, layer)
}

/// The box around the bar, in the system's glass where it has it.
fn frame(k: &Kit, cx: &Cx<App>) -> El {
    let frame = col().w_full().h_full().radius(global::RADIUS);
    if is_see_through(cx) {
        // Some of the bar's own color keeps the words readable over any window.
        return frame.fill(k.c.layer_01.alpha(TINT)).system_material(SystemMaterial::Glass);
    }
    frame.fill(k.c.layer_01).border(1.0, k.c.border_muted)
}

/// The colors of the bar inside Sorta's own window.
pub fn in_window(k: &Kit, frosted: bool) -> Kit {
    let mut k = k.clone();
    // In the dark theme, what is behind it there is dark too.
    if frosted && !k.dark {
        accent::on_glass(&mut k);
    }
    k
}

pub fn overlay(app: &App, k: &Kit, window: f32, frosted: bool, layer: &mut Vec<El>) {
    if !app.jump.open || app.jump.window {
        return;
    }
    let k = &in_window(k, frosted);
    let height = (window - TOP - AROUND).max(80.0);
    let found = found(app, k, height);
    let note = app.jump_note().map(|why| muted(k, why).wrap().px(16.0).pb(12.0).key("jump-note"));
    let mut panel = col()
        .w_full()
        .max_w(WIDTH)
        .radius(k.radius.lg)
        .fill(k.c.layer_01.alpha(if frosted { TINT } else { 1.0 }))
        .border(1.0, k.c.border_muted)
        .token_motion(k.motion.overlay)
        .child(col().w_full().px(6.0).py(8.0).gap(8.0).child(field(app, k)).child_if(parts::row_of(app, k, Host::Bar)))
        .child_if(note);
    if let Some(found) = found {
        panel = panel.child(divider(k)).child(found);
    }
    let panel = panel.child(divider(k)).child(footer(app, k));
    // Like the system's glass, over Sorta's own window.
    let panel = if frosted { panel.backdrop_blur(24.0) } else { panel };
    headless::Dialog::new("jump")
        .open(true)
        .label(t!("Type what to sort"))
        .scrim(el().fill(k.c.scrim).token_motion(k.motion.overlay))
        .layer_box(col().padding(16.0).pt(TOP).items_center())
        .content(k.elevate(panel, &k.elevation.overlay))
        .on_close(|app: &mut App| app.close_jump())
        .build(layer);
}
