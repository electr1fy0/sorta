use rune::{El, FileDialogOptions, Icon, Tx};
use rune_kit::shell::{RowStatus, Sidebar, SidebarRow};
use rune_kit::{Kit, glyphs};

use super::objects;
use crate::rows::file_name;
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
    let options = FileDialogOptions { title: "Choose a folder to sort".into(), ..Default::default() };
    tx.open_folder(options, |app: &mut App, answer, _| match answer {
        Ok(Some(path)) => app.open_folder(path),
        Ok(None) => {}
        Err(e) => app.notice = Some(format!("Couldn't open the folder picker: {e}")),
    });
}

pub fn view(app: &App, k: &Kit) -> El {
    let mut sidebar = Sidebar::new().label("Folders");
    for folder in &app.settings.folders {
        let shown = app.page == Page::Folder && app.folder.path == folder.path;
        let name = file_name(&folder.path.to_string_lossy()).to_owned();
        let (open, remove) = (folder.path.clone(), folder.path.clone());
        let symbol = objects::place(&name);
        let mut row = SidebarRow::new(name)
            .icon(symbol)
            .selected(shown)
            .on_select(move |app: &mut App, _| app.open_folder(open.clone()))
            .on_close(move |app: &mut App, _| app.remove_folder(&remove));
        if folder.automatic {
            row = row.detail(match app.settings.paused {
                true => "Paused",
                false if app.troubles.contains_key(&folder.path) => "Can't watch",
                false => "Watching",
            });
        }
        if app.folder.path == folder.path && app.folder.work.is_some() {
            row = row.status(RowStatus::Busy);
        }
        sidebar = sidebar.child(row.build(k).key(format!("folder:{}", folder.path.display())));
    }
    let add = SidebarRow::new("Add folder…").icon(&glyphs::PLUS).on_select(pick_folder);
    sidebar = sidebar.child(add.build(k).key("add-folder"));

    let page =
        |name: &str, symbol, page: Page| SidebarRow::new(name.to_owned()).icon(symbol).selected(app.page == page);
    if app.updates.is_ready() {
        let restart =
            SidebarRow::new("Restart to update").icon(&UPDATE).on_select(|app: &mut App, _| app.restart_to_update());
        sidebar = sidebar.footer(restart.build(k).key("restart-to-update"));
    } else if let Some(part) = app.updates.progress() {
        let words = match part {
            Some(part) => format!("Updating… {:.0}%", part * 100.0),
            None => "Updating…".to_owned(),
        };
        let row = SidebarRow::new(words).icon(&UPDATE).on_select(|app: &mut App, _| app.open_settings());
        sidebar = sidebar.footer(row.build(k).key("updating"));
    }
    sidebar
        .footer(
            page("Rules", &glyphs::FILE_TEXT, Page::Rules)
                .on_select(|app: &mut App, _| app.open_rules(None))
                .build(k)
                .key("rules"),
        )
        .footer(
            page("History", &glyphs::CLOCK, Page::History)
                .on_select(|app: &mut App, _| app.open_history())
                .build(k)
                .key("history"),
        )
        .footer(
            page("Settings", &SLIDERS, Page::Settings)
                .on_select(|app: &mut App, _| app.open_settings())
                .build(k)
                .key("settings"),
        )
        .build(k)
}
