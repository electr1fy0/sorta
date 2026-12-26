//! The folder as it was: the folders that Sorta filled above, the files at its top below, and a slider with a
//! stop for each change. `crate::back` says where every file is.

use sorta_core::{t, tn};

use rune::{Align, El, Icon, TextStyle, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Slider, Spinner};

use super::{ChildIf, centered_under, drawings, files, heading, muted, objects, small};
use crate::back::{Back, FILES_TOP, FOLDER, MARGIN, TILE, TRASH};
use crate::history::{day_name, short_day};
use crate::rows::{file_name, files as count};
use crate::shortcuts::Command;
use crate::state::App;

/// How large the drawings are.
const DRAWING: f32 = 48.0;
const PICTURE: f32 = 44.0;
/// How wide the knob of the slider is, about.
const KNOB: f32 = 16.0;
/// A day's name under the slider takes about this much room.
const LABEL: f32 = 96.0;

pub fn page(app: &App, k: &Kit) -> El {
    let Some(back) = app.looking_back() else { return col() };
    let Some(rewind) = &back.rewind else {
        return col()
            .w_full()
            .h_full()
            .items_center()
            .justify_center()
            .gap(12.0)
            .child(Spinner::new().build(k))
            .child(muted(k, t!("Reading what happened here…")).role("status"));
    };
    if rewind.stops.is_empty() {
        return centered_under(
            k,
            drawings::clock(92.0).mb(4.0),
            t!("Nothing to go back to yet"),
            t!("After Sorta has moved files here, you can see how the folder looked before."),
        )
        .key("nothing-back");
    }
    col().w_full().h_full().child(title(back, k)).child(stage(app, back, k)).child(timeline(app, back, k))
}

/// The time of the chosen moment, and what going there would do.
fn title(back: &Back, k: &Kit) -> El {
    let stop = back.rewind.as_ref().and_then(|rewind| rewind.stops.get(back.at));
    let (title, detail) = match stop {
        None => (t!("Now").to_owned(), t!("Drag the slider to see how this folder looked before.").to_owned()),
        Some(stop) => {
            let zoned = stop.at.to_zoned(jiff::tz::TimeZone::system());
            let time = zoned.strftime("%H:%M").to_string();
            let when = t!("{day}, {time}", day = day_name(zoned.date()), time = time);
            let (comes, stays) = back.goes;
            let mut detail = tn!(comes, "1 file goes back.", "{n} files go back.");
            if stays > 0 {
                detail = format!(
                    "{detail} {}",
                    tn!(stays, "1 file can't, and is dashed.", "{n} files can't, and are dashed.")
                );
            }
            (when, detail)
        }
    };
    col()
        .w_full()
        .items_center()
        .pt(12.0)
        .gap(2.0)
        .child(text(title).font(heading(k)).color(k.c.text_base).role("heading").key("moment"))
        .child(muted(k, detail).key("moment-detail").role("status"))
}

