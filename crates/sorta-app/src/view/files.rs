//! What every line about a file can do: show a small picture, open a preview, and go to another folder.

use rune::{Color, El, Icon, Key, KeyEvent, Mods, Pixels, PointerPress, SurfaceFit, Tx, col, icon, row, text};
use rune_kit::{Button, Dialog, Kit, Menu, MenuItem, Spinner, glyphs};
use sorta_core::t;

use super::{ChildIf, accent, drawings, muted, objects};
use crate::rows::{file_name, size};
use crate::shortcuts::Command;
use crate::state::App;

/// A line is 36 points high.
pub const THUMBNAIL: f32 = 28.0;
const LOOK: (f32, f32) = (640.0, 440.0);

/// The file that is dragged.
struct Dragged(String);

/// What a file seems to be, by its ending.
pub fn kind(app: &App, file: &str) -> &'static Icon {
    let ending = file_name(file).rsplit_once('.').map_or(String::new(), |(_, ending)| ending.to_lowercase());
    match ending.as_str() {
        // Only a folder needs a look at the disk, and most names have an ending.
        // No name at all would look at the folder on screen.
        "" if !file.is_empty() && app.place_of(file).is_dir() => accent::tinted(&objects::FOLDER),
        _ => objects::file(&ending),
    }
}

/// A picture of the file, or what kind of file it is. Pressing it opens the preview.
pub fn thumbnail(app: &App, k: &Kit, file: &str) -> El {
    let name = file_name(file).to_owned();
    let path = file.to_owned();
    small_picture(app, k, file)
        .role("button")
        .label(t!("Preview {name}", name = name))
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
    picture_sized(app, k, file, pixels, THUMBNAIL)
}

/// The same in another size.
pub fn picture_sized(app: &App, k: &Kit, file: &str, pixels: Option<&Pixels>, side: f32) -> El {
    let picture = match pixels {
        Some(picture) => {
            let (width, height) = dimensions(picture);
            let scale = side / width.max(height);
            let (width, height) = ((width * scale).max(2.0), (height * scale).max(2.0));
            // The line around it keeps a white page apart from a white window.
            row().w(width).h(height).radius(3.0).pixels_fit(picture, SurfaceFit::Fill).border(1.0, k.c.border_muted)
        }
        None => icon(kind(app, file), side),
    };
    row().w(side).min_w(side).h(side).center_y().justify_center().child(picture)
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

/// Selected lines next to each other are one block, so only its outer corners are round.
fn block_corners(app: &App, file: &str, radius: f32) -> [f32; 4] {
    let (Some(plan), rows) = (&app.folder.plan, &app.folder.rows) else { return [radius; 4] };
    let Some(here) = rows.iter().position(|row| row.file(plan) == Some(file)) else { return [radius; 4] };
    let marked =
        |i: usize| rows.get(i).and_then(|row| row.file(plan)).is_some_and(|file| app.folder.marked.contains(file));
    let top = if here > 0 && marked(here - 1) { 0.0 } else { radius };
    let bottom = if marked(here + 1) { 0.0 } else { radius };
    [top, top, bottom, bottom]
}

/// Lets a line have the keyboard's attention and a menu.
pub fn line(app: &App, k: &Kit, key: &str, file: &str, content: El) -> El {
    let folder = &app.folder;
    let current = folder.current.as_deref() == Some(key);
    let marked = folder.marked.contains(file);
    let content = match (marked, current) {
        (true, _) => content.fill(k.c.text_accent.alpha(0.12)).corners(block_corners(app, file, k.radius.md)),
        (false, true) => content.fill(k.c.hover),
        (false, false) => content.hover_fill(k.c.hover),
    };
    // All of a selection is in the hand, not only the file that is held.
    let dragged = folder.dragged.as_deref();
    let held = dragged.is_some_and(|held| held == file || marked && folder.marked.contains(held));
    let content = if held { content.opacity(0.4) } else { content };
    let (line, file) = (key.to_owned(), file.to_owned());
    content
        .focusable(true)
        .role("listitem")
        .label(file_name(&file).to_owned())
        .on_focus_within_change(move |app: &mut App, focused, _| app.focus_line(&line, focused))
        .on_secondary_press(move |app: &mut App, at: PointerPress, _| app.open_file_menu(&file, at))
}

/// A click selects the file of a line. With Command or Ctrl it adds or removes one, with Shift a range.
fn can_be_marked(file: &str, line: El) -> El {
    let [one, toggled, range, added, keys] = std::array::from_fn(|_| file.to_owned());
    line.chain_on_background_press(move |app: &mut App| app.mark_one(&one))
        .on_press_with(Mods::CMD, move |app: &mut App| app.mark_or_unmark(&toggled))
        .on_press_with(Mods::SHIFT, move |app: &mut App| app.mark_to(&range, false))
        .on_press_with(Mods::CMD | Mods::SHIFT, move |app: &mut App| app.mark_to(&added, true))
        .chain_on_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let down = match event.key {
                Key::Down => true,
                Key::Up => false,
                Key::Escape => return event.mods == Mods::NONE && app.unmark(),
                _ => return false,
            };
            if event.mods == Mods::SHIFT {
                if let Some(next) = app.mark_next(&keys, down) {
                    tx.focus(next, true);
                }
                return true;
            }
            // Going on to another line lets go of the selection.
            if event.mods == Mods::NONE && !app.folder.marked.is_empty() {
                app.unmark();
            }
            false
        })
}

