//! What Sorta has to say. News is a small toast that floats over the end of the page. What stays wrong until
//! someone does something about it is a line above the buttons.

use rune::{Beat, Color, Easing, El, Sequence, Span, Transition, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, Kit, glyphs};
use sorta_core::t;

use super::{ChildIf, drawings, muted, small, trouble};
use crate::finished::{Finished, Place};
use crate::rows::file_name;
use crate::shortcuts::Command;
use crate::state::{App, Page};
use crate::system::{self, Trouble};

/// What stays until the user does something about it.
pub fn standing(app: &App, k: &Kit) -> Option<El> {
    let mut lines: Vec<El> = recovery(app, k).into_iter().collect();
    if app.page == Page::All {
        lines.extend(warnings(Some(&app.all.warnings()), k));
    }
    if app.page == Page::Folder {
        lines.extend(not_watching(app, k));
        lines.extend(warnings(app.folder.plan.as_ref().map(|plan| &plan.warnings), k));
    }
    if app.page == Page::Rules {
        // A rule that can't be read isn't in the list, unlike one that is off.
        lines.extend(warnings(app.rules.document.as_ref().map(|document| &document.warnings), k));
    }
    (!lines.is_empty()).then(|| col().key("messages").w_full().px(24.0).py(12.0).gap(14.0).children(lines))
}

/// The news of this page, the latest at the bottom.
pub fn toasts(app: &App, k: &Kit) -> Option<El> {
    let mut toasts: Vec<El> = Vec::new();
    let mut add = |key: &str, words: Option<&String>, symbol: Option<Color>, forget: fn(&mut App)| {
        toasts.extend(words.map(|words| said(k, words, symbol, forget).key(key.to_owned())));
    };
    let wrong = Some(k.c.danger.fg);
    add("notice", app.notice.as_ref(), wrong, |app| app.notice = None);
    // How a drop on this window went. The page doesn't matter to it.
    let dropped = app.drops.here && !matches!(app.page, Page::Setup(_) | Page::Welcome);
    if dropped {
        add("drop-note", app.drops.note.as_ref(), None, |app| app.drops.note = None);
    }
    match app.page {
        Page::Folder | Page::All => {
            let done = app.folder.finished.as_ref().and_then(|done| result(app, k, done));
            toasts.extend(folder_error(app, k).into_iter().chain(done));
        }
        Page::Rules => {
            add("rules-note", app.rules.note.as_ref(), None, |app| app.rules.note = None);
            add("rules-error", app.rules.error.as_ref(), wrong, |app| app.rules.error = None);
        }
        Page::History => add("history-note", app.history_note.as_ref(), None, |app| app.history_note = None),
        Page::Settings => add("settings-note", app.settings_note.as_ref(), None, |app| app.settings_note = None),
        Page::Setup(_) | Page::Welcome => {}
    }
    if dropped {
        toasts.extend(app.drops.done.iter().filter_map(|done| result(app, k, done)));
        toasts.extend(sorting(app, k));
    }
    let stack = col().key("toasts").left_frac(0.0).right_frac(0.0).bottom_frac(0.0);
    // The rule builder has its buttons at the end of the page.
    let above = if app.is_building() { 68.0 } else { 14.0 };
    (!toasts.is_empty()).then(|| stack.items_center().px(16.0).pb(above).gap(8.0).children(toasts))
}

/// What the window with Settings has to say.
pub fn in_settings(app: &App, k: &Kit) -> Option<El> {
    let words = app.settings_note.as_ref()?;
    let toast = said(k, words, None, |app| app.settings_note = None).key("settings-note");
    let stack = col().key("toasts").left_frac(0.0).right_frac(0.0).bottom_frac(0.0);
    Some(stack.items_center().px(16.0).pb(14.0).child(toast))
}

/// How far a drop on this window is, if it takes a while.
fn sorting(app: &App, k: &Kit) -> Option<El> {
    let work = app.drops.work.as_ref().filter(|work| work.is_slow())?;
    let far = match work.total {
        0 => work.label.clone(),
        total => t!("{label} {done} of {total}", label = work.label, done = work.completed, total = total),
    };
    let stop = Button::new(t!("Stop")).variant(ButtonVariant::Ghost).on_press(|app: &mut App| app.stop_dropped());
    let far = row().role("status").child(text(far).font(k.ty.ui).color(k.c.text_base));
    Some(toast(k, row().child(far).child(stop.build(k).key("stop-dropped"))).key("sorting"))
}

