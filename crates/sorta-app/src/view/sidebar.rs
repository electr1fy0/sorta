use rune::{
    Cursor, El, FileDialogOptions, Icon, Key, KeyEvent, Mods, PointerPress, TextEdit, Tx, col, icon, row, text,
};
use rune_kit::shell::{RowStatus, Sidebar, SidebarHeader, SidebarRow};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit, Menu, MenuItem, Popover, TextInput, glyphs,
};
use sorta_core::i18n::tr;
use sorta_core::{n, t};

use super::{ChildIf, Quiet, objects};
use crate::rows::file_name;
use crate::settings_window::Section;
use crate::state::{App, Page};

static SLIDERS: Icon = Icon {
    name: "sorta-sliders",
    view: 16.0,
    body: r#"<path d="M2.5 5H13.5M2.5 11H13.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/><circle cx="6" cy="5" r="1.75" fill="currentColor"/><circle cx="10.5" cy="11" r="1.75" fill="currentColor"/>"#,
};

static UPDATE: Icon = Icon {
    name: "sorta-update",
    view: 16.0,
    body: r#"<path d="M8 2.5V10.5M4.5 7L8 10.5L11.5 7M2.5 13.5H13.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub fn pick_folder(_: &mut App, tx: &mut Tx) {
    let options = FileDialogOptions { title: t!("Choose a folder to sort").into(), ..Default::default() };
    tx.open_folder(options, |app: &mut App, answer, _| match answer {
        Ok(Some(path)) => app.open_folder(path),
        Ok(None) => {}
        Err(e) => app.notice = Some(t!("Couldn't open the folder picker: {error}", error = e)),
    });
}

pub fn view(app: &App, k: &Kit) -> El {
    let mut sidebar = Sidebar::new().label(t!("Folders"));
    let count = app.settings.folders.len();
    // All folders isn't one of them, so it stands above their heading.
    if app.has_all() {
        let mut all = SidebarRow::new(t!("All folders"))
            .icon(&super::all::FOLDERS)
            .selected(app.page == Page::All)
            .on_select(|app: &mut App, _| app.open_all());
        if app.page == Page::All && app.folder.work.is_some() {
            all = all.status(RowStatus::Busy);
        }
        sidebar = sidebar.child(all.build(k).key("all-folders"));
    }
    if count > 0 {
        // Adding one stays in this place, however long the list gets.
        let add = IconButton::new(&glyphs::PLUS)
            .variant(IconButtonVariant::GhostMuted)
            .control_size(ControlSize::Small)
            .help(t!("Add folder…"))
            .on_press(pick_folder)
            .build(k)
            .key("add-folder");
        sidebar = sidebar.child(SidebarHeader::new(t!("Folders")).action(add).build(k).key("folders"));
    }
    for (at, folder) in app.settings.folders.iter().enumerate() {
        // Its rules are a part of it, so it stays selected there, and pressing it leads back.
        let shown = match app.page {
            Page::Folder => app.folder.path == folder.path,
            Page::Rules => app.rules.root.as_ref() == Some(&folder.path),
            _ => false,
        };
        let name = file_name(&folder.path.to_string_lossy()).to_owned();
        let (open, remove) = (folder.path.clone(), folder.path.clone());
        let symbol = objects::of(&name, folder.icon.as_deref());
        let pick = folder.path.clone();
        let row = SidebarRow::new(name);
        // A row draws its own icon in the color of the others, so one with a color is put there as it is.
        let row = match objects::color(folder.color.as_deref()) {
            Some(color) => row.avatar(icon(symbol, k.text_size(16.0)).color(color)),
            None => row.icon(symbol),
        };
        let mut row = row
            .selected(shown)
            .on_select(move |app: &mut App, _| app.open_folder(open.clone()))
            .on_close(move |app: &mut App, _| app.remove_folder(&remove))
            .reorder(&app.sidebar_order, at, count, |app: &mut App| &mut app.sidebar_order, App::move_folder);
        if folder.automatic {
            row = row.detail(match app.settings.paused {
                true => t!("Paused"),
                false if app.troubles.contains_key(&folder.path) => t!("Can't watch"),
                false => t!("Watching"),
            });
        }
        if app.folder.path == folder.path && app.folder.work.is_some() {
            row = row.status(RowStatus::Busy);
        }
        let row = row.build(k).key(format!("folder:{}", folder.path.display()));
        let row = row.on_secondary_press(move |app: &mut App, at: PointerPress, _| {
            app.folder_menu = Some((pick.clone(), at));
        });
        // Alt with an arrow moves it, as it moves a rule. It keeps the keyboard's attention. Command
        // with Delete takes it off the list, as its close button does for the pointer.
        let gone = folder.path.clone();
        let row = row.on_key(move |app: &mut App, event: &KeyEvent, _| {
            let command = Mods { cmd: true, ctrl: cfg!(not(target_os = "macos")), ..Mods::NONE };
            if event.mods == command && matches!(event.key, Key::Backspace | Key::Delete) {
                app.remove_folder(&gone);
                return true;
            }
            let to = match event.key {
                Key::Up => at.checked_sub(1),
                Key::Down => Some(at + 1),
                _ => None,
            };
            let alt = event.mods == Mods { alt: true, ..Mods::NONE };
            to.filter(|_| alt).map(|to| app.move_folder(at, to)).is_some()
        });
        sidebar = sidebar.child(row);
    }
    // Someone without folders gets a whole line that says what to do.
    if count == 0 {
        let add = SidebarRow::new(t!("Add folder…")).icon(&glyphs::PLUS).on_select(pick_folder);
        sidebar = sidebar.child(add.build(k).key("add-folder"));
    }

    let page =
        |name: &str, symbol, page: Page| SidebarRow::new(name.to_owned()).icon(symbol).selected(app.page == page);
    if app.updates.is_ready() {
        let restart = SidebarRow::new(t!("Restart to update"))
            .icon(&UPDATE)
            .on_select(|app: &mut App, _| app.restart_to_update());
        sidebar = sidebar.footer(restart.build(k).key("restart-to-update"));
    } else if let Some(part) = app.updates.progress() {
        let words = match part {
            Some(part) => t!("Updating… {percent}%", percent = format!("{:.0}", part * 100.0)),
            None => t!("Updating…").to_owned(),
        };
        let row = SidebarRow::new(words).icon(&UPDATE).on_select(|app: &mut App, _| {
            app.show_update_settings();
            app.open_settings();
        });
        sidebar = sidebar.footer(row.build(k).key("updating"));
    }
    sidebar
        .footer(
            page(t!("History"), &glyphs::CLOCK, Page::History)
                .on_select(|app: &mut App, _| app.open_history())
                .build(k)
                .key("history"),
        )
        .footer(
            page(t!("Settings"), &SLIDERS, Page::Settings)
                .on_select(|app: &mut App, _| app.open_settings())
                .build(k)
                .key("settings"),
        )
        .build(k)
}

