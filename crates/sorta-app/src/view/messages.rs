//! What Sorta has to say, always at the bottom of the page, where its buttons are. Nothing here is in
//! a box of its own, and nothing pushes the list down.

use rune::{Beat, Color, Easing, El, Sequence, Span, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, Kit, glyphs};

use super::{ChildIf, muted, small, trouble};
use crate::finished::{Finished, Place};
use crate::rows::file_name;
use crate::shortcuts::Command;
use crate::state::{App, Page};
use crate::system::{self, Trouble};

/// The places a result names. The others are counted.
const PLACES: usize = 3;
/// How long the files of one folder wait for those of the folder before it.
const STEP: f64 = 0.14;

/// Everything to know about on this page, above the row with what just happened.
pub fn all(app: &App, k: &Kit) -> Option<El> {
    let mut lines: Vec<El> = recovery(app, k).into_iter().chain(notice(app, k)).collect();
    match app.page {
        Page::Folder => {
            lines.extend(not_watching(app, k));
            lines.extend(folder_error(app, k));
            lines.extend(warnings(app, k));
        }
        Page::Rules => lines.extend(app.rules.error.as_ref().map(|error| {
            problem(k, k.c.danger.fg, error, "", row(), Some(|app| app.rules.error = None)).key("rules-error")
        })),
        Page::History => lines.extend(
            app.history_note.as_ref().map(|text| note(k, text, |app| app.history_note = None).key("history-note")),
        ),
        Page::Settings => lines.extend(
            app.settings_note.as_ref().map(|text| note(k, text, |app| app.settings_note = None).key("settings-note")),
        ),
        Page::Setup(_) | Page::Welcome => {}
    }
    (!lines.is_empty()).then(|| col().key("messages").w_full().px(24.0).py(12.0).gap(14.0).children(lines))
}

fn close(k: &Kit, forget: fn(&mut App)) -> El {
    IconButton::new(&glyphs::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .help("Close this message")
        .on_press(forget)
        .build(k)
}

/// Words with their buttons, which go below the words where there is no room beside them.
pub fn line(words: El, buttons: El, close: Option<El>) -> El {
    let words = words.grow(1.0).flex_basis(200.0).min_w(0.0);
    let line = row().grow(1.0).min_w(0.0).gap(10.0).center_y().flex_wrap().child(words).child(buttons);
    row().w_full().gap(8.0).center_y().child(line).child_if(close)
}

fn problem(k: &Kit, color: Color, title: &str, detail: &str, buttons: El, forget: Option<fn(&mut App)>) -> El {
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_base).wrap())
        .child_if((!detail.is_empty()).then(|| small(k, detail).wrap()));
    let words = row().role("alert").gap(10.0).child(icon(&glyphs::WARNING, 16.0).color(color).mt(2.0)).child(words);
    line(words, buttons, forget.map(|forget| close(k, forget)))
}

fn note(k: &Kit, words: &str, forget: fn(&mut App)) -> El {
    line(col().role("status").child(muted(k, words).wrap()), row(), Some(close(k, forget)))
}

/// Shown on every page until the user decides.
fn recovery(app: &App, k: &Kit) -> Option<El> {
    let record = app.interrupted.first()?;
    let (put_back, leave) = (record.id.clone(), record.id.clone());
    let recover = Button::new("Put files back").on_press(move |app: &mut App| app.recover(&put_back, true));
    let dismiss = Button::new("Leave them")
        .variant(ButtonVariant::Ghost)
        .on_press(move |app: &mut App| app.recover(&leave, false));
    let buttons = row().gap(8.0).child(dismiss.build(k).key("dismiss")).child(recover.build(k).key("recover"));
    let title = format!("Sorta was interrupted while changing {}", file_name(&record.root));
    let detail = "Some files may have moved and others not.";
    Some(problem(k, k.c.warning.fg, &title, detail, buttons, None).key("recovery"))
}

fn notice(app: &App, k: &Kit) -> Option<El> {
    let notice = app.notice.as_ref()?;
    Some(problem(k, k.c.danger.fg, notice, "", row(), Some(|app| app.notice = None)).key("notice"))
}

/// What helps when a watched folder can't be read.
pub fn trouble_buttons(app: &App, k: &Kit) -> El {
    let path = app.folder.path.clone();
    let settings = (cfg!(target_os = "macos") && app.troubles.get(&path) == Some(&Trouble::NotAllowed)).then(|| {
        let open = |app: &mut App| app.notice = system::open_privacy_settings().err();
        Button::new("Open System Settings").on_press(open).build(k).key("privacy-settings")
    });
    let again = Button::new("Try again").on_press(move |app: &mut App| {
        app.watched.look_now(&path);
        app.preview();
    });
    row().gap(8.0).child_if(settings).child(again.build(k).key("watch-again"))
}

/// Says that watching is on but doesn't work, unless the page is about just that.
fn not_watching(app: &App, k: &Kit) -> Option<El> {
    if app.folder.closed.is_some() || app.folder.unreadable().is_some() {
        return None;
    }
    let (title, detail) = trouble(app, &app.folder.path)?;
    Some(problem(k, k.c.warning.fg, &title, &detail, trouble_buttons(app, k), None).key("not-watching"))
}

