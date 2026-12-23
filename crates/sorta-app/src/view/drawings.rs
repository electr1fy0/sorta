//! Drawings larger than an icon, in the blue of the website and the app's icon. They are for empty pages and
//! previews, not for lists.

use rune::{Color, El, Icon, col, icon, row};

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
fn paper() -> Color {
    Color::srgb(0xf4f3ef)
}

/// A folder with a few files in it. It is three quarters as high as it is wide.
pub fn full_folder(width: f32) -> El {
    // Drawn for 92 points.
    let at = |points: f32| points * width / 92.0;
    let sheet = |x: f32, y: f32, turn: f32, ink: u32| {
        let line = |w: f32| row().w(at(w)).h(at(2.0)).radius(at(1.0)).fill(Color::srgb(ink));
        let sheet = col().absolute(at(x), at(y)).w(at(34.0)).h(at(42.0)).radius(at(3.0)).fill(paper());
        sheet.pt(at(8.0)).pl(at(6.0)).gap(at(4.0)).child(line(18.0)).child(line(22.0)).rotate(turn)
    };
    row()
        .w(width)
        .h(width * 0.75)
        .child(icon(&BACK, width).absolute(0.0, 0.0))
        .child(sheet(14.0, 7.0, -0.1, 0xf0a58c))
        .child(sheet(44.0, 7.0, 0.09, 0x9cc9ae))
        .child(sheet(29.0, 3.0, 0.0, 0x9dbbe8))
        .child(icon(&FRONT, width).absolute(0.0, 0.0))
        .a11y_hidden()
}