/// A switch, for what is turned on and off. The sliders stand for all of Settings.
static SWITCH: Icon = Icon {
    name: "sorta-switch",
    view: 16.0,
    body: r#"<rect x="1.75" y="4.25" width="12.5" height="7.5" rx="3.75" stroke="currentColor" stroke-width="1.2" fill="none"/><circle cx="10.5" cy="8" r="2" fill="currentColor"/>"#,
};

static PALETTE: Icon = Icon {
    name: "sorta-look",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.75" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M8 2.25A5.75 5.75 0 0 1 8 13.75Z" fill="currentColor"/>"#,
};

static TERMINAL: Icon = Icon {
    name: "sorta-terminal",
    view: 16.0,
    body: r#"<rect x="1.75" y="2.75" width="12.5" height="10.5" rx="2" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M4.5 6L6.5 8L4.5 10M8.5 10.25H11.5" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

static ABOUT: Icon = Icon {
    name: "sorta-about",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.75" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M8 7.5V11M8 5V5.1" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};

/// The sidebar of the window with Settings.
pub fn sections(app: &App, k: &Kit) -> El {
    let mut sidebar = Sidebar::new().label(t!("Settings"));
    for section in Section::ALL {
        let symbol = match section {
            Section::General => &SWITCH,
            Section::Appearance => &PALETTE,
            Section::Integrations => &TERMINAL,
            Section::About => &ABOUT,
        };
        let row = SidebarRow::new(section.name())
            .icon(symbol)
            .selected(app.settings_window.section == section)
            .on_select(move |app: &mut App, _| app.settings_window.section = section);
        sidebar = sidebar.child(row.build(k).key(format!("settings-section:{section:?}")));
    }
    sidebar.build(k)
}

/// What can be done with a folder of the sidebar, where someone pressed on it.
pub fn folder_menu(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some((path, at)) = &app.folder_menu else { return };
    let (at, name) = (*at, file_name(&path.to_string_lossy()).to_owned());
    let icon = path.clone();
    let change = MenuItem::new(t!("Change icon…")).key("folder:icon").icon(&super::PENCIL).on_select_tx(
        move |app: &mut App, tx| {
            app.folder_menu = None;
            app.icon_picker = Some((icon.clone(), at));
            app.icon_search = TextEdit::default();
            tx.focus("icon-search", false);
        },
    );
    let show = if cfg!(target_os = "macos") {
        t!("Show in Finder")
    } else if cfg!(windows) {
        t!("Show in Explorer")
    } else {
        t!("Show in file manager")
    };
    let shown = path.clone();
    let show =
        MenuItem::new(show).key("folder:show").icon(&glyphs::FOLDER_OPEN).on_select_tx(move |app: &mut App, tx| {
            app.folder_menu = None;
            if let Err(e) = tx.reveal_path(&shown) {
                app.notice = Some(t!("Couldn't show the folder: {error}", error = e));
            }
        });
    let gone = path.clone();
    let remove =
        MenuItem::new(t!("Remove")).key("folder:remove").icon(&glyphs::CLOSE).on_select(move |app: &mut App| {
            app.folder_menu = None;
            app.remove_folder(&gone);
        });
    Menu::new("folder-menu")
        .label(name)
        .open(true)
        .at(at.x, at.y)
        .on_close(|app: &mut App| app.folder_menu = None)
        .item(change)
        .item(show)
        .separator()
        .item(remove)
        .build_overlay(k, layer);
}

/// The icons to pick from for a folder of the sidebar, where someone picked that in its menu.
pub fn icon_picker(app: &App, k: &Kit, layer: &mut Vec<El>) {
    let Some((path, at)) = &app.icon_picker else { return };
    let Some(folder) = app.settings.folder(path) else { return };
    let name = file_name(&path.to_string_lossy()).to_owned();
    let shown = objects::of(&name, folder.icon.as_deref());
    let tint = objects::color(folder.color.as_deref()).unwrap_or(k.c.icon_base);
    let found: Vec<_> = objects::CHOICES
        .iter()
        .filter(|(_, called, _, words)| objects::found(&app.icon_search.text, called, words))
        .collect();
    // As wide with one icon as with all of them.
    let mut grid = col().w(236.0).gap(2.0);
    for line in found.chunks(7) {
        let mut cells = row().gap(2.0);
        for &&(key, called, symbol, _) in line {
            let path = path.clone();
            let cell = row().size(32.0, 32.0).center_y().justify_center().radius(k.radius.md);
            let cell = if std::ptr::eq(symbol, shown) { cell.fill(k.c.pressed) } else { cell.hover_fill(k.c.hover) };
            let cell = cell
                .cursor(Cursor::Pointer)
                .role("button")
                .label(tr(called))
                .focusable(true)
                .on_press(move |app: &mut App| app.set_folder_icon(&path, key))
                .child(icon(symbol, 16.0).color(tint).a11y_hidden());
            cells = cells.child(cell.key(format!("icon:{key}")));
        }
        grid = grid.child(cells);
    }
    if found.is_empty() {
        let none = text(t!("No icon matches")).font(k.ty.small).color(k.c.text_faint);
        grid = grid.child(row().h(32.0).pl(6.0).center_y().child(none));
    }
    // Return picks the first that is found.
    let first = found.first().map(|choice| choice.0);
    let to = path.clone();
    let search = TextInput::new(&app.icon_search)
        .label(t!("Search icons"))
        .placeholder(t!("Search icons"))
        .width(None)
        .on_edit(|app: &mut App| &mut app.icon_search)
        .on_submit(move |app: &mut App, _: &mut Tx| {
            if let Some(key) = first.filter(|_| !app.icon_search.text.is_empty()) {
                app.set_folder_icon(&to, key);
            }
        })
        .on_key_preview(|app: &mut App, event: &KeyEvent, _: &mut Tx| {
            let closes = event.key == Key::Escape && event.mods == Mods::NONE;
            if closes {
                app.icon_picker = None;
            }
            closes
        })
        .quiet(k)
        .key("icon-search");
    let dots =
        [(None, n!("Neutral"))].into_iter().chain(objects::COLORS.iter().map(|&(key, called, _)| (Some(key), called)));
    let mut colors = row().gap(2.0).pt(4.0);
    for (key, called) in dots {
        let path = path.clone();
        let fill = objects::color(key).unwrap_or(k.c.icon_base);
        let dot = row().size(14.0, 14.0).radius(7.0).fill(fill).a11y_hidden();
        let cell = row().size(32.0, 28.0).center_y().justify_center().radius(k.radius.md);
        let cell = if folder.color.as_deref() == key { cell.fill(k.c.pressed) } else { cell.hover_fill(k.c.hover) };
        let cell = cell
            .cursor(Cursor::Pointer)
            .role("button")
            .label(t!("{color} lines", color = tr(called)))
            .focusable(true)
            .on_press(move |app: &mut App| app.set_folder_color(&path, key))
            .child(dot);
        colors = colors.child(cell.key(format!("color:{}", key.unwrap_or("plain"))));
    }
    let title = text(t!("Icon for {name}", name = name)).font(k.ty.ui_medium).color(k.c.text_base).truncate().shrink();
    let back = (folder.icon.is_some() || folder.color.is_some()).then(|| {
        let path = path.clone();
        let back = Button::new(t!("Use the usual one")).variant(ButtonVariant::GhostMuted);
        back.on_press(move |app: &mut App| app.usual_folder_icon(&path)).build(k).key("usual-icon")
    });
    let head = row().w_full().min_h(28.0).pl(6.0).gap(8.0).center_y().child(title.grow(1.0).min_w(0.0));
    let body = col().gap(6.0).child(head.child_if(back)).child(search).child(grid).child(colors);
    Popover::new("folder-icon")
        .label(t!("Icon for {name}", name = name))
        .at(at.x, at.y)
        .open(true)
        .padding(8.0)
        .on_close(|app: &mut App| app.icon_picker = None)
        .child(body)
        .build_overlay(k, layer);
}