fn stage(app: &App, back: &Back, k: &Kit) -> El {
    let mut stage = col().w_full().grow(1.0).min_h(0.0).key("stage").clip_soft(0.0);
    let counts = &back.counts;
    let left = back.shelf_left();
    let shelf = back.shelf();
    let place = |n: usize| col().absolute(left + n as f32 * FOLDER.0, 8.0).w(FOLDER.0).items_center().gap(2.0);
    for (n, folder) in back.folders.iter().take(shelf).enumerate() {
        let number = counts.get(folder.as_str()).copied().unwrap_or(0);
        let trash = folder == TRASH;
        let name = if trash { t!("Trash").to_owned() } else { file_name(folder).to_owned() };
        let drawn = if trash {
            row().h(DRAWING * 24.0 / 28.0).center_y().child(icon(&objects::BIN, DRAWING - 8.0).color(k.c.icon_base))
        } else {
            drawings::folder(DRAWING, number, back.is_busy(folder))
        };
        let said = format!("{name}, {}", count(number));
        let name = text(name).font(k.ty.ui_medium).color(k.c.text_base).truncate_middle().max_w(FOLDER.0 - 8.0);
        let folder = place(n).child(drawn).child(name).child(small(k, count(number)));
        // An empty one steps back.
        let folder = folder.opacity(if number == 0 { 0.45 } else { 1.0 });
        stage = stage.child(folder.role("group").label(said).key(format!("past-folder:{n}")));
    }
    if shelf < back.folders.len() {
        let others = back.folders.len() - shelf;
        let number: usize =
            back.folders[shelf..].iter().map(|name| counts.get(name.as_str()).copied().unwrap_or(0)).sum();
        let name = tn!(others, "1 more folder", "{n} more folders");
        let folder = place(shelf).child(drawings::folder(DRAWING, number, false));
        stage = stage.child(folder.child(small(k, name)).child(small(k, count(number))).key("more-folders"));
    }
    stage = stage.child(
        row().absolute(MARGIN, FILES_TOP - 12.0).w((back.size.0 - 2.0 * MARGIN).max(0.0)).h(1.0).fill(k.c.border_muted),
    );
    for tile in &back.tiles {
        let Some(there) = back.there(tile.item, back.at) else { continue };
        let item = &back.items[tile.item];
        let path = back.path_of(tile.item);
        let pixels = path.and_then(|path| app.pictures.get(path, &app.link));
        let file = path.map_or(there.name.to_owned(), |path| path.to_string_lossy().into_owned());
        let picture = if item.folder {
            drawings::folder(PICTURE, 3, false)
        } else {
            files::picture_sized(app, k, &file, pixels.as_ref(), PICTURE)
        };
        let mut frame = row().w(PICTURE + 14.0).h(PICTURE + 10.0).center_y().justify_center().radius(k.radius.md);
        if there.stays.is_some() {
            frame = frame.border(1.0, k.c.text_faint).border_dash(4.0, 3.0);
        }
        let color = if there.stays.is_some() { k.c.text_muted } else { k.c.text_base };
        let name = text(there.name.to_owned()).font(k.ty.small).color(color).truncate_middle().max_w(TILE.0 - 10.0);
        let mut slip = col()
            .absolute(0.0, 0.0)
            .w(TILE.0)
            .h(TILE.1)
            .items_center()
            .gap(2.0)
            .live_offset(&tile.offset)
            .live_opacity(&tile.opacity)
            .live_scale(&tile.scale)
            .child(frame.child(picture))
            .child(name);
        let mut said = there.name.to_owned();
        if let Some(why) = there.stays {
            let line = TextStyle { size: 11.0, ..k.ty.small };
            slip = slip.child(text(why.to_owned()).font(line).color(k.c.text_faint).truncate().max_w(TILE.0 - 8.0));
            said = t!("{name} stays: {reason}", name = there.name, reason = why);
            slip = slip.help(said.clone()).focusable(true);
        } else if there.later {
            said = t!("{name}, arrived later", name = there.name);
            slip = slip.help(t!("Arrived later"));
        }
        stage = stage.child(slip.role("listitem").label(said).key(format!("tile:{}", tile.item)));
    }
    if back.more > 0 {
        let shown = back.total - back.more;
        let [x, y] = back.slot(shown);
        let more = col().absolute(x, y).w(TILE.0).h(PICTURE + 10.0).items_center().justify_center();
        stage = stage.child(more.child(muted(k, t!("{n} more", n = back.more))).key("more-files"));
    }
    stage.on_layout_tx(|app: &mut App, [_, _, width, height], tx: &mut Tx| {
        if app.size_the_past((width, height)) {
            tx.animated();
        }
    })
}