/// Dark or light like the app, and only a little in front of it.
fn toast(k: &Kit, content: El) -> El {
    const RADIUS: f32 = 12.0;
    let content = content.min_h(40.0).pl(14.0).pr(6.0).py(6.0).gap(10.0).center_y().radius(RADIUS);
    // In the dark this layer is see-through, so the page's own color goes below it.
    let content = if k.dark { content.fill(k.c.layer_02) } else { content };
    let mut toast = col().max_w(520.0).radius(RADIUS).fill(k.c.bg_base).child(content);
    for shadow in k.elevation.floating.iter().cloned() {
        toast = toast.box_shadow(shadow);
    }
    toast.transition(Transition::offset(0.0, 10.0)).enter_in_instant()
}

fn said(k: &Kit, words: &str, symbol: Option<Color>, forget: fn(&mut App)) -> El {
    let role = if symbol.is_some() { "alert" } else { "status" };
    let symbol = symbol.map(|color| icon(&glyphs::WARNING, 16.0).color(color));
    let words = row()
        .role(role)
        .shrink()
        .min_w(0.0)
        .child(text(words.to_owned()).font(k.ty.ui).color(k.c.text_base).wrap().shrink().min_w(0.0));
    toast(k, row().child_if(symbol).child(words).child(close(k, forget)))
}

fn close(k: &Kit, forget: fn(&mut App)) -> El {
    IconButton::new(&glyphs::CLOSE)
        .variant(IconButtonVariant::GhostMuted)
        .help(t!("Close this message"))
        .on_press(forget)
        .build(k)
        .key("close-message")
}

fn problem(k: &Kit, title: &str, detail: &str, buttons: El) -> El {
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(title.to_owned()).font(k.ty.ui_medium).color(k.c.text_base).wrap())
        .child_if((!detail.is_empty()).then(|| small(k, detail).wrap()));
    let words =
        row().role("alert").gap(10.0).child(icon(&glyphs::WARNING, 16.0).color(k.c.warning.fg).mt(2.0)).child(words);
    // The buttons go below the words where there is no room beside them.
    let words = words.grow(1.0).flex_basis(200.0).min_w(0.0);
    row().w_full().gap(10.0).center_y().flex_wrap().child(words).child(buttons)
}

/// Shown on every page until the user decides.
fn recovery(app: &App, k: &Kit) -> Option<El> {
    let record = app.interrupted.first()?;
    let (put_back, leave) = (record.id.clone(), record.id.clone());
    let recover = Button::new(t!("Put files back")).on_press(move |app: &mut App| app.recover(&put_back, true));
    let dismiss = Button::new(t!("Leave them"))
        .variant(ButtonVariant::Ghost)
        .on_press(move |app: &mut App| app.recover(&leave, false));
    let buttons = row().gap(8.0).child(dismiss.build(k).key("dismiss")).child(recover.build(k).key("recover"));
    let title = t!("Sorta was interrupted while changing {folder}", folder = file_name(&record.folder()));
    let detail = t!("Some files may have moved and others not.");
    Some(problem(k, &title, detail, buttons).key("recovery"))
}

