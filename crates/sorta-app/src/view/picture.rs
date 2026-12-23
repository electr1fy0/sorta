//! A small picture of a rule: a sheet with what it is for, on its way into the folder it goes to.

use rune::{Color, El, col, row, text};
use rune_kit::Kit;
use sorta_core::config::Rule;

use crate::rule::{also_words, files_in_list, names_like, place_of, title_of};

/// How far the folder reaches over the sheet.
const OVERLAP: f32 = 12.0;

const WHITE: Color = Color::WHITE;

fn paper() -> Color {
    Color::srgb(0xf4f3ef)
}

fn ink() -> Color {
    Color::srgb(0x24262b)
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
