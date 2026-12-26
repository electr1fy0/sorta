//! The pictures of the first launch: files that fly into folders, what else happens to a file, and asking an
//! agent in one's own words.

use rune::{Anim, El, col, icon, row, text};
use rune_kit::Kit;
use sorta_core::i18n::tr;
use sorta_core::{n, t};

use super::pages::ARROW;
use super::{accent, drawings, label, small};

/// A time at which the first picture says the most, for when nothing moves.
pub const RESTING: f64 = 1.5;
/// How long it takes until the files are loose again.
const ROUND: f64 = 5.5;

/// How far something is that starts at `from` and takes `long`, slowing down at the end.
fn eased(t: f64, from: f64, long: f64) -> f32 {
    let part = ((t - from) / long).clamp(0.0, 1.0) as f32;
    1.0 - (1.0 - part).powi(3)
}

fn paper(ending: &str) -> El {
    let sheet = col().w(34.0).h(42.0).radius(4.0).items_center().justify_center();
    drawings::paper(sheet).child(drawings::file_kind(ending, 22.0))
}

/// Loose files, which go one after another into the folder for their kind.
pub fn flying(t: f64, k: &Kit) -> El {
    const WIDE: f32 = 320.0;
    const FOLDER: f32 = 72.0;
    let t = t % ROUND;
    // Where each file lies at first, how it is turned, and the folder that it goes to.
    let files: [(&str, f32, f32, f32, usize); 7] = [
        ("jpg", 20.0, 14.0, -0.25, 0),
        ("pdf", 70.0, 40.0, 0.18, 1),
        ("mp3", 116.0, 4.0, -0.1, 2),
        ("png", 158.0, 36.0, 0.3, 0),
        ("docx", 200.0, 8.0, -0.2, 1),
        ("m4a", 238.0, 42.0, 0.12, 2),
        ("heic", 274.0, 12.0, 0.22, 0),
    ];
    let left = |folder: usize| 22.0 + folder as f32 * 102.0;
    let mut stage = row().w(WIDE).h(200.0);
    let mut count = [0usize; 3];
    let mut flights = Vec::new();
    for (i, (ending, x, y, turn, to)) in files.into_iter().enumerate() {
        let start = 1.0 + i as f64 * 0.28;
        let gone = eased(t, start, 0.55);
        if gone >= 1.0 {
            count[to] += 1;
            continue;
        }
        // Back again at the start of the next round.
        let shown = eased(t, i as f64 * 0.05, 0.3);
        let at = (left(to) + (FOLDER - 34.0) / 2.0, 104.0);
        let lift = (gone * std::f32::consts::PI).sin() * 26.0;
        let (x, y) = (x + (at.0 - x) * gone, y + (at.1 - y) * gone - lift);
        let sheet = paper(ending).absolute(x, y).rotate(turn * (1.0 - gone)).rotate_motion(Anim::INSTANT);
        flights.push(sheet.opacity(shown).opacity_motion(Anim::INSTANT));
    }
    for (i, name) in [n!("Pictures"), n!("Documents"), n!("Music")].into_iter().enumerate() {
        let near = files.iter().enumerate().any(|(n, file)| {
            let start = 1.0 + n as f64 * 0.28;
            file.4 == i && t > start + 0.2 && t < start + 0.6
        });
        let folder = drawings::folder(FOLDER, count[i] * 2, near);
        stage = stage.child(row().absolute(left(i), 112.0).child(folder));
        let name = row().w(FOLDER).justify_center().child(small(k, tr(name)));
        stage = stage.child(name.absolute(left(i), 200.0 - 18.0));
    }
    for sheet in flights {
        stage = stage.child(sheet);
    }
    stage.a11y_hidden()
}

/// A new file on its way into a folder, `part` of the way down.
pub fn drop_in(part: f32) -> El {
    let fall = part.clamp(0.0, 1.0).powi(2);
    let sheet = col().w(12.0).h(15.0).radius(2.0);
    let sheet = drawings::paper(sheet).absolute(12.0, -10.0 + 20.0 * fall);
    let sheet = sheet.rotate(-0.3 * (1.0 - fall)).rotate_motion(Anim::INSTANT);
    let folder = row().absolute(0.0, 6.0).child(drawings::folder(36.0, 0, true));
    row().w(36.0).h(38.0).child(sheet).child(folder).a11y_hidden()
}

/// One more thing that Sorta does. The file's new self comes in `t` seconds ago.
pub fn before_after(k: &Kit, what: &str, from: &str, to: &str, t: f64) -> El {
    let file = |name: &str| {
        let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
        let picture = match name {
            "Trash" => icon(&super::TRASH, 18.0).color(k.c.icon_base),
            _ => drawings::file_kind(ending, 18.0),
        };
        let name = if name == "Trash" { t!("Trash") } else { name };
        let name = small(k, name.to_owned()).truncate_middle().shrink().min_w(0.0);
        row().grow(1.0).w(0.0).min_w(0.0).gap(6.0).center_y().child(picture).child(name)
    };
    let came = eased(t, 0.0, 0.5);
    let change = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(file(from))
        .child(icon(&ARROW, 14.0).color(k.c.icon_muted))
        .child(file(to).opacity(came).opacity_motion(Anim::INSTANT));
    col()
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .radius(k.radius.lg)
        .border(1.0, k.c.border_base)
        .child(label(k, what.to_owned()))
        .child(change)
}

/// What one says to an agent, and what comes back.
pub fn chat(k: &Kit) -> El {
    let ask = row()
        .px(14.0)
        .py(9.0)
        .radius(16.0)
        .fill(k.c.bg_accent)
        .child(text(t!("Sort my Downloads")).font(k.ty.ui_medium).color(accent::mark(k.c.bg_accent)));
    let answer = row()
        .px(14.0)
        .py(8.0)
        .gap(8.0)
        .center_y()
        .radius(16.0)
        .fill(k.c.hover)
        .child(drawings::folder(26.0, 5, true))
        .child(label(k, t!("Done, all put away.")));
    col()
        .w(280.0)
        .gap(8.0)
        .child(row().w_full().justify_end().child(ask))
        .child(row().w_full().child(answer))
        .a11y_hidden()
}
