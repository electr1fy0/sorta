//! The accent color: what ticks, switches, links and marked words are drawn in.

use rune::{Color, Cursor, El, row, tok};
use rune_kit::{Kit, legible};
use sorta_core::i18n::tr;
use sorta_core::{n, t};

use super::small;
use crate::state::App;

/// Whatever color the computer uses.
pub const SYSTEM: &str = "system";
/// Sorta's own, which isn't saved.
pub const USUAL: &str = "blue";

/// What can be picked: the key that is saved, what it is called, and its place among Rune's accents, which are as
/// light as each other and have a second one for the dark look.
pub const CHOICES: [(&str, &str, usize); 6] = [
    (USUAL, n!("Blue accent"), 0),
    ("purple", n!("Purple accent"), 1),
    ("pink", n!("Pink accent"), 2),
    ("orange", n!("Orange accent"), 3),
    ("green", n!("Green accent"), 4),
    ("graphite", n!("Graphite accent"), 5),
];

/// The picked color, or Sorta's own if there is no such choice.
pub fn color(picked: Option<&str>, system: Color, dark: bool) -> Color {
    if picked == Some(SYSTEM) {
        return system;
    }
    let choice = CHOICES.iter().find(|(key, ..)| Some(*key) == picked);
    tok::accent(choice.map_or(0, |&(.., at)| at), dark)
}

/// What is drawn on top of the color.
pub fn mark(accent: Color) -> Color {
    // White gets lost on yellow, which a computer's own color can be.
    if accent.luminance() > 0.5 { Color::srgb(0x1b2438) } else { Color::WHITE }
}

/// Puts the color everywhere the kit has its blue.
pub fn apply(k: &mut Kit, accent: Color) {
    // Words and thin lines need more contrast than areas do. Sorta's blue has this much.
    let ink = legible(accent, k.c.bg_base, 4.0);
    (k.c.bg_accent, k.c.border_focus) = (accent, ink);
    (k.c.text_accent, k.c.icon_accent) = (ink, ink);
}

/// Marked words on glass, which is grayer than the page. Over a white window, the system's dark glass is a middle gray.
pub fn on_glass(k: &mut Kit) {
    let glass = Color::srgb(if k.dark { 0x4c4c4f } else { 0xd8d8dc });
    k.c.text_accent = legible(k.c.text_accent, glass, 4.5);
}

/// The colors to pick from, for Settings.
pub fn picker(app: &App, k: &Kit, system: Color) -> El {
    let picked = app.settings.accent.as_deref();
    // A key that this version doesn't know is drawn as the usual one.
    let known = picked.filter(|picked| *picked == SYSTEM || CHOICES.iter().any(|(key, ..)| key == picked));
    let picked = known.unwrap_or(USUAL);
    let cell = |key: &'static str, name: &str, color: Color| {
        let on = picked == key;
        let dot = row().size(14.0, 14.0).radius(7.0).fill(color);
        // A ring around the picked one.
        let ring = row().size(22.0, 22.0).radius(11.0).center_y().justify_center().child(dot).a11y_hidden();
        let ring = if on { ring.border(1.5, color) } else { ring };
        let cell = row().h(28.0).min_w(28.0).gap(4.0).center_y().justify_center().radius(k.radius.md);
        cell.hover_fill(k.c.hover)
            .cursor(Cursor::Pointer)
            .role("radio")
            .checked(on)
            .label(name.to_owned())
            .focusable(true)
            .on_press(move |app: &mut App| app.set_accent(key))
            .child(ring)
            .key(format!("accent:{key}"))
    };
    let words = small(k, t!("System")).color(k.c.text_base).a11y_hidden();
    let mut line = row().role("radiogroup").label(t!("Accent color")).gap(2.0).center_y().shrink();
    line = line.child(cell(SYSTEM, t!("System"), system).pl(3.0).pr(8.0).child(words));
    for (key, name, _) in CHOICES {
        line = line.child(cell(key, tr(name), color(Some(key), system, k.dark)));
    }
    line
}
