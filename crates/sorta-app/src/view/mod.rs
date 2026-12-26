//! Drawing. Nothing here changes state except through a method on [`App`].

pub mod accent;
mod all;
pub mod arrivals;
mod back;
mod drawings;
mod files;
mod folder;
mod history;
mod intro;
pub mod jump;
pub mod parts;
#[cfg(any(test, debug_assertions))]
pub use intro::RESTING;
mod lesson;
mod messages;
mod never;
pub mod objects;
pub mod pages;
mod rename;
mod rule;
mod setup;
mod show;
mod sidebar;
mod templates;
mod ways;

pub use sidebar::pick_folder;

use sorta_core::t;
use std::path::{Path, PathBuf};

use rune::{Cx, El, Family, Icon, Shadow, SystemContrast, TextStyle, Tx, col, icon, row, text};
use rune_kit::shell::{SplitView, Toolbar};
use rune_kit::{CheckboxColors, Kit, TextInput};

use crate::parts::Host;
use crate::rows::file_name;
use crate::state::{App, Page};
use crate::system::Trouble;

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    crate::tray::set_still(cx.system_reduced_motion());
    let k = theme(app, cx);
    app.still.set(cx.is_reduced_motion());
    // A Mac's menu says whether it enters or leaves full screen, which the green button changes too.
    if cfg!(target_os = "macos") && app.full_screen.replace(cx.is_full_screen()) != cx.is_full_screen() {
        app.link.send(App::name_full_screen);
    }
    let mut layer = Vec::new();
    let (title, page) = match app.page {
        _ if app.is_building() => (rule::heading(app), rule::page(app, &k, cx.window_size().0)),
        Page::Setup(step) => (String::new(), setup::page(app, step, &k, cx.window_size().1)),
        Page::Welcome => ("Sorta".to_owned(), pages::welcome(&k)),
        Page::Folder => {
            let looks = app.looking_back().is_some();
            let page = if looks { back::page(app, &k) } else { folder::page(app, &k) };
            (crate::state::short(&app.folder.path, &app.home), page)
        }
        Page::All => (t!("All folders").to_owned(), all::page(app, &k)),
        Page::Rules => (t!("Rules").to_owned(), pages::rules(app, &k, cx.window_size().0, &mut layer)),
        Page::History => (t!("History").to_owned(), history::page(app, &k)),
        Page::Settings => (t!("Settings").to_owned(), pages::settings(app, &k, cx.accent(), &mut layer)),
    };
    let standing = messages::standing(app, &k);
    let footer = match app.page {
        Page::Folder if !app.is_building() && app.looking_back().is_none() => folder::footer(app, &k),
        Page::All if !app.is_building() => all::footer(app, &k),
        _ => None,
    };
    let coach = lesson::strip(app, &k);
    // Toasts float over the end of the page, and never move it.
    let page = col().w_full().grow(1.0).min_h(0.0).child(page.grow(1.0).min_h(0.0));
    let main = col()
        .key("main")
        .w_full()
        .h_full()
        .child(page.child_if(messages::toasts(app, &k)))
        .child_if(coach)
        .child_if((standing.is_some() || footer.is_some()).then(|| divider(&k)))
        // The row below has room above it already.
        .child_if(standing.map(|lines| if footer.is_some() { lines.pb(0.0) } else { lines }))
        .child_if(footer);
    // A long path loses its middle, so that where it starts and the folder's own name stay.
    let mut toolbar = match app.page {
        Page::Folder if !app.is_building() => {
            let path = text(title.clone()).font(k.ty.ui_medium).color(k.c.text_base).truncate_middle();
            Toolbar::new().center(path.key("title")).label(title)
        }
        Page::Rules if !app.is_building() && app.rules.root.is_some() => {
            Toolbar::new().center(pages::rules_trail(app, &k)).label(title)
        }
        _ => Toolbar::new().title(title),
    };
    if app.page == Page::Rules
        && !app.is_building()
        && app.lesson.is_none()
        && let Some(back) = pages::back_button(app, &k)
    {
        toolbar = toolbar.leading(back);
    }
    // While someone practices, there is nowhere else to go.
    if app.page == Page::Folder && !app.is_building() && app.lesson.is_none() {
        if app.looking_back().is_none() {
            toolbar = toolbar.trailing(folder::rules_button(app, &k));
        }
        toolbar = toolbar.trailing(back::button(&k)).trailing(folder::reveal_button(app, &k));
    }
    // Room for the window's buttons, where they lie over the toolbar.
    let buttons = cx.chrome_insets().trailing;
    if buttons > 0.0 {
        toolbar = toolbar.trailing(row().w(buttons).h(1.0));
    }
    let mut inset = cx.titlebar_inset();
    if cfg!(windows) {
        // Where a Mac has its traffic lights, Windows says whose window it is.
        inset = 34.0 + 40.0 * k.text_scale();
        layer.push(brand(app, &k, inset));
    }
    let mut body = SplitView::new(main);
    if !matches!(app.page, Page::Setup(_)) && app.lesson.is_none() {
        body = body.sidebar(&app.sidebar, |app: &mut App| &mut app.sidebar, sidebar::view(app, &k));
    }
    let body = body.toolbar(toolbar).titlebar_inset(inset).reduced_motion(cx.is_reduced_motion()).build(&k);
    if app.is_building() {
        rule::menus(app, &k, &mut layer);
    }
    templates::dialogs(app, &k, &mut layer);
    sidebar::folder_menu(app, &k, &mut layer);
    sidebar::icon_picker(app, &k, &mut layer);
    files::menu(app, &k, &mut layer);
    files::look(app, &k, cx.window_size().1, &mut layer);
    let frosted = jump::is_see_through(cx);
    jump::overlay(app, &k, cx.window_size().1, frosted, &mut layer);
    if app.jump.open && !app.jump.window {
        parts::overlay(app, &jump::in_window(&k, frosted), Host::Bar, frosted, &mut layer);
    } else if app.is_building() {
        parts::overlay(app, &k, Host::Rule, false, &mut layer);
    }
    rune_kit::root(body, layer).on_drop_files(dropped)
}