/// What helps when a watched folder can't be read.
pub fn trouble_buttons(app: &App, k: &Kit) -> El {
    let path = app.folder.path.clone();
    let settings = (cfg!(target_os = "macos") && app.troubles.get(&path) == Some(&Trouble::NotAllowed)).then(|| {
        let open = |app: &mut App| app.notice = system::open_privacy_settings().err();
        Button::new(t!("Open System Settings")).on_press(open).build(k).key("privacy-settings")
    });
    let again = Button::new(t!("Try again")).on_press(move |app: &mut App| {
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
    Some(problem(k, &title, &detail, trouble_buttons(app, k)).key("not-watching"))
}

fn folder_error(app: &App, k: &Kit) -> Option<El> {
    let folder = &app.folder;
    let error = folder.error.as_ref().filter(|_| folder.unreadable().is_none())?;
    let again = Button::new(t!("Try again")).on_press(|app: &mut App| app.preview()).build(k).key("try-again");
    let mark = icon(&glyphs::WARNING, 16.0).color(k.c.danger.fg);
    let words = row()
        .role("alert")
        .shrink()
        .min_w(0.0)
        .child(text(error.clone()).font(k.ty.ui).color(k.c.text_base).wrap().shrink().min_w(0.0));
    let close = close(k, |app| app.folder.error = None);
    Some(toast(k, row().child(mark).child(words).child(again).child(close)).key("error"))
}

fn warnings(warnings: Option<&Vec<String>>, k: &Kit) -> Option<El> {
    let warnings = warnings?;
    (!warnings.is_empty()).then(|| problem(k, &warnings.join("\n"), "", row()).key("warnings"))
}

/// What just happened, the folder with the files dropping into it, and the way back.
fn result(app: &App, k: &Kit, done: &Finished) -> Option<El> {
    if done.hidden {
        return None;
    }
    let number = done.number;
    let count = done.places.iter().map(|(_, count)| count).sum();
    let mark = done.places.first().map(|(place, _)| landing(place, if done.still { 0 } else { count }, k));
    let title = text(done.title.clone()).font(k.ty.ui_medium).color(k.c.text_base);
    let whereto = done.whereto().map(|whereto| muted(k, whereto).truncate_middle().shrink().min_w(0.0));
    let first = row().gap(5.0).center_y().child(title).child_if(whereto);
    let words = col().role("status").label(done.sentence()).key("done").shrink().min_w(0.0).gap(1.0).child(first);
    let words = words.child_if(done.detail.as_ref().map(|detail| small(k, detail.clone()).wrap()));
    let words = words.child_if(done.stayed.as_ref().map(|stayed| {
        // The name is what to look for.
        let name = Span::new(0, stayed.name.len()).color(k.c.text_base);
        small(k, stayed.sentence()).spans(vec![name]).wrap().key("stayed")
    }));

    let mut buttons = row().gap(4.0).center_y();
    if !done.redo.is_empty() {
        let undos = done.redo.clone();
        let undo = Button::new(t!("Redo")).variant(ButtonVariant::Ghost).shortcut(Command::Undo.keys());
        let undo = undo.disabled(app.is_applying()).on_press(move |app: &mut App| app.redo(undos.clone()));
        buttons = buttons.child(undo.build(k).key("undo"));
    }
    if !done.undo.is_empty() {
        let ids = done.undo.clone();
        let undo = Button::new(t!("Undo")).variant(ButtonVariant::Ghost).shortcut(Command::Undo.keys());
        let undo = undo.disabled(app.is_applying()).on_press(move |app: &mut App| app.undo_changes(ids.clone()));
        buttons = buttons.child(undo.build(k).key("undo"));
    }
    let hide = move |app: &mut App| {
        if let Some(done) = app.finished(number) {
            done.hidden = true;
        }
    };
    let hold = move |app: &mut App, on: bool, _: &mut rune::Tx| {
        if let Some(done) = app.finished(number) {
            done.held = on;
        }
    };
    let close = IconButton::new(&glyphs::CLOSE).variant(IconButtonVariant::GhostMuted).help(t!("Close this message"));
    let content =
        row().child_if(mark).child(words).child(buttons.child(close.on_press(hide).build(k).key("close-message")));
    // Another key each time, so that the next one comes in on its own.
    let toast = toast(k, content).key(format!("result:{}", done.number));
    Some(toast.on_hover_change(hold).on_focus_within_change(hold))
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
fn landing(place: &Place, count: usize, k: &Kit) -> El {
    /// The toast has come in by then.
    const DELAY: f64 = 0.15;
    let symbol = || match place {
        Place::Trash => row().w(20.0).justify_center().child(icon(&super::objects::BIN, 20.0)),
        Place::Folder(_) => drawings::folder(20.0, 1, false),
    };
    if count == 0 {
        return symbol();
    }
    let mut mark = row().w(20.0).h(18.0);
    for i in 0..count.min(4) {
        let sheet = row().w(5.0).h(6.0).radius(1.0).fill(k.c.bg_accent);
        let sheet = sheet.absolute(5.0 + 2.0 * i as f32, 5.0).key(format!("sheet:{i}"));
        mark = mark.child(sheet.sequence(Sequence::new(DROP).delay(DELAY + 0.09 * i as f64)));
    }
    mark.child(symbol().absolute(0.0, 0.0).key("mark").sequence(Sequence::new(CATCH).delay(DELAY)))
}