fn folder_error(app: &App, k: &Kit) -> Option<El> {
    let folder = &app.folder;
    let error = folder.error.as_ref().filter(|_| folder.unreadable().is_none())?;
    let again = Button::new("Try again").on_press(|app: &mut App| app.preview()).build(k).key("try-again");
    let forget: fn(&mut App) = |app| app.folder.error = None;
    Some(problem(k, k.c.danger.fg, error, "", again, Some(forget)).key("error"))
}

fn warnings(app: &App, k: &Kit) -> Option<El> {
    let warnings = &app.folder.plan.as_ref()?.warnings;
    let shown = !warnings.is_empty() && app.folder.finished.is_none() && app.folder.error.is_none();
    shown.then(|| problem(k, k.c.warning.fg, &warnings.join("\n"), "", row(), None).key("warnings"))
}

/// What just happened: a sentence, the folders with the files dropping into them, and the
/// buttons for the way back.
pub fn result(app: &App, done: &Finished, wide: bool, k: &Kit) -> (El, El) {
    let title = text(done.title.clone()).font(k.ty.ui_medium).color(k.c.text_base).wrap();
    let mut first = row().w_full().gap(14.0).center_y().flex_wrap().child(title);
    let named = if wide || done.places.len() == 1 { PLACES } else { 0 };
    for (i, (place, count)) in done.places.iter().take(named.max(1)).enumerate() {
        let name = if named == 0 { format!("{} folders", done.places.len()) } else { place.name().to_owned() };
        let name = muted(k, name).truncate_middle().max_w(120.0);
        let mark = landing(place, *count, STEP * i as f64, k).key(format!("landing:{}:{i}", done.number));
        first = first.child(row().gap(6.0).center_y().child(mark).child(name));
    }
    let more = done.places.len().saturating_sub(PLACES);
    first = first.child_if((named > 0 && more > 0).then(|| muted(k, format!("and {more} more"))));
    let words = col().role("status").label(done.sentence(PLACES)).gap(2.0).child(first);
    let words = words.child_if(done.detail.as_ref().map(|detail| small(k, detail.clone()).wrap()));
    let words = words.child_if(done.stayed.as_ref().map(|stayed| {
        // The name is what to look for.
        let name = Span::new(0, stayed.name.len()).color(k.c.text_base);
        small(k, stayed.sentence()).spans(vec![name]).wrap().key("stayed")
    }));

    let mut buttons = row().gap(8.0).center_y();
    if let Some(record) = done.set_aside.clone() {
        let delete = Button::new("Delete for good…").variant(ButtonVariant::Ghost);
        let ask = move |app: &mut App| app.deleting = Some(record.clone());
        buttons = buttons.child(delete.on_press(ask).build(k).key("delete"));
    }
    if let Some(id) = done.undo.clone() {
        let undo = Button::new("Undo").shortcut(Command::Undo.keys()).disabled(app.is_applying());
        buttons = buttons.child(undo.on_press(move |app: &mut App| app.undo(&id)).build(k).key("undo"));
    }
    (words.key("done"), buttons)
}

/// A sheet falls in and is gone.
const DROP: &[Beat] = &[
    Beat::new(0.0).opacity(0.0).translate(0.0, -13.0).rotate(-0.5),
    Beat::new(0.12).opacity(1.0).translate(0.0, -10.0).rotate(-0.35).easing(Easing::EASE_OUT),
    Beat::new(0.36).opacity(1.0).translate(0.0, 0.0).rotate(0.0).easing(Easing::EASE_IN),
    Beat::new(0.44).opacity(0.0).translate(0.0, 2.0).easing(Easing::LINEAR),
];

/// The folder gives a little under each of them, and settles.
const CATCH: &[Beat] = &[
    Beat::new(0.0),
    Beat::new(0.32),
    Beat::new(0.4).translate(0.0, 1.5).scale(0.94).easing(Easing::EASE_OUT),
    Beat::new(0.62).translate(0.0, -0.5).scale(1.05).easing(Easing::EASE_IN_OUT),
    Beat::new(0.8).easing(Easing::EASE_IN_OUT),
];

/// A folder that catches its files once, when it appears. Without motion it is only a folder.
fn landing(place: &Place, count: usize, delay: f64, k: &Kit) -> El {
    let symbol = if *place == Place::Trash { &super::TRASH } else { &glyphs::FOLDER };
    let mut mark = row().w(16.0).h(16.0);
    for i in 0..count.min(3) {
        let sheet = row().w(5.0).h(6.0).radius(1.0).fill(k.c.bg_accent);
        let sheet = sheet.absolute(3.0 + 2.5 * i as f32, 5.0).key(format!("sheet:{i}"));
        mark = mark.child(sheet.sequence(Sequence::new(DROP).delay(delay + 0.09 * i as f64)));
    }
    mark.child(icon(symbol, 16.0).color(k.c.icon_base).key("mark").sequence(Sequence::new(CATCH).delay(delay)))
}