/// The window that a Mac has for Settings.
pub fn settings(app: &App, cx: &mut Cx<App>) -> El {
    let k = theme(app, cx);
    let mut layer = Vec::new();
    let section = app.settings_window.section;
    let page = pages::section(app, &k, cx.accent(), &mut layer, section);
    let main = col().key("main").w_full().h_full().child(page.grow(1.0).min_h(0.0));
    let main = main.child_if(messages::in_settings(app, &k));
    let body = SplitView::new(main)
        .sidebar(
            &app.settings_window.sidebar,
            |app: &mut App| &mut app.settings_window.sidebar,
            sidebar::sections(app, &k),
        )
        .hide_sidebar_toggle()
        .toolbar(Toolbar::new().title(section.name()))
        .titlebar_inset(cx.titlebar_inset())
        .reduced_motion(cx.is_reduced_motion())
        .build(&k);
    rune_kit::root(body, layer)
}

/// How high the bar across the top of the window is, which holds the toolbar.
pub const TITLE_BAR: f32 = 48.0;

/// The icon and the name at the start of the bar. The window is dragged by them too.
fn brand(app: &App, k: &Kit, width: f32) -> El {
    let drawing = &crate::app_icon::of(app.settings.app_icon.as_deref()).drawing;
    let name = text("Sorta").font(k.ty.small).color(k.c.text_base);
    let brand = row().absolute(0.0, 0.0).w(width).h(TITLE_BAR).pl(14.0).gap(8.0).center_y();
    brand.window_drag().child(icon(drawing, 16.0).a11y_hidden()).child(name).key("brand")
}

/// Files are sorted and a folder opens.
fn dropped(app: &mut App, paths: &[PathBuf], _: &mut Tx) {
    if app.lesson.is_some() {
        return;
    }
    match paths.first().cloned() {
        // It would open behind the rule.
        Some(_) if app.is_building() => {}
        // Someone who is setting up is choosing folders.
        Some(path) if matches!(app.page, Page::Setup(_) | Page::Welcome) => app.open_folder(path),
        Some(_) => app.drop_on_window(paths.to_vec()),
        None => {}
    }
}

