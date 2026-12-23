//! Draws the folders that catch the files after a sort, and the folder of a page with nothing left to sort.
//! `crate::show` moves them.

use rune::{Align, Color, El, Icon, Shadow, SurfaceFit, col, icon, row, text};
use rune_kit::{Kit, glyphs};

use super::{files, heading, muted, small};
use crate::show::{Card, Folder, Show};
use crate::state::App;

/// The two halves of a folder, 160 by 120 in a square. The files go between them.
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

/// The show, over the list. A press ends it.
pub fn stage(app: &App, show: &Show, k: &Kit) -> El {
    let mut stage = col().key("show").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).clip_soft(0.0);
    for (n, folder) in show.folders.iter().enumerate() {
        stage = stage.child(back(folder, show.width, k).key(format!("back:{n}")).paint_order(0));
        stage = stage.child(front(folder, show.width).key(format!("front:{n}")).paint_order(2));
    }
    for (i, card) in show.cards.iter().enumerate() {
        let order = if card.inside { 1 } else { 3 };
        stage = stage.child(flying(app, card, show.width).key(format!("card:{i}")).paint_order(order));
    }
    // The message below it says the same in words.
    stage.live_opacity(&show.opacity).on_press(|app: &mut App| app.end_show()).tab_index(-1).a11y_hidden()
}

fn part(folder: &Folder, width: f32) -> El {
    let part = col().absolute(0.0, 0.0).w(width).items_center();
    part.live_offset(&folder.offset).live_opacity(&folder.opacity)
}

/// Half a folder. The icon is a square, of which the folder is the upper three quarters.
fn half(symbol: &'static Icon, width: f32) -> El {
    row().w(width).h(width * 0.75).child(icon(symbol, width).absolute(0.0, 0.0))
}

fn back(folder: &Folder, width: f32, k: &Kit) -> El {
    let name = text(folder.name.clone()).font(k.ty.ui_medium).color(k.c.text_base).truncate_middle();
    // Nothing yet, but as tall as with a number.
    let count = match folder.count() {
        0 => " ".to_owned(),
        count => count.to_string(),
    };
    part(folder, width)
        .child(half(&BACK, width).origin(0.5, 1.0).live_scale(&folder.scale))
        .child(name.max_w(width * 1.2).mt(6.0))
        .child(small(k, count))
}

fn front(folder: &Folder, width: f32) -> El {
    let front = half(&FRONT, width).origin(0.5, 1.0).perspective(500.0).live_rotate_x(&folder.lid);
    part(folder, width).child(row().origin(0.5, 1.0).live_scale(&folder.scale).child(front))
}

fn flying(app: &App, card: &Card, width: f32) -> El {
    let side = width * 0.52;
    let sheet = match &card.picture {
        Some(picture) => {
            let (w, h) = picture.size();
            let (w, h) = (w.max(1) as f32, h.max(1) as f32);
            let scale = side / w.max(h);
            row().w((w * scale).max(14.0)).h((h * scale).max(14.0)).pixels_fit(picture, SurfaceFit::Fill)
        }
        None => {
            let kind = files::kind(app, &card.file);
            let mark = icon(kind, side * 0.42).color(ink(kind));
            row().w(side * 0.8).h(side).center_y().justify_center().child(mark)
        }
    };
    let sheet = sheet.fill(paper()).radius(3.0).border(1.5, paper());
    let sheet = sheet.box_shadow(Shadow { y: 2.0, blur: 7.0, color: Color::BLACK.alpha(0.28), ..Shadow::default() });
    // Its middle is at the offset.
    let half = side / 2.0;
    row()
        .absolute(-half, -half)
        .size(side, side)
        .center_y()
        .justify_center()
        .child(sheet)
        .live_offset(&card.offset)
        .live_opacity(&card.opacity)
        .live_scale(&card.scale)
        .live_rotation(&card.turn)
}

/// The colour of what a file without a picture is.
fn ink(kind: &'static Icon) -> Color {
    let inks = [
        (&glyphs::FILE_TEXT, 0x2b6fd6),
        (&files::TABLE, 0x2f9e63),
        (&files::MUSIC, 0xf0643c),
        (&files::FILM, 0x7a5cff),
        (&files::ARCHIVE, 0xc58a1b),
        (&glyphs::FILE_IMAGE, 0xd9467b),
    ];
    let known = inks.iter().find(|(symbol, _)| std::ptr::eq(*symbol, kind));
    Color::srgb(known.map_or(0x7d818a, |(_, ink)| *ink))
}

/// A page with nothing left to do: one closed folder with everything in it.
pub fn all_sorted(k: &Kit) -> El {
    const WIDTH: f32 = 92.0;
    let sheet = |x: f32, y: f32, turn: f32, ink: u32| {
        let line = |w: f32| row().w(w).h(2.0).radius(1.0).fill(Color::srgb(ink));
        let sheet = col().absolute(x, y).w(34.0).h(42.0).radius(3.0).fill(paper()).pt(8.0).pl(6.0).gap(4.0);
        sheet.child(line(18.0)).child(line(22.0)).rotate(turn)
    };
    let drawing = row()
        .w(WIDTH)
        .h(WIDTH * 0.75)
        .child(icon(&BACK, WIDTH).absolute(0.0, 0.0))
        .child(sheet(14.0, 7.0, -0.1, 0xf0a58c))
        .child(sheet(44.0, 7.0, 0.09, 0x9cc9ae))
        .child(sheet(29.0, 3.0, 0.0, 0x9dbbe8))
        .child(icon(&FRONT, WIDTH).absolute(0.0, 0.0))
        .a11y_hidden();
    col()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .gap(6.0)
        .padding(32.0)
        .child(drawing)
        .child(text("All sorted").font(heading(k)).color(k.c.text_base).role("heading").mt(10.0))
        .child(muted(k, "Every file here is where your rules want it.").wrap().max_w(420.0).align(Align::Center))
}
