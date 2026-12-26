//! Drawings larger than an icon, in the blue of the website and the app's icon, or in the accent color. They are
//! for empty pages and previews, not for lists.

use rune::{Anim, Color, El, Icon, Shadow, col, icon, row};

use super::accent::{shade, tinted};
use super::objects;
use crate::toy::{self, AREA, Toy};

/// The two halves of a folder, 160 by 120 in a square. Files go between them.
static BACK: Icon = Icon {
    name: "sorta-folder-back",
    view: 160.0,
    body: r##"<path d="M8 20C8 11 14 6 22 6h34c5 0 9 2 12 5l9 9h61c8 0 14 6 14 14v68H8z" fill="#174a99"/>"##,
};
static FRONT: Icon = Icon {
    name: "sorta-folder-front",
    view: 160.0,
    body: r##"<defs><linearGradient id="blue" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#5aa9ff"/><stop offset="1" stop-color="#1f6fe5"/></linearGradient></defs><path d="M4 56c-.6-8 5-14 13-14h126c8 0 13.6 6 13 14l-4 48c-.7 8-6 13-14 13H22c-8 0-13.3-5-14-13z" fill="url(#blue)"/><path d="M5 52c1-6 5-9.4 12-9.4h126c7 0 11 3.4 12 9.4" fill="none" stroke="#fff" stroke-opacity=".45" stroke-width="1.3"/>"##,
};
/// Makes something a sheet of paper. Its edge shows on the light backgrounds of the app too.
pub fn paper(sheet: El) -> El {
    let ink = Color::srgb(0x1b2f55);
    let edge = Shadow { spread: 0.75, color: ink.alpha(0.24), ..Shadow::default() };
    let below = Shadow { y: 1.0, blur: 4.0, color: ink.alpha(0.16), ..Shadow::default() };
    sheet.fill(Color::WHITE).box_shadow(edge).box_shadow(below)
}

