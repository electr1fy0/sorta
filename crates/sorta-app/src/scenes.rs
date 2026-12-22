//! The app in named states, for pictures and tests. Each works in a new temporary folder.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use rune::TextEdit;
use sorta_core::ai::Model;
use sorta_core::case::Case;
use sorta_core::{Result, Sorta};

use crate::state::{App, Page, Tab};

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
    App::new(Sorta::new(home.join("data")), Some(home))
}

pub fn open(app: &mut App) {
    *app = demo();
    let downloads = app.settings.folders[0].path.clone();
    app.open_folder(downloads);
    app.settle();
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

/// Always gives the same answers, in order.
pub struct Script(pub std::sync::Mutex<Vec<&'static str>>);

impl Model for Script {
    fn ask(&self, _: &str, _: &str) -> Result<String> {
        let mut answers = self.0.lock().expect("no test panicked here");
        Ok(if answers.len() > 1 { answers.remove(0) } else { answers[0] }.to_owned())
    }
}

fn question(app: &mut App) {
    open(app);
    let answer = r#"{"summary":"","questions":["Which folder should invoices go to?"],"actions":[]}"#;
    app.model = Some(Arc::new(Script(vec![answer].into())));
    app.folder.ask = TextEdit::new("file my invoices");
    app.ask();
    app.settle();
}

fn asked(app: &mut App) {
    open(app);
    let answer = r#"{"summary":"Puts screenshots and invoices in their own folders.","questions":[],"actions":[
        {"kind":"sort","folder":"Screenshots","keywords":["screenshot"]},
        {"kind":"sort","folder":"Taxes","keywords":["invoice"]}]}"#;
    app.model = Some(Arc::new(Script(vec![answer].into())));
    app.folder.ask = TextEdit::new("put screenshots together and invoices in Taxes");
    app.ask();
    app.settle();
}

fn no_key(app: &mut App) {
    open(app);
    app.folder.ask = TextEdit::new("put screenshots together");
    app.ask();
    app.settle();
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
    ("welcome", welcome),
    ("tidy", tidy),
    ("moved", moved),
    ("duplicates", duplicates),
    ("set-aside", set_aside),
    ("delete", delete),
    ("rename", rename),
    ("rename-start", rename_start),
    ("question", question),
    ("asked", asked),
    ("no-key", no_key),
    ("rules", rules),
    ("new-rule", new_rule),
    ("history", history),
    ("settings", settings),
];