/// Rune's plain look, with boxes and fields that stand out and small text that is easier to read. It follows what
/// the system says about contrast and the size of text.
fn theme(app: &App, cx: &Cx<App>) -> Kit {
    // A contrast theme of Windows brings its own colors, for every app.
    let forced = cx.system_contrast();
    let dark = forced.map_or_else(|| app.settings.theme.dark(cx.system_dark()), |to| to.window.luminance() < 0.5);
    let mut k = Kit::neutral(dark);
    let more = forced.is_some() || cx.system_increased_contrast();
    if more {
        k = k.increased_contrast();
    }
    let accent = match forced {
        Some(to) => to.highlight,
        None => accent::color(app.settings.accent.as_deref(), cx.accent(), k.dark),
    };
    accent::apply(&mut k, accent);
    // The folders are the same in the light and dark looks, so they take the color of the light one.
    let folders = forced.map(|to| to.highlight);
    accent::draw_in(folders.unwrap_or_else(|| accent::color(app.settings.accent.as_deref(), cx.accent(), false)));
    k.metrics.checkbox = Some(CheckboxColors {
        fill: accent,
        border: accent,
        mark: accent::mark(accent),
        unchecked_border: Some(k.c.text_muted.alpha(if more { 1.0 } else { 0.6 })),
        ..CheckboxColors::kit(&k)
    });
    let edge = Shadow { spread: 0.75, color: k.c.text_muted.alpha(if more { 1.0 } else { 0.45 }), ..Shadow::default() };
    k.elevation = k.elevation.clone().with_input(vec![edge]);
    k.ty.small = TextStyle { size: 12.0, ..k.ty.small }.lh(16.0);
    if let Some(to) = forced {
        force(&mut k, to);
    }
    k.with_text_scale(cx.system_text_scale())
}

/// Paints with the colors of the system's contrast theme.
fn force(k: &mut Kit, to: SystemContrast) {
    let c = &mut k.c;
    for ground in [&mut c.page, &mut c.bg_base, &mut c.bg_deep, &mut c.layer_01, &mut c.layer_02, &mut c.layer_03] {
        *ground = to.window;
    }
    (c.surface_base, c.surface_float, c.surface_raised) = (to.window, to.window, to.window);
    for ink in [&mut c.text_base, &mut c.text_muted, &mut c.text_faint, &mut c.text_strong, &mut c.text_weak] {
        *ink = to.text;
    }
    for ink in [&mut c.icon_base, &mut c.icon_muted, &mut c.icon_faint] {
        *ink = to.text;
    }
    for line in [&mut c.border_muted, &mut c.border_weak, &mut c.border_base, &mut c.border_strong] {
        *line = to.text;
    }
    // Light enough for the text on them to stay as it is.
    (c.hover, c.pressed) = (to.highlight.alpha(0.2), to.highlight.alpha(0.35));
    (c.bg_accent, c.border_focus, c.text_accent, c.icon_accent) = (to.highlight, to.highlight, to.text, to.text);
}

/// Boxes for text have a quiet border while someone types in them. The cursor already says where that is, so the
/// accent color is left to what the keyboard is on.
trait Quiet {
    fn quiet(self, k: &Kit) -> El;
}

impl Quiet for TextInput {
    fn quiet(self, k: &Kit) -> El {
        let mut k = k.clone();
        k.c.border_focus = k.c.text_muted;
        self.build(&k)
    }
}

/// Every search is this high, and so are the buttons next to one. It is what the kit gives a field.
const SEARCH: f32 = 28.0;

/// Drawn like the glyphs of the kit, which has none for this.
static TRASH: rune::Icon = rune::Icon {
    name: "sorta-trash",
    view: 16.0,
    body: r#"<path d="M2 4.5H14M6 4.5V2.5H10V4.5M3.5 4.5L4.25 13.5H11.75L12.5 4.5M6.5 7V11M9.5 7V11" stroke="currentColor" stroke-linejoin="round"/>"#,
};

