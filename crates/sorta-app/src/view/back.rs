//! The folder as it was: the folders that Sorta filled above, the files at its top below, and a slider with a
//! stop for each change. `crate::back` says where every file is.

use std::borrow::Cow;

use sorta_core::{t, tn};

use rune::{Align, El, GrowthSpec, Icon, TextStyle, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Slider, Spinner, glyphs};

use super::files::{self, picture, small_picture};
use super::folder::{group_name, symbol};
use super::pages::{scrolling, sheet};
use super::{ChildIf, centered_under, drawings, heading, label, muted, objects, small};
use crate::back::{Back, FILES_TOP, FOLDER, HEAD, Line, List, MARGIN, TILE, TRASH};
use crate::history::{day_name, short_day};
use crate::rows::{GroupIcon, file_name, files as count};
use crate::shortcuts::Command;
use crate::state::App;

/// How large the drawings are.
const DRAWING: f32 = 48.0;
const PICTURE: f32 = 44.0;
/// How wide the knob of the slider is, about.
const KNOB: f32 = 16.0;
/// A day's name under the slider takes about this much room.
const LABEL: f32 = 96.0;
/// A line of the full list.
const ROW: f32 = 36.0;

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
            (when, tn!(back.goes.0, "1 file goes back.", "{n} files go back."))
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
    if let Some(list) = &back.list {
        return full_list(list, k);
    }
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
        let label = format!("{name}, {}", count(number));
        let folder = folder.child(small(k, name)).child(small(k, count(number)));
        stage = stage.child(opens(folder.radius(k.radius.md), label, k).key("more-folders"));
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
            said = t!("{name} stays: {reason}", name = there.name, reason = why);
            slip = slip.help(said.clone()).focusable(true);
        } else if there.later {
            said = t!("{name}, arrived later", name = there.name);
            slip = slip.help(t!("Arrived later"));
        }
        stage = stage.child(slip.role("listitem").label(said).key(format!("tile:{}", tile.item)));
    }
    let grid = &back.grid;
    let more = |(count, [x, y]): (usize, [f32; 2])| {
        let words = t!("{n} more", n = count);
        let tile = col().absolute(x, y).w(TILE.0).h(PICTURE + 10.0).items_center().justify_center();
        opens(tile.radius(k.radius.md).child(muted(k, words.clone())), words, k)
    };
    if let Some(at) = grid.more {
        stage = stage.child(more(at).key("more-files"));
    }
    let across = (back.size.0 - 2.0 * MARGIN).max(0.0);
    let words = |y: f32| row().absolute(MARGIN, y).w(across).h(HEAD).justify_center().center_y();
    if let Some(cant) = &grid.cant {
        let said = why_not(cant.count, cant.why.as_deref());
        let mut line = muted(k, said.clone()).truncate().max_w(across - 100.0).key("cant-why");
        if cant.why.is_none() {
            let show = row().px(8.0).h(22.0).center_y().radius(k.radius.md).child(label(k, t!("Show why")));
            stage = stage.child(words(cant.y).gap(4.0).child(line).child(opens(show, said, k).key("show-why")));
        } else {
            line = line.help(said);
            stage = stage.child(words(cant.y).child(line));
        }
        if let Some(at) = cant.more {
            stage = stage.child(more(at).key("more-cant"));
        }
    }
    if let Some((number, y)) = grid.rest {
        let said = tn!(number, "1 file stays as it is.", "{n} files stay as they are.");
        stage = stage.child(words(y).child(small(k, said).key("rest")));
    }
    stage.on_layout_tx(|app: &mut App, [_, _, width, height], tx: &mut Tx| {
        if app.size_the_past((width, height)) {
            tx.animated();
        }
    })
}

/// Makes this open the full list when pressed.
fn opens(it: El, said: String, k: &Kit) -> El {
    it.hover_fill(k.c.hover)
        .role("button")
        .focusable(true)
        .label(said)
        .on_press(|app: &mut App| app.see_all_of_the_past(true))
}

