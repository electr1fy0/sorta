//! The first launch: what Sorta does, a prompt for a skill for the user's AI agents, and a first folder.
//! Settings can show it again.

use rune::{Align, El, Icon, ScrollSpec, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Spinner, glyphs};
use sorta_core::t;

use super::sidebar::pick_folder;
use super::{ChildIf, divider, heading, intro, label, muted, objects, small};
use crate::rows::file_name;
use crate::state::{App, Step};

const WIDTH: f32 = 420.0;

pub fn page(app: &App, step: Step, k: &Kit, window: f32) -> El {
    // In a low window the pages with a list close up, so that the way on stays in view.
    let low = window < 560.0;
    let content = match step {
        Step::Hello => hello(app, k),
        Step::More => more(app, k, low),
        Step::Agents => agents(app, k),
        Step::Folder => folder(app, k, low),
    };
    let mut dots =
        row().gap(6.0).role("img").label(t!("Step {n} of {total}", n = step as usize + 1, total = Step::ALL.len()));
    for other in Step::ALL {
        let color = if other == step { k.c.text_base } else { k.c.text_muted.alpha(0.3) };
        dots = dots.child(row().w(6.0).h(6.0).radius(3.0).fill(color));
    }
    col()
        .w_full()
        .items_center()
        .px(32.0)
        .pb(28.0)
        // It sits in the middle, and scrolls in a window that is too low for it.
        .child(
            col()
                .key(format!("setup-page:{}", step as usize))
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .max_w(WIDTH)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(col().w_full().min_h_frac(1.0).justify_center().py(if low { 4.0 } else { 12.0 }).child(content)),
        )
        .child(dots)
}

fn title(k: &Kit, title: &str, detail: impl Into<String>) -> El {
    col()
        .w_full()
        .items_center()
        .gap(6.0)
        .child(text(title.to_owned()).font(heading(k)).color(k.c.text_base).role("heading"))
        .child(muted(k, detail).wrap().align(Align::Center))
}

/// The way on, below everything else and as wide as the text.
fn next(k: &Kit, name: &str, go: impl Fn(&mut App) + 'static) -> El {
    Button::new(name).variant(ButtonVariant::Contrast).on_press(go).build(k).key("setup-next")
}

fn later(k: &Kit, name: &str, go: impl Fn(&mut App) + 'static) -> El {
    Button::new(name).variant(ButtonVariant::Ghost).on_press(go).build(k).key("setup-skip")
}

fn buttons() -> El {
    row().key("setup-buttons").w_full().gap(8.0).justify_center()
}

fn card(k: &Kit) -> El {
    col().w_full().radius(k.radius.lg).border(1.0, k.c.border_base)
}

fn hello(app: &App, k: &Kit) -> El {
    let skip = if app.repeats_setup() {
        later(k, t!("Back to Settings"), |app| app.end_setup())
    } else {
        later(k, t!("Skip"), |app| app.set_step(Step::Agents))
    };
    let detail = t!("Sorta files them, renames them and clears out copies. You can undo any of it.");
    col()
        .w_full()
        .items_center()
        .gap(20.0)
        .child(intro::flying(if app.still.get() { intro::RESTING } else { app.elapsed }, k))
        .child(title(k, t!("Files that put themselves away"), detail))
        .child(buttons().child(skip).child(next(k, t!("Show me"), App::start_lesson)))
}

