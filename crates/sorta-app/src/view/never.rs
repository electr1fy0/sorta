//! Never touch, on the page of rules: what is left alone as tags, and ways to add to them.

use std::path::PathBuf;

use rune::{Cursor, El, FileDialogOptions, Tx, col, icon, row, text};
use rune_kit::{Button, ButtonVariant, Kit, TextInput, glyphs};
use sorta_core::t;

use super::{ChildIf, Quiet, drawings, objects, small};
use crate::state::App;

pub fn section(app: &App, k: &Kit) -> El {
    let page = &app.rules;
    let patterns = page.document.as_ref().map(|document| document.config.ignore.as_slice()).unwrap_or_default();
    let pick = |words: &str, key: &str, folders: bool| {
        Button::new(words)
            .leading(mark(folders, 16.0))
            .variant(ButtonVariant::GhostMuted)
            .on_press(move |app: &mut App, tx: &mut Tx| pick(app, tx, folders))
            .build(k)
            .key(key.to_owned())
    };
    let head = row()
        .w_full()
        .flex_wrap()
        .gap(4.0)
        .center_y()
        .child(text(t!("Never touch")).font(k.ty.ui_medium).color(k.c.text_base))
        .child(row().grow(1.0))
        .child(pick(t!("Choose files…"), "ignore-files", false))
        .child(pick(t!("Choose folder…"), "ignore-folders", true));
    let tags = row().w_full().flex_wrap().gap(6.0).children(patterns.iter().map(|pattern| tag(app, k, pattern)));
    let input = TextInput::new(&page.ignore)
        .label(t!("Never touch"))
        .placeholder(t!("Work in progress, *.psd"))
        .on_edit(|app: &mut App| &mut app.rules.ignore)
        .on_submit(|app: &mut App, _| app.save_ignore())
        .on_blur(|app: &mut App, _| app.save_ignore())
        .quiet(k)
        .key("ignore")
        .w_full();
    let about = t!("* stands for anything. Unfinished downloads and lock files are always left alone.");
    col()
        .w_full()
        .gap(6.0)
        .mb(8.0)
        .child(head)
        .child_if((!patterns.is_empty()).then_some(tags))
        .child(input)
        .child(small(k, about).wrap())
}

/// A folder or a file, drawn like the ones in the list of rules.
fn mark(folder: bool, size: f32) -> El {
    if folder {
        return drawings::folder(size, 0, false);
    }
    row().w(size).min_w(size).h(size).child(icon(&objects::PAGE, size)).a11y_hidden()
}

/// One entry. Pressing its words puts it back in the box, and its cross takes it out.
fn tag(app: &App, k: &Kit, pattern: &str) -> El {
    let changing = app.rules.editing_ignore.as_deref() == Some(pattern);
    let shown = shown(pattern);
    let folder = app.rules.root.as_ref().is_some_and(|root| root.join(&shown).is_dir());
    let (edit, remove) = (pattern.to_owned(), pattern.to_owned());
    let words = row()
        .h_full()
        .min_w(0.0)
        .gap(6.0)
        .center_y()
        .role("button")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .label(t!("Change {name}", name = shown))
        .key(format!("ignore-edit:{pattern}"))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.edit_ignore(edit.clone());
            tx.focus("ignore", false);
        })
        .child(mark(folder, 14.0))
        .child(text(shown.clone()).font(k.ty.ui).color(k.c.text_base).truncate_middle().max_w(260.0).min_w(0.0));
    let cross = row()
        .w(20.0)
        .h(20.0)
        .min_w(20.0)
        .center_y()
        .justify_center()
        .radius(k.radius.sm)
        .hover_fill(k.c.hover)
        .role("button")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .label(t!("Remove {name}", name = shown))
        .key(format!("ignore-remove:{pattern}"))
        .on_press(move |app: &mut App| app.remove_ignore(&remove))
        .child(icon(&glyphs::CLOSE, 12.0).color(k.c.icon_muted));
    row()
        .h(28.0)
        .min_w(0.0)
        .pl(8.0)
        .pr(4.0)
        .gap(4.0)
        .center_y()
        .radius(k.radius.md)
        .fill(if changing { k.c.hover } else { k.c.text_base.alpha(0.03) })
        .border(1.0, k.c.border_muted)
        .child(words)
        .child(cross)
}

/// A pattern without the marks that keep a picked name from meaning more than itself.
fn shown(pattern: &str) -> String {
    let mut shown = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' || !chars.peek().is_some_and(|next| matches!(next, '*' | '?' | '[' | '\\')) {
            shown.push(c);
        } else if let Some(next) = chars.next() {
            shown.push(next);
        }
    }
    shown
}

/// Asks for files or for folders, starting in the folder whose rules these are.
fn pick(app: &mut App, tx: &mut Tx, folders: bool) {
    let Some(root) = app.rules.root.clone() else { return };
    let title = t!("Choose what to leave alone").into();
    let options = FileDialogOptions { title, directory: Some(root.clone()), ..Default::default() };
    let add = move |app: &mut App, answer: Result<Option<Vec<PathBuf>>, rune::FileDialogError>, _: &mut Tx| match answer
    {
        Ok(Some(paths)) => app.leave_alone(&root, &paths),
        Ok(None) => {}
        Err(e) => app.notice = Some(t!("Couldn't open the file picker: {error}", error = e)),
    };
    if folders {
        tx.open_folders(options, add);
    } else {
        tx.open_files(options, add);
    }
}