/// Lets the file of a line be selected, and dragged to another folder.
pub fn can_be_dragged(k: &Kit, file: &str, line: El) -> El {
    let (payload, dragged, k) = (file.to_owned(), file.to_owned(), k.clone());
    can_be_marked(file, line)
        .on_drag_payload(move |app: &App| app.can_choose().then(|| rune::DragPayload::new(Dragged(payload.clone()))))
        .drag_preview(move |app: &App| picked_up(app, &k, &dragged))
        // Below the pointer, so the name of the folder stays in sight.
        .drag_ghost_offset(14.0, 28.0)
        .on_payload_drag_start(|app: &mut App, payload, _| {
            app.drag(payload.downcast_ref::<Dragged>().map(|dragged| dragged.0.as_str()));
        })
        .on_payload_drag_end(|app: &mut App, _, _| app.drag(None))
}

/// A file in the hand: a slip of paper that hangs a little askew, on the others that come with it.
fn picked_up(app: &App, k: &Kit, file: &str) -> El {
    let ink = Color::srgb(0x1b2438);
    let ops = app.folder.plan.iter().flat_map(|plan| &plan.operations);
    // A file may take others along, which belong to it.
    let set = ops.clone().find(|op| op.source == file).map(|op| op.set(false));
    let count = match app.with_marked(file) {
        files if files.len() > 1 => {
            let (files, folders) = app.moving_with(&files);
            files + folders
        }
        _ => set.map_or(1, |set| ops.filter(|op| op.set(false) == set).count()),
    };
    let name = text(file_name(file).to_owned()).font(k.ty.ui_medium).color(ink).truncate_middle().max_w(240.0);
    let slip = || row().h(40.0).radius(6.0);
    let front = drawings::paper(slip()).pl(8.0).pr(14.0).gap(10.0).center_y();
    let front = front.child(small_picture(app, k, file)).child(name).rotate(-0.055);
    let mut stack = row().padding(8.0);
    for (i, turn) in [0.05, -0.12].into_iter().enumerate().take(count.clamp(1, 2)).rev() {
        let under = drawings::paper(slip()).absolute(10.0 + 3.0 * i as f32, 10.0 + 2.0 * i as f32);
        stack = stack.child(under.right_frac(0.0).rotate(turn));
    }
    let stack = stack.child(front);
    let more = (count > 1).then(|| {
        let many = text(count.to_string()).font(k.ty.small).color(accent::mark(k.c.bg_accent));
        let badge = row().h(20.0).min_w(20.0).px(6.0).radius(10.0).center_y().justify_center();
        badge.fill(k.c.bg_accent).child(many).absolute(0.0, 0.0)
    });
    stack.child_if(more)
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
        let goes = |file: &Dragged| app.with_marked(&file.0).iter().any(|file| app.folder_of(file) != Some(&accepts));
        app.can_choose() && file.is_some_and(goes)
    })
    .on_payload_hover(move |app: &mut App, hover, _| {
        // It is told of every move of the pointer.
        if hover.entered() || hover.left() {
            app.drag_over(&key, &over, hover.entered());
        }
    })
    .on_payload_drop_as(move |app: &mut App, file: &Dragged, _, _| {
        app.choose_folders(&app.with_marked(&file.0), &to);
    })
}