/// What the practice didn't show, each as a file before and after.
fn more(app: &App, k: &Kit, low: bool) -> El {
    let t = if app.still.get() { 10.0 } else { app.elapsed };
    let shows = [
        (t!("Reads inside files, even scans"), "scan0042.pdf", "Receipts/2026-03-12.pdf"),
        (t!("Renames a whole pile at once"), "IMG_2041.jpg", "Goa trip 2026-10-20.jpg"),
        (t!("Clears out extra copies"), "beach (1).jpg", "Trash"),
    ];
    let mut list = col().w_full().gap(if low { 6.0 } else { 10.0 });
    for (i, (name, from, to)) in shows.into_iter().enumerate() {
        list = list.child(intro::before_after(k, name, from, to, t - 0.2 - i as f64 * 0.6));
    }
    let hint = t!("To try one, use the search box above any folder.");
    col()
        .w_full()
        .items_center()
        .gap(if low { 10.0 } else { 20.0 })
        .child(title(k, t!("That's not all"), t!("It can do these too.")))
        .child(list)
        .child(small(k, hint).wrap().align(Align::Center))
        .child(buttons().child(next(k, t!("Continue"), |app| app.set_step(Step::Agents))))
}

fn agents(app: &App, k: &Kit) -> El {
    let on = |app: &mut App| app.set_step(Step::Folder);
    let detail = t!(
        "Use an AI agent on this computer? Paste this prompt into it once, then just ask. You can also copy it later in Settings."
    );
    let page = col().w_full().items_center().gap(20.0).child(intro::chat(k)).child(title(
        k,
        t!("Set up your AI agent"),
        detail,
    ));
    if app.changing_skill {
        return page.child(Spinner::new().build(k));
    }
    let copy = Button::new(t!("Copy setup prompt")).on_press(App::copy_skill_prompt);
    // Once copied, going on is the next thing to do.
    let Some(note) = app.settings_note.as_ref() else {
        let copy = copy.variant(ButtonVariant::Contrast).build(k).key("copy-prompt");
        return page.child(buttons().child(later(k, t!("Not now"), on)).child(copy));
    };
    let note = small(k, note.clone()).wrap().align(Align::Center).key("skill-note").role("status");
    let copy = copy.variant(ButtonVariant::Ghost).build(k).key("copy-prompt");
    page.child(note).child(buttons().child(copy).child(next(k, t!("Continue"), on)))
}

fn folder(app: &App, k: &Kit, low: bool) -> El {
    let line = |name: String, symbol: &'static Icon| {
        row()
            .w_full()
            .px(14.0)
            .py(12.0)
            .gap(10.0)
            .center_y()
            .role("button")
            .focusable(true)
            .label(name.clone())
            .hover_fill(k.c.hover)
            .child(icon(symbol, 16.0).color(k.c.icon_base))
            .child(label(k, name).truncate().shrink().min_w(0.0))
            .child(row().grow(1.0))
            .child(icon(&glyphs::CHEVRON_RIGHT, 16.0).color(k.c.icon_muted))
    };
    let mut list = col().w_full();
    let any = !app.settings.folders.is_empty();
    for (i, folder) in app.settings.folders.iter().enumerate() {
        let path = folder.path.clone();
        list = list.child_if((i > 0).then(|| divider(k))).child(
            line(
                file_name(&path.to_string_lossy()).to_owned(),
                objects::of(file_name(&path.to_string_lossy()), folder.icon.as_deref()),
            )
            .key(format!("setup-folder:{i}"))
            .on_press(move |app: &mut App| app.open_folder(path.clone())),
        );
    }
    // Someone who comes back may have many folders by now. The last one in view is cut in half to show it.
    let list = col()
        .key("setup-folders")
        .w_full()
        .max_h(if low { 159.0 } else { 247.0 })
        .scroll(ScrollSpec { stick_bottom: false })
        .child(list);
    let pick = line(t!("Choose another folder…").into(), &glyphs::PLUS).key("setup-pick").on_press(pick_folder);
    let list = card(k).clip_rounded(k.radius.lg).child(list).child_if(any.then(|| divider(k))).child(pick);
    let done = if app.repeats_setup() { t!("Back to Settings") } else { t!("Not now") };
    col()
        .w_full()
        .items_center()
        .gap(if low { 16.0 } else { 24.0 })
        .child(title(
            k,
            t!("Which folder needs sorting?"),
            t!("Click one to see what would change. Nothing moves yet."),
        ))
        .child(list)
        .child(buttons().child(later(k, done, |app| app.end_setup())))
}
