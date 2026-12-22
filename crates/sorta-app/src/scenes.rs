//! The app in named states, for pictures and tests. Each works in a new temporary folder.

use std::fs;
use std::path::PathBuf;

use rune::TextEdit;
use sorta_core::Sorta;
use sorta_core::case::Case;

use crate::state::{App, Page, Step, Tab};

const FILES: [(&str, usize); 20] = [
    ("Invoice March.pdf", 48_000),
    ("Invoice April.pdf", 51_000),
    ("Lease agreement.docx", 130_000),
    ("Reading list.md", 900),
    ("Budget 2026.xlsx", 22_000),
    ("IMG_2041.HEIC", 1_900_000),
    ("IMG_2042.HEIC", 2_100_000),
    ("Screenshot 2026-12-02 at 09.14.png", 410_000),
    ("Screenshot 2026-12-09 at 17.40.png", 380_000),
    ("beach.jpg", 1_400_000),
    ("beach (1).jpg", 1_400_000),
    ("beach copy.jpg", 1_400_000),
    ("Demo day.mov", 3_000_000),
    ("Rain sounds.mp3", 900_000),
    ("photos-export.zip", 2_500_000),
    ("photos-export (1).zip", 2_500_000),
    ("Sorta-0.8.0.dmg", 1_200_000),
    ("poster-draft.psd", 700_000),
    ("logo.sketch", 90_000),
    ("Notes", 300),
];

fn scratch() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("sorta-scene-{}-{number}", std::process::id()));
    fs::create_dir_all(&dir).expect("a temporary folder");
    dir
}

/// An app of its own, with a home folder full of files.
pub fn demo() -> App {
    let mut app = first_launch();
    app.end_setup();
    app
}

/// The same, before the user has seen anything.
pub fn first_launch() -> App {
    let home = scratch();
    let downloads = home.join("Downloads");
    for folder in ["Downloads/Documents", "Desktop"] {
        fs::create_dir_all(home.join(folder)).expect("a temporary folder");
    }
    for (name, size) in FILES {
        // Copies of one photo have the same content, and nothing else does.
        let seed = name.split([' ', '(']).next().unwrap_or(name).trim_end_matches(".jpg").trim_end_matches(".zip");
        let content: Vec<u8> = if seed == "beach" || seed == "photos-export" { seed } else { name }.bytes().collect();
        fs::write(downloads.join(name), content.repeat(size / content.len() + 1)).expect("a temporary file");
    }
    fs::write(downloads.join("Documents/Reading list.md"), "an older one").expect("a temporary file");
    fs::write(home.join("Desktop/todo.txt"), "todo").expect("a temporary file");
    for agent in [".claude", ".codex"] {
        fs::create_dir_all(home.join(agent)).expect("a temporary folder");
    }
    // Where a downloaded app would put the command. This one doesn't come with it.
    let bin = home.join(if cfg!(windows) { "AppData/Local/Microsoft/WindowsApps" } else { ".local/bin" });
    fs::create_dir_all(&bin).expect("a temporary folder");
    fs::write(bin.join(if cfg!(windows) { "sorta.exe" } else { "sorta" }), "").expect("a temporary file");
    App::new(Sorta::new(home.join("data")), Some(home))
}

pub fn open(app: &mut App) {
    *app = demo();
    let downloads = app.settings.folders[0].path.clone();
    app.open_folder(downloads);
    app.settle();
}

fn setup(app: &mut App) {
    *app = first_launch();
}

fn setup_agents(app: &mut App) {
    setup(app);
    app.set_step(Step::Agents);
}

fn setup_added(app: &mut App) {
    setup_agents(app);
    app.add_skill();
    app.settle();
}

fn setup_no_agents(app: &mut App) {
    setup_agents(app);
    app.agents = Default::default();
}

fn setup_folder(app: &mut App) {
    setup(app);
    app.set_step(Step::Folder);
}

fn welcome(app: &mut App) {
    *app = demo();
}

fn tidy(app: &mut App) {
    open(app);
    app.toggle_group("to:Documents");
    app.toggle_group("unmatched");
    app.check(&[0]);
}

fn moved(app: &mut App) {
    open(app);
    app.apply();
    app.settle();
}

fn duplicates(app: &mut App) {
    open(app);
    app.set_tab(Tab::Duplicates);
    app.settle();
}

fn set_aside(app: &mut App) {
    duplicates(app);
    app.apply();
    app.settle();
}

fn delete(app: &mut App) {
    set_aside(app);
    app.deleting = app.folder.finished.as_ref().and_then(|done| done.set_aside.clone());
}

fn rename(app: &mut App) {
    open(app);
    app.set_tab(Tab::Rename);
    app.set_case(Case::Kebab);
    app.settle();
}

fn rename_start(app: &mut App) {
    open(app);
    app.set_tab(Tab::Rename);
}

fn rules(app: &mut App) {
    open(app);
    app.open_rules(None);
}

fn new_rule(app: &mut App) {
    open(app);
    app.new_rule(Some("poster-draft.psd"));
    app.rule.folder = TextEdit::new("Design");
    app.rule.words = TextEdit::new(".psd, .sketch");
}

fn history(app: &mut App) {
    moved(app);
    app.page = Page::History;
    app.history = app.sorta.records(None).ok();
}

fn settings(app: &mut App) {
    *app = demo();
    app.page = Page::Settings;
}

type Scene = (&'static str, fn(&mut App));

pub const ALL: &[Scene] = &[
    ("setup", setup),
    ("setup-agents", setup_agents),
    ("setup-added", setup_added),
    ("setup-no-agents", setup_no_agents),
    ("setup-folder", setup_folder),
    ("welcome", welcome),
    ("tidy", tidy),
    ("moved", moved),
    ("duplicates", duplicates),
    ("set-aside", set_aside),
    ("delete", delete),
    ("rename", rename),
    ("rename-start", rename_start),
    ("rules", rules),
    ("new-rule", new_rule),
    ("history", history),
    ("settings", settings),
];
