//! The picture of a rule: a sheet with all that it asks of a file, on its way into the folder it goes to.

use rune::{Color, El, col, icon, row, text};
use rune_kit::{Kit, glyphs};
use sorta_core::config::Rule;

use super::ChildIf;
use crate::rule::{
    Naming, Need, also_words, files_in_list, folders, names_like, needs, place_of, rule_sentence, title_of,
};
use crate::state::App;

/// How many words of one line are shown.
const MOST: usize = 6;
/// How far the folder reaches over the sheet.
const OVERLAP: f32 = 12.0;

const WHITE: Color = Color::WHITE;

fn paper() -> Color {
    Color::srgb(0xf4f3ef)
}

fn ink() -> Color {
    Color::srgb(0x24262b)
}

fn said(k: &Kit, words: impl Into<String>, color: Color) -> El {
    text(words.into()).font(k.ty.ui_medium).color(color).truncate().shrink()
}

fn quiet(k: &Kit, words: impl Into<String>, color: Color) -> El {
    text(words.into()).font(k.ty.small).color(color.alpha(if color == WHITE { 0.85 } else { 0.65 }))
}

fn piece(k: &Kit, word: &str, not: bool, ink: Color) -> El {
    let word = said(k, word, ink).strikes(not.then_some((0, word.len(), None)));
    row().px(7.0).py(2.0).radius(6.0).fill(ink.alpha(if ink == WHITE { 0.22 } else { 0.09 })).min_w(0.0).child(word)
}

/// The words of one line, of which one is enough.
fn choices(k: &Kit, need: &Need) -> El {
    let count = need.words.len();
    let shown = if count > MOST { MOST - 1 } else { count };
    let mut line = row().w_full().gap(6.0).flex_wrap().center_y();
    for (i, word) in need.words[..shown].iter().enumerate() {
        line = line.child_if((i > 0).then(|| quiet(k, "or", ink()))).child(piece(k, word, need.not, ink()));
    }
    line.child_if((count > shown).then(|| quiet(k, format!("or {} more", count - shown), ink())))
}

fn sheet(k: &Kit, rule: Option<&Rule>) -> El {
    let page = col().w_full().px(12.0).pt(10.0).pb(12.0 + OVERLAP).gap(9.0).corners([8.0, 8.0, 0.0, 0.0]).fill(paper());
    let Some(rule) = rule else {
        return page.child(said(k, "Which files?", ink().alpha(0.45)));
    };
    let needs = needs(rule);
    if needs.is_empty() {
        return page.child(said(k, "Everything else", ink()));
    }
    let lines = needs.iter().enumerate().map(|(i, need)| {
        // All of the lines have to fit.
        let title = if i > 0 { format!("and {}", need.title.to_lowercase()) } else { need.title.to_owned() };
        let line = (i > 0).then(|| row().w_full().h(1.0).mb(4.0).fill(ink().alpha(0.1)));
        col().w_full().gap(5.0).child_if(line).child(quiet(k, title, ink())).child(choices(k, need))
    });
    page.children(lines)
}

fn new_name(app: &App, k: &Kit) -> Option<El> {
    let line = row().w_full().gap(5.0).flex_wrap().center_y();
    match app.rule.naming {
        _ if app.rule.trash => None,
        Naming::Keep => None,
        Naming::CleanUp => Some(line.child(quiet(k, "with a clean name", WHITE))),
        Naming::Build => {
            let parts = app.rule.name.shown().into_iter().map(|(part, is_piece)| match is_piece {
                true => piece(k, part, false, WHITE),
                false => said(k, part.trim(), WHITE),
            });
            Some(line.child(quiet(k, "named", WHITE)).children(parts))
        }
    }
}

