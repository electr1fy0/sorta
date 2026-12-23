//! What every line about a file can do: show a small picture, open a preview, and go to another folder.

use rune::{El, Icon, Key, KeyEvent, Mods, Pixels, PointerPress, SurfaceFit, Tx, col, icon, row};
use rune_kit::{Button, Dialog, Kit, Menu, MenuItem, Spinner, glyphs};

use super::{ChildIf, label, muted};
use crate::rows::{file_name, size};
use crate::shortcuts::Command;
use crate::state::App;

/// A line is 36 points high.
pub const THUMBNAIL: f32 = 28.0;
const LOOK: (f32, f32) = (640.0, 440.0);

/// The file that is dragged.
struct Dragged(String);

macro_rules! symbol {
    ($name:ident, $id:literal, $path:literal) => {
        static $name: Icon = Icon {
            name: $id,
            view: 16.0,
            body: concat!(
                r#"<path d=""#,
                $path,
                r#"" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#
            ),
        };
    };
}

// The kit has none for these.
symbol!(
    MUSIC,
    "sorta-music",
    "M6 11.5V3.5L13 2V10M6 11.5A2 1.75 0 1 1 2 11.5A2 1.75 0 1 1 6 11.5M13 10A2 1.75 0 1 1 9 10A2 1.75 0 1 1 13 10"
);
symbol!(FILM, "sorta-film", "M2 3H14V13H2V3ZM5 3V13M11 3V13M2 6.33H5M2 9.67H5M11 6.33H14M11 9.67H14");
symbol!(ARCHIVE, "sorta-archive", "M2 3H14V6H2V3ZM3 6V13H13V6M6.5 8.75H9.5");
symbol!(PROGRAM, "sorta-program", "M8 2L13.5 5V11L8 14L2.5 11V5L8 2ZM2.5 5L8 8L13.5 5M8 8V14");
symbol!(TABLE, "sorta-table", "M2.5 3H13.5V13H2.5V3ZM2.5 6.33H13.5M2.5 9.67H13.5M6.5 3V13");

/// What a file seems to be, by its ending.
pub fn kind(app: &App, file: &str) -> &'static Icon {
    let ending = file_name(file).rsplit_once('.').map_or(String::new(), |(_, ending)| ending.to_lowercase());
    match ending.as_str() {
        "app" | "dmg" | "pkg" | "exe" | "msi" | "deb" | "rpm" | "appimage" | "iso" | "apk" => &PROGRAM,
        // Only a folder needs a look at the disk, and most names have an ending.
        "" if app.place_of(file).is_dir() => &glyphs::FOLDER,
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "bmp" | "tif" | "tiff" | "svg" | "ico" | "avif"
        | "raw" | "dng" | "cr2" | "nef" | "arw" | "psd" | "ai" | "sketch" | "fig" => &glyphs::FILE_IMAGE,
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "opus" | "aiff" | "wma" => &MUSIC,
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "wmv" => &FILM,
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" => &ARCHIVE,
        "xls" | "xlsx" | "csv" | "tsv" | "numbers" | "ods" => &TABLE,
        "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "pages" | "odt" | "epub" | "ppt" | "pptx" | "key" => {
            &glyphs::FILE_TEXT
        }
        "rs" | "js" | "ts" | "py" | "go" | "c" | "cpp" | "h" | "java" | "swift" | "sh" | "html" | "css" | "json"
        | "yaml" | "yml" | "toml" | "xml" | "sql" => &glyphs::FILE_CODE,
        _ => &glyphs::FILE,
    }
}

/// A picture of the file, or what kind of file it is. Pressing it opens the preview.
pub fn thumbnail(app: &App, k: &Kit, file: &str) -> El {
    let name = file_name(file).to_owned();
    let path = file.to_owned();
    small_picture(app, k, file)
        .role("button")
        .label(format!("Preview {name}"))
        .on_press(move |app: &mut App, tx: &mut Tx| app.look_at(&path, tx))
        .key(format!("look:{file}"))
        .tab_index(-1)
}