/// Why some files can't go back, said once for all of them.
fn why_not(n: usize, why: Option<&str>) -> String {
    let Some(why) = why else { return tn!(n, "1 file can't go back.", "{n} files can't go back.") };
    // The reasons are about one file, so the common ones are said again for several.
    if why == t!("another file now has its old name") {
        tn!(
            n,
            "1 file can't go back: another file has its name.",
            "{n} files can't go back: other files have their names."
        )
    } else if why == t!("another file is there now") {
        tn!(
            n,
            "1 file can't go back: another file took its place.",
            "{n} files can't go back: other files took their place."
        )
    } else if why == t!("it is no longer there") {
        tn!(n, "1 file can't go back: it was moved or deleted.", "{n} files can't go back: they were moved or deleted.")
    } else if why == t!("it is no longer in the Trash") {
        tn!(
            n,
            "1 file can't go back: it is no longer in the Trash.",
            "{n} files can't go back: they are no longer in the Trash."
        )
    } else if why == t!("it is in the Trash, and only you can put it back from there") {
        tn!(
            n,
            "1 file can't go back: only you can take it out of the Trash.",
            "{n} files can't go back: only you can take them out of the Trash."
        )
    } else if why == t!("its folder isn't there. Is the disk connected?") {
        tn!(
            n,
            "1 file can't go back: its folder isn't there. Is the disk connected?",
            "{n} files can't go back: their folder isn't there. Is the disk connected?"
        )
    } else {
        tn!(n, "1 file can't go back: {reason}", "{n} files can't go back: {reason}", reason = why)
    }
}

/// Every file that goes back, below the folder it comes from, and then those that can't.
fn full_list(list: &List, k: &Kit) -> El {
    let kit = k.clone();
    let lines = col()
        .key("past-lines")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            list.lines.len(),
            ROW,
            |app: &App, i| Cow::Owned(app.looking_back().and_then(|back| line_key(back, i)).unwrap_or_default()),
            move |app: &App, i| app.looking_back().and_then(|back| line(app, back, i, &kit)).unwrap_or_else(row),
        )
        .virtual_rows_version(list.version);
    let less = Button::new(t!("Show less"))
        .variant(ButtonVariant::GhostMuted)
        .on_press(|app: &mut App| app.see_all_of_the_past(false))
        .build(k)
        .key("show-less");
    let top = row().w_full().max_w(720.0).px(24.0).pt(8.0).justify_end().child(less);
    let lines = scrolling(sheet("past-sheet").pt(4.0).child(lines)).key("past-list");
    col().w_full().grow(1.0).min_h(0.0).items_center().child(top).child(lines.grow(1.0).min_h(0.0))
}

fn line_key(back: &Back, i: usize) -> Option<String> {
    Some(match back.list.as_ref()?.lines.get(i)? {
        Line::Folder(name, _) => format!("past-from:{name}"),
        Line::File(item) => format!("past-file:{item}"),
        Line::Why(why, _) => format!("past-why:{why}"),
    })
}

fn line(app: &App, back: &Back, i: usize, k: &Kit) -> Option<El> {
    let list = back.list.as_ref()?;
    let base = || row().w_full().h(ROW).px(8.0).gap(8.0).center_y().radius(k.radius.md);
    let shown = |folder: &str| match folder {
        TRASH => t!("Trash").to_owned(),
        "" => file_name(&back.folder.to_string_lossy()).to_owned(),
        folder => file_name(folder).to_owned(),
    };
    Some(match list.lines.get(i)? {
        Line::Why(why, number) => {
            let said = why_not(*number, Some(why));
            base().items_end().pb(6.0).child(muted(k, said.clone()).truncate().min_w(0.0).help(said))
        }
        Line::Folder(folder, number) => {
            let (name, open) = (shown(folder), list.open.contains(folder));
            let arrow = if open { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_RIGHT };
            let drawing = if folder == TRASH { GroupIcon::Trash } else { GroupIcon::Folder };
            let key = folder.clone();
            base()
                .hover_fill(k.c.hover)
                .role("button")
                .focusable(true)
                .expanded(open)
                .label(format!("{name}, {}", count(*number)))
                .on_press(move |app: &mut App| app.open_folder_of_the_past(&key))
                .child(row().w(16.0).justify_center().child(icon(arrow, 16.0).color(k.c.icon_muted)))
                .child(symbol(k, drawing, *number, open, false))
                .child(group_name(&name, k).truncate_middle().shrink().min_w(0.0))
                .child(small(k, count(*number)))
        }
        Line::File(item) => {
            let there = back.there(*item, back.at)?;
            let path = back.path_of(*item).map(|path| path.to_string_lossy().into_owned());
            let picture = match &path {
                Some(path) if !back.items[*item].folder => small_picture(app, k, path),
                _ => picture(app, k, there.name, None),
            };
            // Where it is now, and where it goes if that isn't the top.
            let note = match there.stays {
                Some(_) => shown(back.now_in(*item)),
                None if there.within.is_empty() => String::new(),
                None => t!("to {folder}", folder = shown(there.within)),
            };
            let name = label(k, there.name.to_owned()).color(k.c.text_base).truncate_middle();
            base()
                .pl(32.0)
                .child(picture)
                .child(name.shrink().min_w(80.0))
                .child(row().grow(1.0).min_w(0.0).justify_end().child(small(k, note).truncate().min_w(0.0)))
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
