//! What is needed to show and change names.

use rune::{El, PillStyle, icon, row, text};
use rune_kit::{Kit, TextInput, glyphs};
use sorta_core::Operation;
use sorta_core::case::Case;
use sorta_core::{n, t};

use super::{ChildIf, label};
use crate::rename::NameField;
use crate::rows::file_name;

pub const CASES: [(Case, &str); 7] = [
    (Case::Lower, "my file"),
    (Case::Title, "My File"),
    (Case::Kebab, "my-file"),
    (Case::Snake, "my_file"),
    (Case::Camel, "myFile"),
    (Case::Pascal, "MyFile"),
    (Case::Upper, "MY_FILE"),
];

/// The field for a name made of pieces.
pub fn pieces(k: &Kit, field: &NameField) -> TextInput {
    let piece = PillStyle::new().bg(k.c.text_base.alpha(0.1)).fg(k.c.text_base).radius(5.0).pad_x(6.0).margin_x(1.0);
    TextInput::new(&field.edit)
        .label(t!("New name"))
        .placeholder(t!("Press + for a part, or type"))
        .pill_style(move |_| piece)
        .pill_copy_text(|block| Some(block.to_owned()))
        .width(None)
}

pub const REGEX: &str = n!("Regular expression");
pub const REGEX_HELP: &str = n!("(\\d+) finds a number, and ${1} puts it in the new name.");

/// The old and new name of a file, side by side.
pub fn line(k: &Kit, op: &Operation, picture: El, check: El) -> El {
    let (old, new) = (file_name(&op.source).to_owned(), file_name(&op.destination).to_owned());
    let half = || row().grow(1.0).flex_basis(0.0).min_w(0.0).gap(8.0).center_y();
    let old = text(old).font(k.ty.ui).color(k.c.text_muted).truncate_middle().shrink();
    let line = row().w_full().h_full().gap(8.0).center_y().child(check).child(picture).child(half().child(old));
    let new = label(k, new).truncate_middle().shrink();
    let line = line.child(icon(&glyphs::ARROW_RIGHT, 14.0).color(k.c.icon_muted)).child(half().child(new));
    line.child_if(op.source.contains('/').then(|| super::folder::folder_in(k, &op.source).grow(0.0)))
}
