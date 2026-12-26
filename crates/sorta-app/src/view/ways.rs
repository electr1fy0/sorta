//! The question how a new folder should be sorted, and the way back to it after an answer.

use rune::{Align, El, ScrollSpec, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit, glyphs};
use sorta_core::Template;
use sorta_core::t;

use super::{ChildIf, centered_under, drawings, heading, muted, small};
use crate::rows::file_name;
use crate::shortcuts::Command;
use crate::state::App;

const CARD: f32 = 176.0;

/// The templates with a name are the ways that someone can pick from.
fn ways(app: &App) -> impl Iterator<Item = (usize, &str, &Template)> {
    let named = app.templates.list.iter().enumerate();
    named.filter_map(|(i, template)| Some((i, template.name.as_deref()?, template)))
}

/// What a template does, in a few words.
fn about(template: &Template) -> String {
    if let [rule] = template.rules.as_slice()
        && rule.has_dates()
    {
        return t!("A folder for each month").into();
    }
    let folders: Vec<&str> = template.rules.iter().map(|rule| rule.title()).collect();
    folders.join(", ")
}

fn card(k: &Kit, name: &str, detail: String, drawing: El) -> El {
    let drawing = row().w_full().h(48.0).items_center().justify_center().child(drawing);
    let drawing = drawing.a11y_hidden();
    col()
        .w(CARD)
        .px(14.0)
        .py(16.0)
        .gap(8.0)
        .items_center()
        .radius(k.radius.lg)
        .border(1.0, k.c.border_base)
        .hover_group()
        .hover_fill(k.c.hover)
        .role("button")
        .focusable(true)
        .label(t!("{name}: {reason}.", name = name, reason = detail))
        .child(drawing)
        .child(text(name.to_owned()).font(k.ty.ui_medium).color(k.c.text_base))
        .child(small(k, detail).wrap().align(Align::Center))
}

/// Three folders: fuller ones for kinds of files, and ones with the last months for dates.
fn folders(template: &Template) -> El {
    let months = template.rules.iter().any(|rule| rule.has_dates());
    let mut shown = row().gap(6.0);
    for files in if months { [1, 2, 1] } else { [3, 1, 5] } {
        shown = shown.child(drawings::folder(40.0, files, false));
    }
    shown
}

/// Takes the place of the list when there are neither rules nor files to list, or nothing to pick from.
pub fn no_rules(app: &App, k: &Kit) -> El {
    let asks = app.folder.asks;
    // The one thing to do here.
    let new = Button::new(t!("New rule")).icon(&glyphs::PLUS).shortcut(Command::NewRule.keys());
    let new = new.variant(ButtonVariant::Contrast).on_press(move |app: &mut App, tx: &mut Tx| {
        if asks {
            app.pick_way(None);
        }
        app.new_rule();
        tx.focus("rule-search", false);
    });
    let files = asks.then(|| {
        let files = Button::new(t!("Only show the files")).variant(ButtonVariant::GhostMuted);
        files.on_press(|app: &mut App| app.pick_way(None)).build(k).key("pick-empty")
    });
    let detail = t!("Files here stay where they are until you make a rule.");
    centered_under(k, drawings::open_folder(92.0).mb(4.0), t!("No rules yet"), detail)
        .child(row().mt(12.0).gap(8.0).child(new.build(k).key("first-rule")).child_if(files))
        .key("no-rules")
}

/// Takes the place of the list until someone says how the folder should be sorted.
pub fn question(app: &App, k: &Kit) -> El {
    if ways(app).next().is_none() {
        return no_rules(app, k);
    }
    let name = file_name(&app.folder.path.to_string_lossy()).to_owned();
    let mut cards = row().w_full().max_w(600.0).flex_wrap().gap(12.0).justify_center();
    for (i, way, template) in ways(app) {
        let card = card(k, way, about(template), folders(template));
        cards = cards.child(card.on_press(move |app: &mut App| app.pick_way(Some(i))).key(format!("pick:{i}")));
    }
    let empty = card(k, t!("Start empty"), t!("You make your own rules").into(), drawings::open_folder(60.0));
    cards = cards.child(empty.on_press(|app: &mut App| app.pick_way(None)).key("pick-empty"));
    let content = col()
        .w_full()
        .items_center()
        .gap(6.0)
        .padding(32.0)
        .child(
            text(t!("How should {name} be sorted?", name = name))
                .font(heading(k))
                .color(k.c.text_base)
                .wrap()
                .align(Align::Center)
                .role("heading"),
        )
        .child(muted(k, t!("You see every move first. Nothing happens yet.")).wrap().align(Align::Center))
        .child(cards.mt(18.0));
    col()
        .key("question")
        .w_full()
        .h_full()
        .scroll(ScrollSpec { stick_bottom: false })
        .child(col().w_full().min_h(380.0).justify_center().child(content))
}

/// Above the list after an answer, until something is done with it.
pub fn picked(app: &App, k: &Kit) -> Option<El> {
    let picked = app.folder.picked?;
    let name = |i: usize| app.templates.list.get(i).and_then(|template| template.name.clone());
    let now = picked.map_or_else(|| Some(t!("Start empty").to_owned()), name)?;
    let other = |name: String, key: String, way: Option<usize>| {
        let button = Button::new(name).variant(ButtonVariant::GhostMuted);
        button.on_press(move |app: &mut App| app.pick_way(way)).build(k).key(key)
    };
    let others = ways(app).filter(|(i, ..)| Some(*i) != picked);
    let others = others.map(|(i, way, _)| other(way.to_owned(), format!("other:{i}"), Some(i)));
    // Without templates there is nothing else to try.
    ways(app).next()?;
    let empty = picked.is_some().then(|| other(t!("Start empty").into(), "other-empty".into(), None));
    let line = row().key("picked").w_full().px(24.0).pb(8.0).gap(4.0).center_y().flex_wrap();
    let said = text(t!("{way}. Or try", way = now)).font(k.ty.ui).color(k.c.text_muted).mr(4.0);
    Some(line.child(said).children(others).child_if(empty))
}