/// The same without anything to press. The file can also be a whole path.
pub fn small_picture(app: &App, k: &Kit, file: &str) -> El {
    picture(app, k, file, app.pictures.get(&app.place_of(file), &app.link).as_ref())
}

/// The picture of a file, or a symbol for what it is.
pub fn picture(app: &App, k: &Kit, file: &str, pixels: Option<&Pixels>) -> El {
    let picture = match pixels {
        Some(picture) => {
            let (width, height) = dimensions(picture);
            let scale = THUMBNAIL / width.max(height);
            let (width, height) = ((width * scale).max(2.0), (height * scale).max(2.0));
            // The line around it keeps a white page apart from a white window.
            row().w(width).h(height).radius(3.0).pixels_fit(picture, SurfaceFit::Fill).border(1.0, k.c.border_muted)
        }
        None => icon(kind(app, file), 18.0).color(k.c.icon_muted),
    };
    row().w(THUMBNAIL).min_w(THUMBNAIL).h(THUMBNAIL).center_y().justify_center().child(picture)
}

fn dimensions(picture: &Pixels) -> (f32, f32) {
    let (width, height) = picture.size();
    (width.max(1) as f32, height.max(1) as f32)
}

/// Return on a line, without any other key.
pub fn on_return(act: impl Fn(&mut App) + 'static) -> impl Fn(&mut App, &KeyEvent, &mut Tx) -> bool + 'static {
    move |app, event, tx| {
        let pressed = event.key == Key::Enter && event.mods == Mods::NONE && !tx.text_focused();
        if pressed && !tx.key_repeat() {
            act(app);
        }
        pressed
    }
}

/// Lets a line have the keyboard's attention and a menu.
pub fn line(app: &App, k: &Kit, key: &str, file: &str, content: El) -> El {
    let folder = &app.folder;
    let current = folder.current.as_deref() == Some(key);
    let content = if current { content.fill(k.c.hover) } else { content.hover_fill(k.c.hover) };
    let content = if folder.dragged.as_deref() == Some(file) { content.opacity(0.4) } else { content };
    let (line, file) = (key.to_owned(), file.to_owned());
    content
        .focusable(true)
        .role("listitem")
        .label(file_name(&file).to_owned())
        .on_focus_within_change(move |app: &mut App, focused, _| app.focus_line(&line, focused))
        .on_secondary_press(move |app: &mut App, at: PointerPress, _| app.open_file_menu(&file, at))
}

/// Lets the file of a line be dragged to another folder.
pub fn can_be_dragged(k: &Kit, file: &str, line: El) -> El {
    let (payload, dragged, k) = (file.to_owned(), file.to_owned(), k.clone());
    line.on_drag_payload(move |app: &App| app.can_choose().then(|| rune::DragPayload::new(Dragged(payload.clone()))))
        .drag_preview(move |app: &App| {
            let name = label(&k, file_name(&dragged).to_owned()).truncate_middle().max_w(260.0);
            row()
                .h(36.0)
                .pl(6.0)
                .pr(12.0)
                .gap(8.0)
                .center_y()
                .radius(k.radius.md)
                .fill(k.c.bg_base)
                .border(1.0, k.c.border_muted)
                .child(small_picture(app, &k, &dragged))
                .child(name)
        })
        // Below the pointer, so the name of the folder stays in sight.
        .drag_ghost_offset(14.0, 28.0)
        .on_payload_drag_start(|app: &mut App, payload, _| {
            app.drag(payload.downcast_ref::<Dragged>().map(|dragged| dragged.0.as_str()));
        })
        .on_payload_drag_end(|app: &mut App, _, _| app.drag(None))
}

/// Whether a dragged file would go to this folder if it was let go now.
pub fn is_over(app: &App, folder: &str) -> bool {
    app.folder.over.as_ref().is_some_and(|(_, over)| over == folder)
}

/// Lets a line of a folder take a file that is dropped on it.
pub fn takes(app: &App, k: &Kit, line: El, key: &str, folder: &str) -> El {
    let held = k.c.text_accent.alpha(0.14);
    let line = if is_over(app, folder) { line.fill(held).hover_fill(held) } else { line };
    let (to, over, key) = (folder.to_owned(), folder.to_owned(), key.to_owned());
    let accepts = folder.to_owned();
    line.accepts_payload(move |app: &App, payload| {
        let file = payload.downcast_ref::<Dragged>();
        app.can_choose() && file.is_some_and(|file| app.folder_of(&file.0) != Some(&accepts))
    })
    .on_payload_hover(move |app: &mut App, hover, _| {
        // It is told of every move of the pointer.
        if hover.entered() || hover.left() {
            app.drag_over(&key, &over, hover.entered());
        }
    })
    .on_payload_drop_as(move |app: &mut App, file: &Dragged, _, _| app.choose_folder(&file.0, &to))
}

pub fn menu(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(open) = &app.folder.menu else { return };
    let file = open.file.clone();
    let mut menu = Menu::new("file-menu")
        .label(file_name(&file).to_owned())
        .open(true)
        .at(open.at.x, open.at.y)
        .on_close(|app: &mut App| app.folder.menu = None)
        .item(
            MenuItem::new("Preview").key("menu:look").icon(&glyphs::EYE).shortcut(Command::Look.label()).on_select_tx(
                {
                    let file = file.clone();
                    move |app: &mut App, tx| {
                        app.folder.menu = None;
                        app.look_at(&file, tx);
                    }
                },
            ),
        );
    if !open.folders.is_empty() {
        menu = menu.separator().group_label("Move to");
        if let Some(next) = app.line_after(&file) {
            menu = menu.focus_return(next);
        }
    }
    for folder in &open.folders {
        let name = if folder.is_empty() { "This folder".to_owned() } else { folder.clone() };
        let (file, to) = (file.clone(), folder.clone());
        menu = menu.item(MenuItem::new(name).key(format!("menu:to:{folder}")).icon(&glyphs::FOLDER).on_select(
            move |app: &mut App| {
                app.folder.menu = None;
                app.choose_folder(&file, &to);
            },
        ));
    }
    menu.build_overlay(k, layer);
}

/// The preview where the system has none of its own.
pub fn look(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(look) = &app.look else { return };
    let picture = match &look.picture {
        Some(picture) => {
            let (width, height) = dimensions(picture);
            // A small picture stays as sharp as it is.
            let scale = (LOOK.0 / width).min(LOOK.1 / height).min(1.0);
            row().w(width * scale).h(height * scale).pixels_fit(picture, SurfaceFit::Fit).key("look-picture")
        }
        None if look.drawing => Spinner::new().build(k),
        None => col()
            .items_center()
            .gap(8.0)
            .child(icon(kind(app, &look.file), 56.0).color(k.c.icon_muted))
            .child(muted(k, "There is no preview of this file."))
            .key("look-kind"),
    };
    let path = app.place_of(&look.file);
    let open = Button::new("Open")
        .on_press(move |app: &mut App, tx: &mut Tx| {
            if let Err(e) = tx.open_path(&path) {
                app.notice = Some(format!("Couldn't open the file: {e}"));
            }
            app.look = None;
        })
        .build(k)
        .key("look-open");
    let footer = row().w_full().center_y().child_if(look.size.map(|bytes| muted(k, size(bytes))));
    Dialog::new("look", file_name(&look.file).to_owned())
        .open(true)
        .fit()
        .width(LOOK.0 + 32.0)
        .child(row().w_full().h(LOOK.1 + 32.0).center_y().justify_center().child(picture))
        .footer(footer.child(row().grow(1.0)).child(open))
        .on_key(|app: &mut App, event: &KeyEvent, _| {
            // The key that opened it closes it, whatever has the focus.
            let space = matches!(&event.key, Key::Text(text) if text == " ");
            if space {
                app.look = None;
            }
            space
        })
        .on_close(|app: &mut App| app.look = None)
        .build(k, layer);
}