fn folder(app: &App, k: &Kit, rule: Option<&Rule>) -> El {
    let front = col().w_full().px(14.0).py(12.0).gap(7.0).radius(10.0).mt(-OVERLAP);
    let [top, bottom, _] = colors(app.rule.trash);
    let front = front.gradient(top, bottom);
    if app.rule.trash {
        let title =
            row().gap(8.0).center_y().child(icon(&super::TRASH, 16.0).color(WHITE)).child(said(k, "Trash", WHITE));
        return front.child(title);
    }
    let Some(place) = app.rule.place() else {
        return front.child(said(k, "Which folder?", WHITE.alpha(0.65)));
    };
    let steps = folders(&place).into_iter().enumerate().map(|(i, (name, each))| {
        let symbol = (i > 0).then(|| icon(&glyphs::FOLDER, 14.0).color(WHITE));
        let each = each.map(|each| quiet(k, each, WHITE));
        let indent = 16.0 * i.saturating_sub(1) as f32;
        row().w_full().pl(indent).gap(7.0).center_y().child_if(symbol).child(said(k, name, WHITE)).child_if(each)
    });
    let name = new_name(app, k)
        .map(|name| col().w_full().gap(9.0).child(row().w_full().h(1.0).fill(WHITE.alpha(0.25))).child(name));
    let also = rule.map(also_words).unwrap_or_default();
    let also = (!also.is_empty()).then(|| {
        let lines = also.into_iter().map(|words| quiet(k, words, WHITE));
        col().w_full().gap(4.0).child(row().w_full().h(1.0).mb(3.0).fill(WHITE.alpha(0.25))).children(lines)
    });
    front.children(steps).child_if(name).child_if(also)
}

/// The two colors of the front of a folder, and the one of its back.
fn colors(trash: bool) -> [Color; 3] {
    let colors = if trash { [0x7b808a, 0x5d626c, 0x474b53] } else { [0x4a9bfb, 0x1f6fe5, 0x174a99] };
    colors.map(Color::srgb)
}

/// A small one of a rule, to tell it from others.
pub fn card(k: &Kit, rule: &Rule) -> El {
    let [top, bottom, back] = colors(rule.trash);
    let back = col().pin(Some(0.0), Some(12.0), Some(0.0), Some(0.0)).radius(9.0).fill(back);
    let what = text(files_in_list(rule)).font(k.ty.small).color(ink()).truncate().shrink();
    let sheet =
        row().w_full().px(10.0).pt(8.0).pb(8.0 + OVERLAP).corners([7.0, 7.0, 0.0, 0.0]).fill(paper()).child(what);
    let names = names_like(rule).map(|name| format!("Named like {name}"));
    let names = names.or_else(|| rule.names.clean.then(|| "Names cleaned up".to_owned()));
    let to = rule.name.as_ref().map(|_| format!("To {}", place_of(rule)));
    let names: Vec<String> = to.into_iter().chain(names).chain(also_words(rule)).collect();
    let names = (!names.is_empty()).then(|| names.join(" · "));
    let names = text(names.unwrap_or_else(|| " ".into())).font(k.ty.small).color(WHITE.alpha(0.85)).truncate().shrink();
    let front = col().w_full().px(12.0).py(9.0).gap(2.0).radius(9.0).mt(-OVERLAP).gradient(top, bottom);
    let front = front.child(text(title_of(rule)).font(k.ty.ui_medium).color(WHITE).truncate().shrink()).child(names);
    col().w_full().child(back).child(row().w_full().px(8.0).child(sheet)).child(front)
}

/// The rule as it is now, or what is still missing.
pub fn picture(app: &App, k: &Kit, rule: Option<&Rule>) -> El {
    let [_, _, color] = colors(app.rule.trash);
    let back = col().pin(Some(0.0), Some(20.0), Some(0.0), Some(0.0)).radius(10.0).fill(color);
    let sheet = row().w_full().px(10.0).child(sheet(k, rule));
    let all = col().w_full().key("rule-picture").child(back).child(sheet).child(folder(app, k, rule));
    match rule {
        Some(rule) => all.role("group").label(rule_sentence(rule)),
        None => all,
    }
}