/// The slider, what is under each of its stops, and the buttons.
fn timeline(app: &App, back: &Back, k: &Kit) -> El {
    let moments = back.moments();
    let width = app.timeline_width;
    let Some(rewind) = &back.rewind else { return col() };
    let chosen = match rewind.stops.get(back.at) {
        None => t!("Now").to_owned(),
        Some(stop) => {
            let zoned = stop.at.to_zoned(jiff::tz::TimeZone::system());
            let time = zoned.strftime("%H:%M").to_string();
            t!("{day}, {time}", day = day_name(zoned.date()), time = time)
        }
    };
    let slider = Slider::new("back-time", back.at as f32)
        .range(0.0..=moments as f32)
        .step(1.0)
        .fill()
        .value_text(chosen)
        .on_change_tx(|app: &mut App, value, _, tx| app.see_moment(value.round() as usize, tx))
        .build(k)
        .label(t!("Go back in time"));

    // Under the knob at each stop.
    let at = |i: usize| KNOB / 2.0 + (width - KNOB).max(0.0) * i as f32 / moments.max(1) as f32;
    let mut marks = col().w_full().h(30.0);
    if width > 0.0 {
        // With too many to tell apart, only the days are named.
        if (width - KNOB) / moments.max(1) as f32 >= 7.0 {
            for (i, stop) in rewind.stops.iter().enumerate() {
                // Larger for more files.
                let size = (3.0 + (stop.moved.max(1) as f32).log10() * 2.5).min(9.0);
                let color = if i < back.at { k.c.text_faint } else { k.c.bg_accent };
                marks = marks.child(
                    row().absolute(at(i) - size / 2.0, 4.0 - size / 2.0).w(size).h(size).radius(size / 2.0).fill(color),
                );
            }
        }
        let mut free = 0.0;
        let mut day = None;
        for (i, stop) in rewind.stops.iter().enumerate() {
            let date = stop.at.to_zoned(jiff::tz::TimeZone::system()).date();
            if day.replace(date) == Some(date) {
                continue;
            }
            let x = (at(i) - LABEL / 2.0).clamp(0.0, (width - LABEL).max(0.0));
            if x < free || x + LABEL > width - LABEL / 2.0 {
                continue;
            }
            free = x + LABEL + 8.0;
            let name = TextStyle { size: 11.0, ..k.ty.small };
            let name = text(short_day(date)).font(name).color(k.c.text_muted).truncate().align(Align::Center);
            marks = marks.child(row().absolute(x, 10.0).w(LABEL).justify_center().child(name));
        }
        let now = text(t!("Now")).font(TextStyle { size: 11.0, ..k.ty.small }).color(k.c.text_muted);
        marks = marks.child(row().absolute((width - LABEL).max(0.0), 10.0).w(LABEL).justify_end().child(now));
    }
    let track = col().w_full().gap(2.0).child(slider).child(marks).on_layout_tx(
        |app: &mut App, [_, _, width, _], tx: &mut Tx| {
            if (app.timeline_width - width).abs() > 0.5 {
                app.timeline_width = width;
                tx.animated();
            }
        },
    );

    let (comes, _) = back.goes;
    let done = Button::new(t!("Cancel")).on_press(|app: &mut App| app.stop_looking_back()).build(k).key("leave");
    let go = (comes > 0).then(|| {
        Button::new(tn!(comes, "Put 1 file back", "Put {n} files back"))
            .variant(ButtonVariant::Contrast)
            .shortcut(Command::Apply.keys())
            .disabled(app.is_applying())
            .on_press(|app: &mut App| app.put_back_to_then())
            .build(k)
            .key("put-back")
    });
    col()
        .w_full()
        .max_w(720.0)
        .px(24.0)
        .pt(4.0)
        .pb(12.0)
        .gap(8.0)
        .child(track)
        .child(row().w_full().gap(8.0).justify_end().child(done).child_if(go))
}

/// A clock whose rim is an arrow that goes back. The plain clock is History.
static REWIND: Icon = Icon {
    name: "sorta-rewind",
    view: 16.0,
    body: r#"<path d="M2 8A6 6 0 1 0 8 2A6.5 6.5 0 0 0 3.5 3.83L2 5.33M2 2V5.33H5.33M8 4.67V8L10.67 9.33" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// The button in the toolbar of a folder.
pub fn button(k: &Kit) -> El {
    rune_kit::IconButton::new(&REWIND)
        .variant(rune_kit::IconButtonVariant::GhostMuted)
        .help(t!("Go back in time"))
        .on_press(|app: &mut App, tx: &mut Tx| app.toggle_looking_back(tx))
        .build(k)
        .key("go-back")
}