/// One drawing, 160 by 120 in a square like the folder, with its blue to fill things with.
macro_rules! drawing {
    ($(#[$about:meta])* $name:ident, $icon:ident, $id:literal, $($body:literal),+) => {
        static $icon: Icon = Icon {
            name: $id,
            view: 160.0,
            body: concat!(
                r##"<defs><linearGradient id="blue" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#5aa9ff"/><stop offset="1" stop-color="#1f6fe5"/></linearGradient></defs>"##,
                $($body),+
            ),
        };
        $(#[$about])*
        pub fn $name(width: f32) -> El {
            row().w(width).h(width * 0.75).child(icon(tinted(&$icon), width).absolute(0.0, 0.0)).a11y_hidden()
        }
    };
}

drawing!(
    /// An open folder that waits for its first file.
    open_folder,
    OPEN_FOLDER,
    "sorta-open-folder",
    r##"<path d="M16 26C16 17 22 12 30 12h28c5 0 9 2 12 5l8 8h52c8 0 14 6 14 14v64H16z" fill="#174a99"/>"##,
    r##"<path d="M2 62c-1-7 4-12 11-12h134c7 0 12 5 11 12l-9 44c-1.400 7-6 11-13 11H24c-7 0-11.600-4-13-11z" fill="url(#blue)"/>"##,
    r##"<path d="M3 58c1.500-4.500 5-6.400 10-6.400h134c5 0 8.500 1.900 10 6.400" fill="none" stroke="#fff" stroke-opacity=".45" stroke-width="1.300"/>"##,
    r##"<path d="M80 70v28M66 84h28" fill="none" stroke="#fff" stroke-opacity=".92" stroke-width="6" stroke-linecap="round"/>"##
);

drawing!(
    /// A clock that goes back, for a history that has nothing in it.
    clock,
    CLOCK,
    "sorta-clock",
    r##"<circle cx="80" cy="64" r="53" fill="#174a99"/><circle cx="80" cy="60" r="53" fill="url(#blue)"/>"##,
    r##"<path d="M28 52a53 53 0 0 1 104 0" fill="none" stroke="#fff" stroke-opacity=".45" stroke-width="1.300"/>"##,
    r##"<circle cx="80" cy="60" r="39" fill="#fff"/>"##,
    r##"<path d="M80 26v5M80 89v5M46 60h5M109 60h5" fill="none" stroke="#b9c4d6" stroke-width="3" stroke-linecap="round"/>"##,
    r##"<path d="M80 60V38M80 60L64 69" fill="none" stroke="#174a99" stroke-width="5" stroke-linecap="round"/><circle cx="80" cy="60" r="4.500" fill="#f0a58c"/>"##
);

drawing!(
    /// A magnifying glass over a page without what someone looks for.
    magnifier,
    MAGNIFIER,
    "sorta-magnifier",
    r##"<path d="M30 14c0-4 3-7 7-7h52l20 20v80c0 4-3 7-7 7H37c-4 0-7-3-7-7z" fill="#fff" stroke="#b4bfd1" stroke-width="1.500"/><path d="M89 7l20 20H94c-3 0-5-2-5-5z" fill="#cfd6e2"/>"##,
    r##"<path d="M43 34h32M43 48h52M43 62h22M43 76h18M43 90h26" fill="none" stroke="#b9c4d6" stroke-width="5" stroke-linecap="round"/>"##,
    r##"<path d="M113 91l20 20" fill="none" stroke="#174a99" stroke-width="13" stroke-linecap="round"/>"##,
    r##"<circle cx="94" cy="72" r="27" fill="#9dc8ff" fill-opacity=".8"/><circle cx="94" cy="72" r="27" fill="none" stroke="url(#blue)" stroke-width="9"/>"##,
    r##"<path d="M78 66a18 18 0 0 1 13-11" fill="none" stroke="#fff" stroke-opacity=".85" stroke-width="4" stroke-linecap="round"/>"##
);

drawing!(
    /// Two pages that aren't the same.
    twins,
    TWINS,
    "sorta-twins",
    r##"<path d="M14 26c0-4 3-7 7-7h34l17 17v66c0 4-3 7-7 7H21c-4 0-7-3-7-7z" fill="url(#blue)"/><path d="M55 19l17 17H60c-3 0-5-2-5-5z" fill="#174a99"/>"##,
    r##"<path d="M27 52h32M27 66h32M27 80h20" fill="none" stroke="#fff" stroke-opacity=".85" stroke-width="5" stroke-linecap="round"/>"##,
    r##"<path d="M88 26c0-4 3-7 7-7h34l17 17v66c0 4-3 7-7 7H95c-4 0-7-3-7-7z" fill="#fff" stroke="#b4bfd1" stroke-width="1.500"/><path d="M129 19l17 17h-12c-3 0-5-2-5-5z" fill="#cfd6e2"/>"##,
    r##"<circle cx="106" cy="58" r="7" fill="#f0a58c"/><path d="M96 94l14-17 9 9 7-8 12 16z" fill="#9cc9ae"/>"##
);

drawing!(
    /// A padlock, for a folder that Sorta leaves alone.
    padlock,
    PADLOCK,
    "sorta-padlock",
    r##"<path d="M54 56V38a26 26 0 0 1 52 0v18" fill="none" stroke="#174a99" stroke-width="12"/>"##,
    r##"<rect x="34" y="50" width="92" height="66" rx="14" fill="url(#blue)"/><path d="M35 62c1-7 6-11.400 13-11.400h64c7 0 12 4.400 13 11.400" fill="none" stroke="#fff" stroke-opacity=".45" stroke-width="1.300"/>"##,
    r##"<circle cx="80" cy="78" r="8" fill="#fff"/><path d="M80 80v16" stroke="#fff" stroke-width="7" stroke-linecap="round"/>"##
);

drawing!(
    /// Only the outline of a folder, because it isn't there or can't be opened.
    lost_folder,
    LOST_FOLDER,
    "sorta-lost-folder",
    r##"<path d="M10 24C10 15 16 10 24 10h31c5 0 9 2 12 5l9 9h60c8 0 14 6 14 14v64c0 8-6 14-14 14H24c-8 0-14-6-14-14z" fill="#5aa9ff" fill-opacity=".14" stroke="#3b8bf0" stroke-width="4" stroke-dasharray="9 8" stroke-linecap="round"/>"##,
    r##"<path d="M66 56a14 14 0 1 1 20 12.500c-4 2-6 4.500-6 9" fill="none" stroke="#3b8bf0" stroke-width="6.500" stroke-linecap="round"/><circle cx="80" cy="92" r="4.500" fill="#3b8bf0"/>"##
);

/// The folder of "All sorted", whose papers can be flicked about.
pub fn playground(toy: &Toy) -> El {
    const WIDTH: f32 = 104.0;
    const PAPER: (f32, f32) = (34.0, 42.0);
    let (left, top) = ((AREA.0 - WIDTH) / 2.0, 66.0);
    let mut area = row().w(AREA.0).h(AREA.1).child(icon(tinted(&BACK), WIDTH).absolute(left, top));
    for (i, loose) in toy.papers.iter().enumerate() {
        let [x, y] = toy::home(i);
        let [x, y] = [x + loose.at[0] - PAPER.0 / 2.0, y + loose.at[1] - PAPER.1 / 2.0];
        let color = [0xf0a58c, 0x9cc9ae, 0x9dbbe8][i % 3];
        let line = |w: f32| row().w(w).h(2.0).radius(1.0).fill(Color::srgb(color));
        let sheet = col().absolute(x, y).w(PAPER.0).h(PAPER.1).radius(3.0);
        let sheet = paper(sheet).pt(8.0).pl(6.0).gap(4.0).child(line(18.0)).child(line(22.0)).child(line(14.0));
        area = area.child(sheet.rotate(toy::lie(i) + loose.turn).rotate_motion(Anim::INSTANT));
    }
    area.child(icon(tinted(&FRONT), WIDTH).absolute(left, top))
}

/// The same folder for a line of a list, `width` by six sevenths of it. The more `files` it has, the fuller it
/// looks. `open` draws it open.
pub fn folder(width: f32, files: usize, open: bool) -> El {
    drawn(width, files, open, None)
}

/// In the accent color, or in `tint` for a folder that isn't one where files go.
fn drawn(width: f32, files: usize, open: bool, tint: Option<Color>) -> El {
    // Drawn for 28 points.
    let at = |points: f32| points * width / 28.0;
    let sheets: &[(f32, f32, u32)] = match files {
        0 => &[],
        1 => &[(9.0, -0.07, 0xffffff)],
        2..=4 => &[(5.0, -0.16, 0xffffff), (12.0, 0.13, 0xd8e8ff)],
        _ => &[(3.5, -0.2, 0xf6c7b6), (14.0, 0.18, 0xbfe0cd), (9.0, -0.02, 0xffffff)],
    };
    // The papers and the front, as they lie when it is shut or open.
    let inside = |open: bool| {
        let mut layer = row().absolute(0.0, 0.0).w(width).h(at(24.0));
        for (i, &(x, turn, color)) in sheets.iter().enumerate() {
            let (y, turn) = if open { (at(-0.5), turn * 1.5) } else { (at(2.5), turn) };
            let edge = Shadow { spread: 0.6, color: Color::srgb(0x1b2f55).alpha(0.3), ..Shadow::default() };
            let sheet = col().absolute(at(x), y).w(at(10.0)).h(at(13.0)).radius(at(1.5));
            // Named, so that a paper never turns into the lid when there are fewer.
            // One paper has a little of the folder's color.
            let color = if color == 0xd8e8ff { shade(color) } else { Color::srgb(color) };
            layer = layer.child(sheet.fill(color).box_shadow(edge).rotate(turn).key(format!("sheet:{i}")));
        }
        let lid = match tint {
            Some(tint) => icon(&TINTED_LID, width).color(tint),
            None => icon(tinted(if open { &LID_OPEN } else { &LID }), width),
        };
        layer.child(lid.absolute(0.0, 0.0).key("lid"))
    };
    let behind = match tint {
        Some(tint) => icon(&TINTED_BACK, width).color(tint),
        None => icon(tinted(&SMALL_BACK), width),
    };
    let back = row().w(width).h(at(24.0)).child(behind.absolute(0.0, 0.0));
    back.child(inside(open)).a11y_hidden()
}

/// A folder that someone added to Sorta, with what it is for on its front. It is gray, or the color that was picked
/// for it, so that it isn't taken for one that files move to. `symbol` is its icon in the sidebar, and a plain folder
/// has none to add.
pub fn added_folder(width: f32, files: usize, symbol: &'static Icon, picked: Option<Color>) -> El {
    let folder = drawn(width, files, false, Some(picked.unwrap_or(Color::srgb(0x80858f))));
    if std::ptr::eq(symbol, &objects::PLAIN_FOLDER) {
        return folder;
    }
    // In the middle of the front, which covers the lower part of the folder.
    let size = width * 0.5;
    let mark = icon(symbol, size).color(Color::srgb(0xffffff));
    folder.child(mark.absolute((width - size) / 2.0, width * 15.6 / 28.0 - size / 2.0))
}

/// The back is the front's color, made darker.
static TINTED_BACK: Icon = Icon {
    name: "sorta-tinted-folder-back",
    view: 28.0,
    body: r##"<path d="M2 5c0-1.700 1.300-3 3-3h6c1 0 1.800.400 2.400 1.100L15 5h8c1.700 0 3 1.300 3 3v13H2z" fill="currentColor"/><path d="M2 5c0-1.700 1.300-3 3-3h6c1 0 1.800.400 2.400 1.100L15 5h8c1.700 0 3 1.300 3 3v13H2z" fill="#000" fill-opacity=".32"/>"##,
};
static TINTED_LID: Icon = Icon {
    name: "sorta-tinted-folder-front",
    view: 28.0,
    body: r##"<path d="M1 11c-.1-1.200.900-2 2-2h22c1.100 0 2.100.8 2 2l-.8 9.800c-.1 1.300-1.200 2.200-2.500 2.200H4.300c-1.300 0-2.4-.9-2.500-2.200z" fill="currentColor"/><path d="M1.500 10.500c.3-.6.900-.9 1.700-.9h21.600c.8 0 1.400.3 1.7.9" fill="none" stroke="#fff" stroke-opacity=".4" stroke-width=".8"/>"##,
};

static SMALL_BACK: Icon = Icon {
    name: "sorta-small-folder-back",
    view: 28.0,
    body: r##"<path d="M2 5c0-1.700 1.300-3 3-3h6c1 0 1.800.400 2.400 1.100L15 5h8c1.700 0 3 1.300 3 3v13H2z" fill="#174a99"/>"##,
};
static LID: Icon = Icon {
    name: "sorta-small-folder-front",
    view: 28.0,
    body: r##"<defs><linearGradient id="blue" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#5aa9ff"/><stop offset="1" stop-color="#1f6fe5"/></linearGradient></defs><path d="M1 11c-.1-1.200.900-2 2-2h22c1.100 0 2.100.8 2 2l-.8 9.800c-.1 1.300-1.200 2.200-2.500 2.200H4.300c-1.300 0-2.4-.9-2.500-2.200z" fill="url(#blue)"/><path d="M1.500 10.500c.3-.6.900-.9 1.700-.9h21.600c.8 0 1.400.3 1.700.9" fill="none" stroke="#fff" stroke-opacity=".5" stroke-width=".8"/>"##,
};
static LID_OPEN: Icon = Icon {
    name: "sorta-small-folder-front-open",
    view: 28.0,
    body: r##"<defs><linearGradient id="blue" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#6db5ff"/><stop offset="1" stop-color="#1f6fe5"/></linearGradient></defs><path d="M0 14.500c-.2-1.200.8-2 1.9-2h24.200c1.100 0 2.1.8 1.9 2l-1.700 6.700c-.3 1.1-1.3 1.8-2.4 1.8H4.100c-1.1 0-2.1-.7-2.4-1.8z" fill="url(#blue)"/><path d="M.6 13.900c.3-.5.8-.8 1.5-.8h23.800c.7 0 1.2.3 1.5.8" fill="none" stroke="#fff" stroke-opacity=".55" stroke-width=".8"/>"##,
};

/// What a file with this ending looks like, such as `pdf` or `jpg`, in a square `size` points wide. A file
/// without a known ending is a plain page.
pub fn file_kind(ending: &str, size: f32) -> El {
    let symbol = icon(objects::file(&ending.to_lowercase()), size);
    row().w(size).min_w(size).h(size).child(symbol).a11y_hidden()
}