static SIDEWAYS: Icon = Icon {
    name: "sorta-sideways",
    view: 16.0,
    body: r#"<path d="M5 5L2 8L5 11M11 5L14 8L11 11M2 8H14" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

static PENCIL: Icon = Icon {
    name: "sorta-pencil",
    view: 16.0,
    body: r#"<path d="M2.5 13.5L3.2 10.6L10.9 2.9A1.5 1.5 0 0 1 13.1 5.1L5.4 12.8L2.5 13.5ZM9.6 4.2L11.8 6.4" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Three dots, for what is rarely needed.
static MORE: rune::Icon = rune::Icon {
    name: "sorta-more",
    view: 16.0,
    body: r#"<g fill="currentColor"><circle cx="3" cy="8" r="1.25"/><circle cx="8" cy="8" r="1.25"/><circle cx="13" cy="8" r="1.25"/></g>"#,
};

/// Six dots, to drag something by.
static GRIP: rune::Icon = rune::Icon {
    name: "sorta-grip",
    view: 16.0,
    body: r#"<circle cx="6" cy="4" r="1" fill="currentColor"/><circle cx="10" cy="4" r="1" fill="currentColor"/><circle cx="6" cy="8" r="1" fill="currentColor"/><circle cx="10" cy="8" r="1" fill="currentColor"/><circle cx="6" cy="12" r="1" fill="currentColor"/><circle cx="10" cy="12" r="1" fill="currentColor"/>"#,
};

/// What is wrong with a watched folder, in one line, and what helps.
fn trouble(app: &App, path: &Path) -> Option<(String, String)> {
    let name = file_name(&path.to_string_lossy()).to_owned();
    Some(match app.troubles.get(path)? {
        Trouble::Missing => (
            t!("{name} isn't there", name = name),
            t!("Sorta can't watch it now. It carries on by itself when the folder is back.").into(),
        ),
        Trouble::NotAllowed if cfg!(target_os = "macos") => (
            t!("Your Mac keeps Sorta out of {name}", name = name),
            t!("New files stay where they are. Allow Sorta in System Settings, Privacy & Security, Files & Folders. If it is already on there, turn it off and on again.")
                .into(),
        ),
        Trouble::NotAllowed => (
            t!("Sorta isn't allowed to read {name}", name = name),
            t!("New files stay where they are until your account may open this folder.").into(),
        ),
        Trouble::Other(why) => (t!("New files in {name} aren't sorted now", name = name), why.clone()),
    })
}

trait ChildIf {
    fn child_if(self, child: Option<El>) -> Self;
}

impl ChildIf for El {
    fn child_if(self, child: Option<El>) -> El {
        match child {
            Some(child) => self.child(child),
            None => self,
        }
    }
}

fn label(k: &Kit, content: impl Into<String>) -> El {
    text(content.into()).font(k.ty.ui).color(k.c.text_base)
}

fn muted(k: &Kit, content: impl Into<String>) -> El {
    text(content.into()).font(k.ty.ui).color(k.c.text_muted)
}

fn small(k: &Kit, content: impl Into<String>) -> El {
    text(content.into()).font(k.ty.small).color(k.c.text_muted)
}

fn heading(k: &Kit) -> TextStyle {
    TextStyle { size: 24.0, weight: 400.0, family: Family::Named("Fraunces"), ..k.ty.body_medium }.lh(30.0)
}

/// One idea in the middle of an empty page, below a drawing.
fn centered_under(k: &Kit, drawing: El, title: impl Into<String>, detail: impl Into<String>) -> El {
    col()
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .gap(6.0)
        .padding(32.0)
        .child(drawing)
        .child(text(title.into()).font(heading(k)).color(k.c.text_base).role("heading").mt(6.0))
        .child(muted(k, detail).wrap().max_w(420.0).align(rune::Align::Center))
}

fn divider(k: &Kit) -> El {
    row().w_full().h(1.0).fill(k.c.border_muted)
}