pub fn menu(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some(open) = &app.folder.menu else { return };
    let file = open.file.clone();
    let files = open.files.clone();
    let several = files.len() > 1;
    let name = if several { sorta_core::count_files(files.len()) } else { file_name(&file).to_owned() };
    let mut menu = Menu::new("file-menu")
        .label(name)
        .open(true)
        .at(open.at.x, open.at.y)
        .on_close(|app: &mut App| app.folder.menu = None);
    // With several files selected, the menu is only about where they go.
    if !several {
        let path = app.place_of(&file);
        // A folder that a rule moves has no preview, only Open.
        if !path.is_dir() {
            let file = file.clone();
            let look = MenuItem::new(t!("Preview")).key("menu:look").icon(&glyphs::EYE);
            menu = menu.item(look.shortcut(Command::Look.label()).on_select_tx(move |app: &mut App, tx| {
                app.folder.menu = None;
                app.look_at(&file, tx);
            }));
        }
        let open_item = MenuItem::new(t!("Open")).key("menu:open").icon(&glyphs::FILE);
        let to_open = path.clone();
        menu = menu.item(open_item.on_select_tx(move |app: &mut App, tx| {
            app.folder.menu = None;
            if let Err(e) = tx.open_path(&to_open) {
                app.notice = Some(t!("Couldn't open the file: {error}", error = e));
            }
        }));
        let show = if cfg!(target_os = "macos") {
            t!("Show in Finder")
        } else if cfg!(windows) {
            t!("Show in Explorer")
        } else {
            t!("Show in file manager")
        };
        let show = MenuItem::new(show).key("menu:show").icon(&glyphs::FOLDER_OPEN);
        menu = menu.item(show.on_select_tx(move |app: &mut App, tx| {
            app.folder.menu = None;
            if let Err(e) = tx.reveal_path(&path) {
                app.notice = Some(t!("Couldn't show the file: {error}", error = e));
            }
        }));
    }
    if !open.folders.is_empty() {
        if several {
            let (others, folders) = app.moving_with(&files);
            menu = menu.group_label(t!("Move {files} to", files = sorta_core::count_items(others, folders)));
        } else {
            menu = menu.separator().group_label(t!("Move to"));
            if let Some(next) = app.line_after(&file) {
                menu = menu.focus_return(next);
            }
        }
    }
    for folder in &open.folders {
        let name = if folder.is_empty() { t!("This folder").to_owned() } else { folder.clone() };
        let (files, to) = (files.clone(), folder.clone());
        menu = menu.item(MenuItem::new(name).key(format!("menu:to:{folder}")).icon(&glyphs::FOLDER).on_select(
            move |app: &mut App| {
                app.folder.menu = None;
                app.choose_folders(&files, &to);
            },
        ));
    }
    menu.build_overlay(k, layer);
}

/// The preview where the system has none of its own.
pub fn look(app: &App, k: &Kit, window: f32, layer: &mut Vec<El>) {
    let Some(look) = &app.look else { return };
    // In a low window the picture is smaller, so that the buttons below it stay in view.
    let height = LOOK.1.min(window - 200.0).max(0.0);
    let picture = match &look.picture {
        Some(picture) => {
            let (width, tall) = dimensions(picture);
            // A small picture stays as sharp as it is.
            let scale = (LOOK.0 / width).min(height / tall).min(1.0);
            row().w(width * scale).h(tall * scale).pixels_fit(picture, SurfaceFit::Fit).key("look-picture")
        }
        None if look.drawing => Spinner::new().build(k),
        None => col()
            .items_center()
            .gap(8.0)
            .child(icon(kind(app, &look.file), 96.0))
            .child(muted(k, t!("There is no preview of this file.")))
            .key("look-kind"),
    };
    let path = app.place_of(&look.file);
    let open = Button::new(t!("Open"))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            if let Err(e) = tx.open_path(&path) {
                app.notice = Some(t!("Couldn't open the file: {error}", error = e));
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
        .child(row().w_full().h(height + 32.0).center_y().justify_center().child(picture))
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
