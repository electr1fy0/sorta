//! The first launch: what Sorta does, a skill for the user's AI agents, and a first folder.
//! Settings can show it again.

use rune::{Align, El, Icon, ScrollSpec, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Spinner, glyphs};

use super::sidebar::pick_folder;
use super::{ChildIf, divider, heading, label, muted, rename, small};
use crate::rows::file_name;
use crate::state::{App, Step};

/// The app's icon, without the space around it.
static LOGO: Icon = Icon {
    name: "sorta-logo",
    view: 824.0,
    body: r##"<defs><linearGradient id="back" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#5aa9ff"/><stop offset="1" stop-color="#1550e0"/></linearGradient></defs><rect width="824" height="824" rx="186" fill="url(#back)"/><g fill="#fff"><rect x="212" y="176" width="400" height="72" rx="36"/><rect x="212" y="276" width="168" height="72" rx="36"/><rect x="212" y="376" width="400" height="72" rx="36"/><rect x="444" y="476" width="168" height="72" rx="36"/><rect x="212" y="576" width="400" height="72" rx="36"/></g>"##,
};

const WIDTH: f32 = 420.0;

pub fn page(app: &App, step: Step, k: &Kit) -> El {
    let content = match step {
        Step::Hello => hello(app, k),
        Step::Agents => agents(app, k),
        Step::Folder => folder(app, k),
    };
    let mut dots = row().gap(6.0).role("img").label(format!("Step {} of {}", step as usize + 1, Step::ALL.len()));
    for other in Step::ALL {
        let color = if other == step { k.c.text_base } else { k.c.text_muted.alpha(0.3) };
        dots = dots.child(row().w(6.0).h(6.0).radius(3.0).fill(color));
    }
    col()
        .w_full()
        .items_center()
        .px(32.0)
        .pb(28.0)
        .child(col().grow(1.0).min_h(0.0).w_full().max_w(WIDTH).justify_center().child(content))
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
    let point = |symbol: &'static Icon, name: &str, detail: &str| {
        row().w_full().gap(12.0).child(icon(symbol, 16.0).color(k.c.icon_base).mt(1.0)).child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(name.to_owned()).font(k.ty.ui_medium).color(k.c.text_base))
                .child(muted(k, detail).wrap()),
        )
    };
    col()
        .w_full()
        .items_center()
        .gap(24.0)
        .child(icon(&LOGO, 64.0))
        .child(title(k, "Welcome to Sorta", "It puts the files in a messy folder where they belong."))
        .child(
            col()
                .w_full()
                .max_w(320.0)
                .gap(16.0)
                .child(point(
                    &glyphs::EYE,
                    "You look first",
                    "See where every file would go, and untick what should stay.",
                ))
                .child(point(&glyphs::CLOCK, "You can go back", "Undo any change, even days later."))
                .child(point(&glyphs::LOCK, "It stays here", "Your files never leave this computer.")),
        )
        .child(
            buttons()
                .child_if(app.repeats_setup().then(|| later(k, "Back to Settings", |app| app.end_setup())))
                .child(next(k, "Continue", |app| app.set_step(Step::Agents))),
        )
}

fn agents(app: &App, k: &Kit) -> El {
    let on = |app: &mut App| app.set_step(Step::Folder);
    let page = col().w_full().items_center().gap(24.0);
    if app.agents.names.is_empty() && !app.agents.ready {
        let detail = "Sorta found no Claude Code, Codex, Cursor, Gemini CLI or OpenCode on this computer. If you use \
                      another agent, paste a prompt into it and it adds the Sorta skill itself.";
        let copy = Button::new("Copy prompt")
            .disabled(app.changing_skill)
            .on_press(App::copy_skill_prompt)
            .build(k)
            .key("copy-prompt");
        let note = app.settings_note.as_ref().map(|note| small(k, note.clone()).wrap().align(Align::Center));
        return page
            .child(title(k, "Use an AI agent?", detail))
            .child(col().w_full().items_center().gap(8.0).child(copy).child_if(note))
            .child(buttons().child(next(k, "Continue", on)));
    }
    let detail = if app.agents.ready {
        "It knows how to use Sorta now. Just ask:".to_owned()
    } else {
        format!("Add the Sorta skill to {}, then just ask:", app.agents.list())
    };
    let ask = card(k)
        .px(16.0)
        .py(14.0)
        .child(label(k, "“Sort my Downloads, and give the screenshots names that say what’s in them.”").wrap());
    let page = page.child(title(k, "Let your AI agent sort for you", detail)).child(ask);
    if app.agents.ready {
        let added = row()
            .gap(8.0)
            .center_y()
            .child(icon(&glyphs::CIRCLE_CHECK, 16.0).color(k.c.success.fg))
            .child(label(k, "Skill added"))
            .key("skill-added")
            .role("status");
        let note = app.settings_note.as_ref().map(|note| small(k, note.clone()).wrap().align(Align::Center));
        let done = col().w_full().items_center().gap(6.0).child(added).child_if(note);
        return page.child(done).child(buttons().child(next(k, "Continue", on)));
    }
    let error = app.settings_note.as_ref().map(|note| rename::mistake(k, note).align(Align::Center).key("skill-error"));
    if app.changing_skill {
        return page.child(Spinner::new().build(k));
    }
    page.child_if(error)
        .child(buttons().child(later(k, "Not now", on)).child(next(k, "Add the skill", |app| app.add_skill())))
}

fn folder(app: &App, k: &Kit) -> El {
    let line = |name: String, symbol: &'static Icon| {
        row()
            .w_full()
            .px(14.0)
            .py(12.0)
            .gap(10.0)
            .center_y()
            .role("button")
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
            line(file_name(&path.to_string_lossy()).to_owned(), &glyphs::FOLDER)
                .key(format!("setup-folder:{i}"))
                .on_press(move |app: &mut App| app.open_folder(path.clone())),
        );
    }
    // Someone who comes back may have many folders by now. The last one in view is cut in half to show it.
    let list = col().key("setup-folders").w_full().max_h(247.0).scroll(ScrollSpec { stick_bottom: false }).child(list);
    let pick = line("Choose another folder…".into(), &glyphs::PLUS).key("setup-pick").on_press(pick_folder);
    let list = card(k).clip_rounded(k.radius.lg).child(list).child_if(any.then(|| divider(k))).child(pick);
    let done = if app.repeats_setup() { "Back to Settings" } else { "Not now" };
    col()
        .w_full()
        .items_center()
        .gap(24.0)
        .child(title(k, "Which folder needs sorting?", "You see what would change first. Nothing moves yet."))
        .child(list)
        .child(buttons().child(later(k, done, |app| app.end_setup())))
}
