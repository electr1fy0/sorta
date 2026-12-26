//! The app in named states, for pictures and tests. Each works in a new temporary folder.

use std::fs;
use std::path::{Path, PathBuf};

use rune::{PointerPress, TextEdit};
use sorta_core::{Job, Request, Rules, Sorta};

use crate::builder::{Act, Menu, Swap};
use crate::global;
use crate::history::Line;
use crate::lesson::Task;
use crate::rename::{Kind, NameField};
use crate::state::{App, Page, Step};
use crate::system::Trouble;
use crate::tray;
use crate::update::Status;
use crate::view::RESTING;
use crate::view::arrivals;
use sorta_words::{Ask, Split};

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

#[cfg(not(test))]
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
    // Folders that already have their rules.
    for folder in app.settings.folders.clone() {
        give_usual_rules(&app, &folder.path);
    }
    app
}

/// Rules by kind of file, for a folder that no one is going to be asked about.
pub fn give_usual_rules(app: &App, folder: &Path) {
    let usual = Rules::Text(sorta_core::config::DEFAULT.to_owned());
    app.sorta.give_own_rules(folder, &usual).expect("rules");
}

/// The same, before the user has seen anything.
pub fn first_launch() -> App {
    #[cfg(not(test))]
    let home = scratch();
    #[cfg(test)]
    let scene = tempfile::Builder::new().prefix("sorta-scene-").tempdir().unwrap();
    #[cfg(test)]
    let home = scene.path().to_owned();
    let downloads = home.join("Downloads");
    for folder in ["Downloads/Documents", "Desktop"] {
        fs::create_dir_all(home.join(folder)).expect("a temporary folder");
    }
    for (name, size) in FILES {
        // Copies of one photo have the same content, and nothing else does.
        let seed = name.split([' ', '(']).next().unwrap_or(name).trim_end_matches(".jpg").trim_end_matches(".zip");
        let content: Vec<u8> = if seed == "beach" || seed == "photos-export" { seed } else { name }.bytes().collect();
        let mut content = content.repeat(size / content.len() + 1);
        // What a file holds counts, not its ending.
        let picture: &[u8] = match name {
            // Taken in Panjim.
            _ if name.ends_with(".HEIC") => include_bytes!("scene-photo.jpg"),
            _ if name.starts_with("beach") => include_bytes!("scene-beach.jpg"),
            _ if name.starts_with("Screenshot") => include_bytes!("scene-window.jpg"),
            _ => &[],
        };
        content.splice(0..0, picture.iter().copied());
        fs::write(downloads.join(name), content).expect("a temporary file");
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
    let app = App::new(Sorta::new(home.join("data")), Some(home));
    // A scene can replace the entire app in place. Its home lives exactly as long as that app.
    #[cfg(test)]
    let app = {
        let mut app = app;
        app.scene_home = Some(scene);
        app
    };
    app
}

pub fn open(app: &mut App) {
    *app = demo();
    let downloads = app.settings.folders[0].path.clone();
    app.open_folder(downloads);
    app.settle();
    draw_pictures(app);
}

/// A snapshot is one frame, which would come before them.
fn draw_pictures(app: &mut App) {
    let moved = app.history.iter().flatten().flat_map(|past| &past.files).filter_map(|file| file.path.clone());
    for path in FILES.iter().map(|(name, _)| app.place_of(name)).chain(moved) {
        app.pictures.get(&path, &app.link);
    }
    while app.pictures.is_busy() {
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    app.receive();
}

fn setup(app: &mut App) {
    *app = first_launch();
    // A snapshot is the first frame, when no file has come in yet.
    app.shown_since = Some(-RESTING);
}

fn setup_agents(app: &mut App) {
    setup(app);
    app.set_step(Step::Agents);
}

fn setup_copied(app: &mut App) {
    setup_agents(app);
    // There is no clipboard without a press, so only the words after it are shown.
    app.settings_note = Some("Copied. Paste it into your agent.".into());
}

fn setup_folder(app: &mut App) {
    setup(app);
    app.set_step(Step::Folder);
}

/// A folder that no one has said anything about.
fn new_folder(app: &mut App) {
    setup_folder(app);
    let downloads = app.settings.folders[0].path.clone();
    app.open_folder(downloads);
    app.settle();
}

/// The same for someone who has no templates.
fn new_folder_no_templates(app: &mut App) {
    setup_folder(app);
    app.sorta.save_templates(&[]).expect("no templates");
    let downloads = app.settings.folders[0].path.clone();
    app.open_folder(downloads);
    app.settle();
}

/// A folder without rules and without files.
fn no_rules(app: &mut App) {
    new_folder_no_templates(app);
    for (name, _) in FILES {
        fs::remove_file(app.folder.path.join(name)).expect("a removal");
    }
    app.pick_way(None);
    app.settle();
}

fn picked(app: &mut App) {
    new_folder(app);
    app.pick_way(Some(0));
    app.settle();
    draw_pictures(app);
}

fn lesson_pick(app: &mut App) {
    setup(app);
    app.start_lesson();
    app.settle();
}

fn lesson_move(app: &mut App) {
    lesson_pick(app);
    app.pick_way(Some(0));
    app.settle();
    draw_pictures(app);
}

fn lesson_undo(app: &mut App) {
    lesson_move(app);
    app.still.set(true);
    app.apply();
    app.settle();
}

fn lesson_keep(app: &mut App) {
    lesson_undo(app);
    let moved = app.lesson.as_ref().and_then(|lesson| lesson.moved.clone()).expect("a move");
    app.undo(&moved);
    app.settle();
}

fn lesson_arrived(app: &mut App) {
    lesson_keep(app);
    let path = app.folder.path.clone();
    app.set_automatic(&path, true);
    app.deliver();
    app.settle();
    draw_pictures(app);
}

fn lesson_rule(app: &mut App) {
    lesson_arrived(app);
    app.did(Task::Keep);
}

fn setup_more(app: &mut App) {
    setup(app);
    app.set_step(Step::More);
    app.shown_since = Some(-10.0);
}

fn lesson_done(app: &mut App) {
    lesson_rule(app);
    app.new_rule();
    app.rule.add(Ask::Name, "invoice");
    app.rule.folder = TextEdit::new("Invoices");
    app.save_rule();
    app.settle();
}

fn welcome(app: &mut App) {
    *app = demo();
}

fn sort(app: &mut App) {
    open(app);
    app.toggle_group("to:Documents");
    app.toggle_group("unmatched");
    app.check(&[0]);
}

/// A folder of the sidebar with an icon of its own, and another being picked.
fn folder_icon(app: &mut App) {
    open(app);
    let [downloads, desktop] = [0, 1].map(|i| app.settings.folders[i].path.clone());
    app.set_folder_icon(&desktop, "work");
    app.set_folder_color(&desktop, Some("orange"));
    app.icon_picker = Some((downloads, PointerPress { x: 60.0, y: 70.0 }));
}

/// A file is held over a folder that it wasn't going to.
fn dragging(app: &mut App) {
    open(app);
    app.toggle_group("to:Images");
    app.choose_folder("logo.sketch", "Images");
    app.settle();
    app.drag(Some("beach.jpg"));
    app.drag_over("to:Documents", "Documents", true);
}

fn file_menu(app: &mut App) {
    open(app);
    app.toggle_group("to:Images");
    app.open_file_menu("beach.jpg", PointerPress { x: 420.0, y: 260.0 });
}

fn look(app: &mut App) {
    open(app);
    app.toggle_group("to:Images");
    app.show_look("beach.jpg");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.look.as_ref().is_some_and(|look| look.drawing) && std::time::Instant::now() < deadline {
        app.receive();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn moved(app: &mut App) {
    open(app);
    app.apply();
    app.settle();
}

/// The moment after Move is pressed, with one folder open.
fn sorting(app: &mut App) {
    open(app);
    app.toggle_group("to:Images");
    move_all(app);
}

fn move_all(app: &mut App) {
    draw_pictures(app);
    // The page isn't laid out yet.
    app.stage = [0.0, 0.0, 704.0, 458.0];
    app.apply();
    app.settle();
}

/// Three files, of which nothing is left to sort.
fn all_sorted(app: &mut App) {
    open(app);
    for (name, _) in FILES {
        if !["Invoice March.pdf", "IMG_2041.HEIC", "beach.jpg"].contains(&name) {
            fs::remove_file(app.folder.path.join(name)).expect("a removal");
        }
    }
    app.preview();
    app.settle();
    move_all(app);
}

/// A move of a thousand files.
fn many(app: &mut App) {
    open(app);
    for i in 0..1000 {
        let ending = ["jpg", "pdf", "mp3", "mov", "zip"][i % 5];
        fs::write(app.folder.path.join(format!("File {i:04}.{ending}")), i.to_string()).expect("a temporary file");
    }
    app.preview();
    app.settle();
    move_all(app);
}

/// One file was unticked, and another changed while the list was on screen.
fn some_stayed(app: &mut App) {
    open(app);
    let untick = app.folder.plan.iter().flat_map(|plan| &plan.operations).position(|op| op.source == "beach.jpg");
    app.check(&untick.into_iter().collect::<Vec<_>>());
    fs::write(app.folder.path.join("Budget 2026.xlsx"), "a newer one").expect("a temporary file");
    app.apply();
    app.settle();
}

/// A new file in a watched folder.
fn arrived(app: &mut App) {
    open(app);
    let request = Request { root: app.folder.path.clone(), ..Request::default() };
    let mut plan = app.sorta.plan_sort(&request, &Job::default()).expect("a plan");
    plan.operations.retain(|op| op.source == "Invoice April.pdf");
    let record = app.sorta.apply_arrivals(&plan, &Job::default()).expect("a sorted file");
    app.arrived(record);
    app.settle();
}

fn missing(app: &mut App) {
    open(app);
    let gone = app.folder.path.with_file_name("Old laptop");
    app.open_folder(gone);
    app.settle();
}

/// Everything that can be wrong at once, on a page without other buttons.
fn trouble(app: &mut App) {
    open(app);
    app.interrupted = vec![{
        app.apply();
        app.settle();
        app.sorta.records(None).expect("records").remove(0)
    }];
    app.notice = Some("Sorta is still moving files. Restart it when that is done.".into());
    app.open_rules(None);
    app.rules.error = Some("Keep at least one rule.".into());
}

/// The search of a folder, about to move its extra copies to the Trash.
pub fn find_copies(app: &mut App) {
    app.start_search();
    app.rule.add(Ask::ExtraCopy, "");
    app.rule.set(Act::Trash, true);
    app.try_rule();
}

/// A folder of coursework, with a copy of one folder, files that two folders need and a stray download.
pub fn coursework(app: &mut App) {
    open(app);
    let root = app.folder.path.join("Internship");
    let same = [
        ("Review/Report.pdf", "Review - Copy/Report.pdf", 210_000),
        ("Review/Slides.pptx", "Review - Copy/Slides.pptx", 480_000),
        ("Review/evidence/offer.pdf", "Review - Copy/evidence/offer.pdf", 90_000),
        ("maven/surefire/LICENSE.txt", "maven/clean/LICENSE.txt", 11_000),
        ("Week 1/certificate.pdf", "Week 2/certificate.pdf", 140_000),
        ("Assignment 3.docx", "Assignment 3 (1).docx", 38_000),
    ];
    for (i, (file, other, size)) in same.into_iter().enumerate() {
        for name in [file, other] {
            let path = root.join(name);
            fs::create_dir_all(path.parent().expect("in a folder")).expect("a temporary folder");
            fs::write(path, [i as u8 + 1].repeat(size)).expect("a temporary file");
        }
    }
    fs::write(root.join("Review/notes.md"), "first").expect("a temporary file");
    fs::write(root.join("Review - Copy/notes.md"), "changed since").expect("a temporary file");
    app.open_folder(root);
    app.settle();
}

fn copied_folder(app: &mut App) {
    coursework(app);
    find_copies(app);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !app.rule.is_fresh && std::time::Instant::now() < deadline {
        app.receive();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The search of a folder, about to clean up every name.
pub fn clean_names(app: &mut App) {
    app.start_search();
    app.rule.add(Ask::Every, "");
    app.rule.set(Act::Move, false);
    app.rule.set(Act::CleanUp, true);
    app.try_rule();
}

fn duplicates(app: &mut App) {
    open(app);
    find_copies(app);
    app.settle();
}

/// The moment after the copies went away, and after files got new names.
fn joining(app: &mut App) {
    duplicates(app);
    do_once(app);
}

fn renaming(app: &mut App) {
    rename(app);
    do_once(app);
}

fn do_once(app: &mut App) {
    draw_pictures(app);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !app.rule.is_fresh && std::time::Instant::now() < deadline {
        app.receive();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // The page isn't laid out yet.
    app.stage = [0.0, 0.0, 704.0, 458.0];
    app.do_once();
    app.settle();
}

/// Sets the extra copies aside, in a folder of their own.
pub fn set_copies_aside(app: &mut App) {
    let request = Request { root: app.folder.path.clone(), max_depth: usize::MAX, ..Request::default() };
    let plan = app.sorta.plan_duplicates(&request, &Job::default()).expect("a plan");
    let left_out = plan.operations.iter().filter(|op| op.optional).map(|op| op.source.clone()).collect();
    app.apply_plan(plan, left_out);
}

fn set_aside(app: &mut App) {
    open(app);
    set_copies_aside(app);
    app.settle();
}

fn no_copies(app: &mut App) {
    joining(app);
    find_copies(app);
    app.settle();
}

fn rename(app: &mut App) {
    open(app);
    clean_names(app);
    app.settle();
}

fn rename_build(app: &mut App) {
    rename(app);
    app.rule.lines.clear();
    app.rule.add(Ask::Type, "images");
    app.rule.set(Act::Rename, true);
    app.try_rule();
    app.settle();
}

fn rename_mistake(app: &mut App) {
    rename_build(app);
    app.rule.name = NameField::new("{date} {plaec}", Kind::Photos);
    app.try_rule();
}

fn rename_replace(app: &mut App) {
    rename(app);
    app.rule.set(Act::CleanUp, false);
    app.rule.set(Act::Replace, true);
    app.rule.replace = Some(Swap { find: TextEdit::new("invoice"), with: TextEdit::new("Bill"), regex: false });
    app.try_rule();
    app.settle();
}

fn rename_unchanged(app: &mut App) {
    rename_replace(app);
    app.rule.settled_open = true;
}

/// With a rule that also names its files.
fn rules(app: &mut App) {
    open(app);
    app.new_rule();
    app.rule.folder = TextEdit::new("Invoices");
    app.rule.set(Act::Move, true);
    app.rule.add(Ask::Name, "invoice, receipt");
    app.rule.set(Act::Rename, true);
    app.rule.name = NameField::new("{year}-{month} {name}", Kind::All);
    app.open_rules(None);
    app.save_rule();
    app.settle();
    app.open_rules(None);
}

/// A few things to leave alone.
fn never_touch(app: &mut App) {
    rules(app);
    let root = app.rules.root.clone().expect("a folder");
    fs::create_dir_all(root.join("Work in progress")).expect("a temporary folder");
    for entry in ["Work in progress", "*.psd", "Projects/client"] {
        app.rules.ignore = TextEdit::new(entry);
        app.save_ignore();
    }
    app.leave_alone(&root, &[root.join("logo.sketch")]);
}

/// The menu with the folders, which all have their own rules.
fn rules_picker(app: &mut App) {
    rules(app);
    app.rules.picker.open();
}

/// Templates, of which Desktop has none of its own yet.
fn templates(app: &mut App) {
    rules(app);
    app.change_rule(0);
    app.rule.title = TextEdit::new("What I owe");
    app.save_as_template(None);
    app.close_rule();
    let desktop = app.settings.folders[1].path.clone();
    app.open_rules(Some(desktop.clone()));
    for _ in 0..3 {
        app.delete_rule(1);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.templates.used.is_empty() && std::time::Instant::now() < deadline {
        app.receive();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The rules of a template are shown.
fn template_open(app: &mut App) {
    templates(app);
    app.open_template(0);
}

/// A name for all rules of a folder.
fn template_naming(app: &mut App) {
    templates(app);
    app.name_folder_template();
}

/// A template was changed that two folders have.
fn changed_template(app: &mut App) {
    templates(app);
    app.change_template_rule(0, 4);
    app.rule.folder = TextEdit::new("Old archives");
    app.save_rule();
}

/// With a rule for each thing that can be asked about a file.
fn conditions(app: &mut App) {
    open(app);
    let path = app.settings.folders[0].path.join(".sorta/config");
    let rules = "rules:
  - {folder: Documents, keywords: [.pdf, .docx, .txt]}
  - {folder: Images, keywords: [.jpg, .png]}
  - {folder: Installers, keywords: [.dmg, .exe]}
  - {folder: 'Screenshots/{year}-{month}', name: Old screenshots, keywords: [Screenshot], older_than: 1 month}
  - {folder: Bank, text: [account statement]}
  - {folder: Work, name: From the office, from: [acme.com]}
  - {trash: true, keywords: [.dmg, .exe], older_than: 30 days}";
    app.sorta.save_config(&path, rules).expect("saves");
    app.open_rules(None);
}

/// One rule for each thing that can happen to a file.
fn results(app: &mut App) {
    open(app);
    let path = app.settings.folders[0].path.join(".sorta/config");
    let rules = "rules:
  - {folder: Images, keywords: [.jpg, .png]}
  - {trash: true, keywords: [.dmg, .exe], older_than: 30 days}
  - {stay: true, name: Tidy names, keywords: [.pdf], clean: true}
  - {folder: Music, keywords: [.mp3]}
  - {folder: Videos, keywords: [.mp4]}
  - {folder: Documents, keywords: [.docx]}";
    app.sorta.save_config(&path, rules).expect("saves");
    app.open_rules(None);
}

/// Waits for what the rule would do.
/// A rule with everything it can do besides moving.
fn rule_also(app: &mut App) {
    open(app);
    app.new_rule();
    app.rule.add(Ask::Type, ".zip");
    app.rule.set(Act::Move, true);
    app.rule.folder = TextEdit::new("Archives");
    app.rule.copy_to = Some(TextEdit::new("~/Backup"));
    app.rule.run = Some(TextEdit::new(r#"chmod a-w "$1""#));
    wait_for_rule(app);
}

/// Rules that came with commands nobody has allowed yet.
fn rules_waiting(app: &mut App) {
    open(app);
    let rules = "top_rule_wins: true\nrules:\n  - {folder: Scans, keywords: [scan], run: 'ocrmypdf \"$1\" \"$1\"'}\n  \
                 - {folder: Archives, keywords: [.zip], copy_to: '~/Backup'}\n";
    let folder = app.settings.folders[0].path.join(".sorta");
    fs::create_dir_all(&folder).expect("a temporary folder");
    fs::write(folder.join("config"), rules).expect("rules");
    app.open_rules(None);
    app.settle();
}

fn wait_for_rule(app: &mut App) {
    app.try_rule();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.rule.preview.is_none() && std::time::Instant::now() < deadline {
        app.receive();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn rule_conditions(app: &mut App) {
    conditions(app);
    app.change_rule(0);
    app.rule.folder = TextEdit::new("Old installers");
    for ask in [Ask::Type, Ask::NotName, Ask::LargerThan, Ask::SmallerThan, Ask::From, Ask::Text] {
        app.add_ask(ask);
    }
    app.rule.trash = false;
    wait_for_rule(app);
}

/// Photos in a folder for each month, with a built name.
fn new_rule(app: &mut App) {
    open(app);
    app.new_rule();
    app.rule.add(Ask::Type, "images");
    app.rule.add(Ask::Name, "beach, screenshot");
    app.rule.add(Ask::NotName, "copy");
    app.rule.set(Act::Move, true);
    app.rule.folder = TextEdit::new("Pictures");
    app.rule.split = Split::Month;
    app.rule.set(Act::CleanUp, true);
    app.rule.set(Act::Rename, true);
    app.rule.name = NameField::new("{date} {name}", Kind::Photos);
    wait_for_rule(app);
}

/// A rule about whole folders, and the folders that it would move.
fn rule_folders(app: &mut App) {
    open(app);
    for (folder, files) in [
        ("Goa trip", ["IMG_1.jpg", "IMG_2.jpg", "IMG_3.jpg"]),
        ("Mum's birthday", ["cake.jpg", "family.jpg", "wishes.txt"]),
        ("portfolio-site", ["logo.png", "hero.png", "package.json"]),
    ] {
        let at = app.folder.path.join(folder);
        fs::create_dir_all(&at).expect("a temporary folder");
        for file in files {
            fs::write(at.join(file), folder).expect("a temporary file");
        }
    }
    app.preview();
    app.settle();
    app.new_rule();
    app.set_rule_folders(true);
    app.rule.add(Ask::Mostly, "images");
    app.rule.add(Ask::HasNoType, "documents");
    app.rule.set(Act::Move, true);
    app.rule.folder = TextEdit::new("Albums");
    wait_for_rule(app);
}

/// A rule that looks for a tag of the Finder and adds one. Only a Mac shows this.
fn rule_tags(app: &mut App) {
    open(app);
    app.new_rule();
    app.rule.add(Ask::Name, "invoice");
    app.rule.add(Ask::NotTagged, "Work");
    app.rule.set(Act::Tag, true);
    app.rule.tags = Some(TextEdit::new("Red"));
    wait_for_rule(app);
}

/// A rule that packs files into a zip for each year.
fn rule_compress(app: &mut App) {
    open(app);
    app.new_rule();
    app.rule.add(Ask::Type, "documents");
    app.rule.set(Act::Compress, true);
    app.rule.folder = TextEdit::new("Archive");
    app.rule.split = Split::Year;
    wait_for_rule(app);
}

/// A rule whose files stay as they are.
fn rule_leave(app: &mut App) {
    open(app);
    app.new_rule();
    app.rule.add(Ask::Type, ".pdf");
    app.rule.set(Act::Leave, true);
    wait_for_rule(app);
}

/// Rules that leave files alone, compress them and take a tag off, in the list.
fn rules_actions(app: &mut App) {
    open(app);
    let rules = "top_rule_wins: true\nrules:\n  - {stay: true, keywords: [invoice]}\n  \
                 - {folder: 'Archive/{year}', compress: true, keywords: [.pdf, .docx], older_than: 1 year}\n  \
                 - {stay: true, keywords: [.pdf], remove_tag: Urgent}\n  - {folder: Pictures, keywords: [.jpg]}\n";
    let folder = app.settings.folders[0].path.join(".sorta");
    fs::create_dir_all(&folder).expect("a temporary folder");
    fs::write(folder.join("config"), rules).expect("rules");
    app.open_rules(None);
    app.settle();
}

/// A name that needs several words, and gets cleaned up.
fn rule_names(app: &mut App) {
    open(app);
    for name in ["Acme invoice (1).pdf", "ACME bill May copy.pdf", "Acme logo.png"] {
        fs::write(app.place_of(name), name).expect("a temporary file");
    }
    app.preview();
    app.settle();
    app.new_rule();
    app.rule.add(Ask::Name, "invoice, bill");
    app.rule.add(Ask::Name, "acme");
    app.rule.set(Act::Move, true);
    app.rule.title = TextEdit::new("Acme bills");
    app.rule.folder = TextEdit::new("Acme");
    app.rule.set(Act::CleanUp, true);
    wait_for_rule(app);
}

/// Text in names is replaced, and the menu says what else could happen.
fn rule_actions(app: &mut App) {
    rename_replace(app);
    app.rule.toggle_menu(Menu::Acts);
}

fn rule_more(app: &mut App) {
    new_rule(app);
    app.rule.toggle_menu(Menu::More);
}

fn empty_rule(app: &mut App) {
    open(app);
    app.open_rules(None);
    app.new_rule();
    wait_for_rule(app);
}

/// Someone types what they look for.
fn rule_search(app: &mut App) {
    open(app);
    app.start_search();
    app.rule.query = TextEdit::new("invoice");
    app.search_changed();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.rule.ideas.iter().any(|idea| idea.count.is_none() && idea.ask != Ask::Text)
        && std::time::Instant::now() < deadline
    {
        app.receive();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Someone types a rule.
fn say(app: &mut App, words: &str) {
    open(app);
    app.start_search();
    wait_for_rule(app);
    app.rule.query = TextEdit::new(words);
    app.search_changed();
    wait_for_rule(app);
}

fn rule_sentence(app: &mut App) {
    say(app, "screenshots older than a week to Trash");
}

fn rule_convert(app: &mut App) {
    say(app, "convert heic to jpg and move to Pictures");
    // The first answer is the one from before these words.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !app.rule.is_fresh && std::time::Instant::now() < deadline {
        app.receive();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    draw_pictures(app);
}

fn rule_sentence_unsure(app: &mut App) {
    say(app, "old pdfs and images to Ima");
}

/// The ⌘K bar with these words typed into it.
fn type_in_bar(app: &mut App, words: &str) {
    open(app);
    app.open_jump();
    app.jump.query = TextEdit::new(words);
    app.jump_typed();
    app.settle();
    draw_pictures(app);
}

fn jump(app: &mut App) {
    type_in_bar(app, "In Downloads, move PDFs to Work");
}

fn jump_find(app: &mut App) {
    type_in_bar(app, "PDFs under 50 MB in Downloads");
}

fn jump_trash(app: &mut App) {
    type_in_bar(app, "trash screenshots on my desktop");
}

fn jump_unknown(app: &mut App) {
    type_in_bar(app, "In Downloads, old PDFs to Work");
}

/// As it opens over a folder.
fn jump_empty(app: &mut App) {
    open(app);
    app.open_jump();
    app.settle();
}

/// A part of the words is open to be changed.
fn jump_part(app: &mut App) {
    type_in_bar(app, "In Downloads, PDFs older than 1 week to Work");
    app.open_part(crate::parts::Host::Bar, 2);
}

fn rule_parts(app: &mut App) {
    say(app, "pdfs older than 1 week to Archive by month");
}

fn rule_part(app: &mut App) {
    rule_parts(app);
    app.open_part(crate::parts::Host::Rule, 1);
}

fn jump_names(app: &mut App) {
    type_in_bar(app, "invoices to Work");
}

/// The bar by itself, as the keys open it. Draw these with `--window jump`.
fn jump_panel(app: &mut App, words: &str) {
    *app = demo();
    app.open_jump_window();
    app.jump.query = TextEdit::new(words);
    app.jump_typed();
    app.settle();
    draw_pictures(app);
    rune::scene_window(global::panel(global::height(app), None, app.settings.theme.scheme()));
}

fn panel_empty(app: &mut App) {
    jump_panel(app, "");
}

fn panel(app: &mut App) {
    jump_panel(app, "move PDFs to Work");
}

/// Two rules are off.
fn switched_off(app: &mut App) {
    rules(app);
    app.switch_rule(0, false);
    app.switch_rule(4, false);
}

/// A code project, opened like any folder.
pub fn project(app: &mut App) {
    *app = demo();
    let site = app.settings.folders[0].path.with_file_name("site");
    for (name, text) in [(".git/HEAD", "x"), ("package.json", "{}"), ("README.md", "x"), ("logo.png", "x")] {
        let path = site.join(name);
        fs::create_dir_all(path.parent().unwrap_or(&site)).expect("a temporary folder");
        fs::write(path, text).expect("a temporary file");
    }
    give_usual_rules(app, &site);
    app.open_folder(site);
}

fn history(app: &mut App) {
    moved(app);
    app.page = Page::History;
    app.read_history();
}

fn history_empty(app: &mut App) {
    open(app);
    app.open_history();
    app.settle();
}

/// Some days of watching, a change by hand with its files, and what someone did to those since.
pub fn history_files(app: &mut App) {
    open(app);
    let downloads = app.folder.path.clone();
    let kinds = [("Receipt", "pdf"), ("Holiday", "jpg"), ("Interview", "mp3"), ("Contract", "docx"), ("Clip", "mov")];
    // Its rules stay where they are.
    let entries = fs::read_dir(&downloads).expect("files").flatten().map(|entry| entry.path());
    let old: Vec<_> = entries.filter(|path| !path.ends_with(".sorta")).collect();
    let aside = downloads.with_file_name("aside");
    fs::create_dir_all(&aside).expect("a temporary folder");
    let away = |path: &PathBuf| aside.join(path.file_name().expect("a name"));
    old.iter().for_each(|path| fs::rename(path, away(path)).expect("a move"));
    let request = Request { root: downloads.clone(), ..Request::default() };
    for i in 0..30_i64 {
        let (name, ending) = kinds[i as usize % kinds.len()];
        fs::write(downloads.join(format!("{name} {}.{ending}", i + 1)), format!("{i}")).expect("a temporary file");
        let plan = app.sorta.plan_sort(&request, &Job::default()).expect("a plan");
        let record = app.sorta.apply_arrivals(&plan, &Job::default()).expect("a sorted file");
        // Three days with some hours in between.
        date_back(app, &record.id, 24 * (1 + i / 10) + i % 10);
    }
    for path in &old {
        let from = away(path);
        if from.is_file() {
            fs::rename(from, path).expect("a move");
        }
    }
    app.preview();
    app.settle();
    app.apply();
    app.settle();
    app.page = Page::History;
    app.read_history();
    let id = app.history.as_ref().expect("a history")[0].record.id.clone();
    app.undo_file(&id, "Documents/Budget 2026.xlsx");
    app.settle();
    fs::create_dir_all(downloads.join("Trip")).expect("a temporary folder");
    fs::rename(downloads.join("Images/IMG_2042.HEIC"), downloads.join("Trip/IMG_2042.HEIC")).expect("a move");
    fs::remove_file(downloads.join("Images/beach copy.jpg")).expect("a removal");
    app.toggle_entry(&id);
    app.read_history();
    draw_pictures(app);
}

/// The files of one folder, with the rules that moved them, one of which has a name.
fn history_rules(app: &mut App) {
    open(app);
    let downloads = app.folder.path.clone();
    let rules = "top_rule_wins: true\nrules:\n  - {folder: Documents/Bills, keywords: [invoice], name: Bills}\n  \
                 - {folder: Documents, keywords: [.pdf, .docx, .xlsx, .md]}\n  \
                 - {folder: Images, keywords: [.png, .jpg, .heic]}";
    app.sorta.save_config(&downloads.join(".sorta/config"), rules).expect("rules");
    let request = Request { root: downloads, ..Request::default() };
    let plan = app.sorta.plan_sort(&request, &Job::default()).expect("a plan");
    let record = app.sorta.apply(&plan, None, &Job::default()).expect("a sort");
    app.page = Page::History;
    app.read_history();
    app.toggle_entry(&record.id);
    app.read_history();
    let folders: Vec<_> = app
        .history_lines
        .iter()
        .filter_map(|line| match line {
            crate::history::Line::Folder(group) => Some(group.key.clone()),
            _ => None,
        })
        .collect();
    app.opened_folders.extend(folders);
    app.read_history();
    draw_pictures(app);
}

/// Some days of sorting to look back over, and what someone did to the files since.
pub fn past_days(app: &mut App) {
    open(app);
    let downloads = app.folder.path.clone();
    let aside = downloads.with_file_name("aside");
    fs::create_dir_all(&aside).expect("a temporary folder");
    let entries = fs::read_dir(&downloads).expect("files").flatten().map(|entry| entry.path());
    for path in entries.filter(|path| path.is_file()).collect::<Vec<_>>() {
        fs::rename(&path, aside.join(path.file_name().expect("a name"))).expect("a move");
    }
    fs::remove_dir_all(downloads.join("Documents")).ok();
    // All of them came in long ago, but for two that are kept for last.
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(30 * 24 * 3600);
    for path in fs::read_dir(&aside).expect("files").flatten().map(|entry| entry.path()) {
        if !path.ends_with("Notes") && !path.ends_with("beach (1).jpg") {
            let file = fs::File::options().write(true).open(&path).expect("a file");
            file.set_modified(long_ago).expect("a date");
        }
    }
    let request = Request { root: downloads.clone(), ..Request::default() };
    // What came in, and how many hours ago it was sorted.
    let days: [(i64, &[&str]); 4] = [
        (150, &["Lease agreement.docx", "Budget 2026.xlsx", "beach.jpg", "Rain sounds.mp3", "logo.sketch"]),
        (76, &["IMG_2041.HEIC", "IMG_2042.HEIC", "Demo day.mov", "photos-export.zip", "Sorta-0.8.0.dmg"]),
        (27, &["Invoice March.pdf", "Invoice April.pdf", "Screenshot 2026-12-02 at 09.14.png"]),
        (2, &["Screenshot 2026-12-09 at 17.40.png", "Reading list.md", "poster-draft.psd"]),
    ];
    for (hours, names) in days {
        for name in names {
            fs::rename(aside.join(name), downloads.join(name)).expect("a move");
        }
        let plan = app.sorta.plan_sort(&request, &Job::default()).expect("a plan");
        let record = app.sorta.apply(&plan, None, &Job::default()).expect("a sort");
        date_back(app, &record.id, hours);
    }
    // One thrown away, one filed somewhere else by hand, and two that are new.
    let sound = ["Music", "Audio", "Videos"].map(|folder| downloads.join(folder).join("Rain sounds.mp3"));
    sound.iter().for_each(|path| _ = fs::remove_file(path));
    fs::create_dir_all(downloads.join("Trip")).expect("a temporary folder");
    fs::rename(downloads.join("Images/IMG_2042.HEIC"), downloads.join("Trip/IMG_2042.HEIC")).expect("a move");
    for name in ["Notes", "beach (1).jpg"] {
        fs::rename(aside.join(name), downloads.join(name)).expect("a move");
    }
    app.preview();
    app.settle();
}

/// Looking back at the folder, at a moment counted from now.
fn look_back(app: &mut App, steps: usize) {
    past_days(app);
    app.back = Some(crate::back::Back::new(app.folder.path.clone(), 0));
    app.read_past();
    app.settle_past();
    // A snapshot has no layout before it is drawn.
    app.timeline_width = 664.0;
    app.size_the_past((712.0, 416.0));
    let back = app.back.as_mut().expect("the page");
    let (before, at) = (back.at, back.moments().saturating_sub(steps));
    back.at = at;
    back.arrange(before, None);
    let paths: Vec<_> = (0..back.items.len()).filter_map(|item| back.path_of(item).map(Path::to_path_buf)).collect();
    for path in paths {
        app.pictures.get(&path, &app.link);
    }
    draw_pictures(app);
}

fn back_now(app: &mut App) {
    look_back(app, 0);
}

fn back_some(app: &mut App) {
    look_back(app, 2);
}

fn back_all(app: &mut App) {
    look_back(app, 4);
}

/// A thousand files sorted at once, three of whose names were taken since, and a few that came later.
fn back_many(app: &mut App) {
    open(app);
    let folder = app.folder.path.with_file_name("Many");
    fs::create_dir_all(&folder).expect("a temporary folder");
    let kinds = ["pdf", "jpg", "docx", "mp3", "zip", "mov", "png", "txt"];
    let name = |i: usize| format!("Scan {i:04}.{}", kinds[i % kinds.len()]);
    for i in 0..1000 {
        fs::write(folder.join(name(i)), "").expect("a file");
    }
    give_usual_rules(app, &folder);
    let request = Request { root: folder.clone(), ..Request::default() };
    let plan = app.sorta.plan_sort(&request, &Job::default()).expect("a plan");
    app.sorta.apply(&plan, None, &Job::default()).expect("a sort");
    for i in [0, 1, 2] {
        fs::write(folder.join(name(i)), "another").expect("a file");
    }
    for i in 0..15 {
        fs::write(folder.join(format!("New {i}.pdf")), "").expect("a file");
    }
    app.open_folder(folder);
    app.settle();
    app.back = Some(crate::back::Back::new(app.folder.path.clone(), 0));
    app.read_past();
    app.settle_past();
    app.timeline_width = 664.0;
    app.size_the_past((712.0, 416.0));
    let back = app.back.as_mut().expect("the page");
    let before = back.at;
    back.at = 0;
    back.arrange(before, None);
}

/// The same with the whole list open.
fn back_many_list(app: &mut App) {
    back_many(app);
    app.see_all_of_the_past(true);
}

fn back_nothing(app: &mut App) {
    open(app);
    app.back = Some(crate::back::Back::new(app.folder.path.clone(), 0));
    app.read_past();
    app.settle_past();
}

/// Makes a change look as old as this many hours.
fn date_back(app: &App, id: &str, hours: i64) {
    let path = app.sorta.data_dir().join(format!("transactions/{id}.json"));
    let mut record: serde_json::Value = serde_json::from_slice(&fs::read(&path).expect("a record")).expect("a record");
    let then = jiff::Timestamp::now() - jiff::SignedDuration::from_hours(hours);
    record["created_at"] = then.to_string().into();
    fs::write(path, record.to_string()).expect("a record");
}

fn history_long(app: &mut App) {
    history_files(app);
    app.opened.clear();
    app.read_history();
}

fn history_find(app: &mut App) {
    history_files(app);
    app.finding = TextEdit::new("img");
    app.find_files();
    app.read_history();
}

fn history_nothing(app: &mut App) {
    history_files(app);
    app.finding = TextEdit::new("passport");
    app.find_files();
}

/// A day of watching Downloads, with one file put back.
pub fn watched() -> App {
    let mut app = demo();
    let downloads = app.settings.folders[0].path.clone();
    app.set_automatic(&downloads, true);
    let rules = "rules:\n  - {folder: Images, keywords: [.png, .heic]}\n  \
                 - {folder: Documents/Bills, keywords: [invoice], rename: '{name} paid'}\n  \
                 - {folder: Music, keywords: [.mp3]}";
    app.sorta.save_config(&app.settings.folders[0].path.join(".sorta/config"), rules).expect("rules");
    let request = Request { root: downloads, ..Request::default() };
    let plan = app.sorta.plan_sort(&request, &Job::default()).expect("a plan");
    let record = app.sorta.apply_arrivals(&plan, &Job::default()).expect("sorted files");
    app.undo_file(&record.id, "Music/Rain sounds.mp3");
    app.settle();
    let downloads = &app.settings.folders[0].path;
    fs::create_dir_all(downloads.join("Trip")).expect("a temporary folder");
    fs::rename(downloads.join("Images/IMG_2042.HEIC"), downloads.join("Trip/IMG_2042.HEIC")).expect("a move");
    fs::remove_file(downloads.join("Images/Screenshot 2026-12-02 at 09.14.png")).expect("a removal");
    app.read_history();
    app
}

/// Draw these with `--window today`.
fn today(app: &mut App) {
    *app = watched();
    rune::scene_window(tray::today((arrivals::WIDTH, arrivals::height(app)), None));
}

/// Many files were dropped on the icon, and then a few from another folder.
fn dropped(app: &mut App) {
    *app = demo();
    let work = app.settings.folders[0].path.with_file_name("Work");
    fs::create_dir_all(&work).expect("a temporary folder");
    let scans = (0..1000).map(|i| format!("Scan {i:04}.pdf")).collect::<Vec<_>>();
    let few = ["Contract.pdf", "Team photo.jpg", "notes.qqq"].map(str::to_owned);
    for names in [&scans[..], &few] {
        let paths: Vec<_> = names.iter().map(|name| work.join(name)).collect();
        paths.iter().for_each(|path| fs::write(path, "dropped").expect("a temporary file"));
        app.drop_files(paths);
        app.settle();
    }
    app.read_history();
    rune::scene_window(tray::today((arrivals::WIDTH, arrivals::height(app)), None));
}

/// A few files were dropped on the window.
fn dropped_on_window(app: &mut App) {
    *app = demo();
    let downloads = app.settings.folders[0].path.clone();
    app.open_folder(downloads.clone());
    app.settle();
    let work = downloads.with_file_name("Work");
    fs::create_dir_all(&work).expect("a temporary folder");
    let paths: Vec<_> = ["Contract.pdf", "Team photo.jpg", "notes.qqq"].iter().map(|name| work.join(name)).collect();
    paths.iter().for_each(|path| fs::write(path, "dropped").expect("a temporary file"));
    app.drop_on_window(paths);
    app.settle();
}

fn nothing_today(app: &mut App) {
    *app = demo();
    app.updates.status = Status::Ready("0.9.1".into());
    let downloads = app.settings.folders[0].path.clone();
    app.set_automatic(&downloads, true);
    rune::scene_window(tray::today((arrivals::WIDTH, arrivals::height(app)), None));
}

/// Folders that are watched, but one can't be read and the other is gone.
fn not_watching(app: &mut App) {
    *app = demo();
    let folders: Vec<_> = app.settings.folders.iter().map(|folder| folder.path.clone()).collect();
    for (path, trouble) in folders.iter().zip([Trouble::NotAllowed, Trouble::Missing]) {
        app.set_automatic(path, true);
        app.watching_went(path.clone(), Some(trouble));
    }
    app.open_folder(folders[0].clone());
    app.settle();
}

fn today_not_watching(app: &mut App) {
    today(app);
    let downloads = app.settings.folders[0].path.clone();
    app.watching_went(downloads, Some(Trouble::NotAllowed));
}

fn settings(app: &mut App) {
    *app = demo();
    app.page = Page::Settings;
}

/// The window that a Mac has for them. Draw it with `--window settings`.
fn settings_in_window(app: &mut App) {
    *app = demo();
    rune::scene_window(crate::settings_window::window());
}

fn settings_about(app: &mut App) {
    settings_in_window(app);
    app.settings_window.section = crate::settings_window::Section::About;
}

fn settings_look(app: &mut App) {
    settings_in_window(app);
    app.settings_window.section = crate::settings_window::Section::Appearance;
}

fn green(app: &mut App) {
    sort(app);
    app.settings.accent = Some("green".into());
}

fn setup_again(app: &mut App) {
    *app = demo();
    for name in ["Screenshots", "Papers", "Music", "Camera", "Scans", "Projects"] {
        let path = app.settings.folders[0].path.with_file_name(name);
        app.settings.folders.push(crate::settings::SavedFolder { path, ..Default::default() });
    }
    app.set_step(Step::Folder);
}

fn update_ready(app: &mut App) {
    settings(app);
    app.updates.status = Status::Ready("0.9.1".into());
}

fn updating(app: &mut App) {
    settings(app);
    app.updates.status = Status::Downloading("0.9.1".into(), Some(40));
}

type Scene = (&'static str, fn(&mut App));

/// Three folders, with a file that is in two of them.
pub fn three_folders(app: &mut App) {
    *app = demo();
    let home = app.home.clone();
    let documents = home.join("Documents");
    let photos = home.join("Photos");
    for folder in [&documents, &photos] {
        fs::create_dir_all(folder).expect("a temporary folder");
    }
    let downloads = app.settings.folders[0].path.clone();
    for name in ["Lease agreement.docx", "Invoice March.pdf"] {
        fs::copy(downloads.join(name), documents.join(name)).expect("a temporary file");
    }
    fs::write(documents.join("Tax return.pdf"), "tax").expect("a temporary file");
    fs::write(home.join("Desktop/Screenshot 2026-12-11 at 08.02.png"), "shot").expect("a temporary file");
    app.remember_folder(&documents);
    give_usual_rules(app, &documents);
    app.remember_folder(&photos);
}

fn all_folders(app: &mut App) {
    three_folders(app);
    app.open_all();
    app.settle();
    draw_pictures(app);
}

fn all_folders_open(app: &mut App) {
    all_folders(app);
    let group = app.all.parts[0].list.rows.iter().find_map(|row| match row {
        crate::rows::Row::Group { key, .. } => Some(key.clone()),
        _ => None,
    });
    app.toggle_part_group(0, &group.expect("a folder"));
}

fn all_folders_sorted(app: &mut App) {
    all_folders(app);
    app.apply_all();
    app.settle();
}

fn all_copies(app: &mut App) {
    all_folders(app);
    app.new_rule();
    app.add_ask(Ask::ExtraCopy);
    app.set_act(Act::Trash, true);
    wait_for_fresh(app);
    draw_pictures(app);
}

fn all_copies_kept(app: &mut App) {
    all_copies(app);
    app.keep_folder(Some(app.home.join("Documents")));
    wait_for_fresh(app);
}

fn all_search(app: &mut App) {
    all_folders(app);
    app.new_rule();
    app.rule.query = TextEdit::new("invoice");
    app.search_changed();
    wait_for_fresh(app);
    while app.rule.ideas.iter().any(|idea| idea.count.is_none() && idea.ask != Ask::Text) {
        std::thread::sleep(std::time::Duration::from_millis(2));
        app.receive();
    }
    draw_pictures(app);
}

/// Until the rule builder shows what the rule as it is now does.
fn wait_for_fresh(app: &mut App) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !app.rule.is_fresh && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(2));
        app.receive();
    }
}

fn all_history(app: &mut App) {
    all_folders_sorted(app);
    app.open_history();
    app.read_history();
    let key = app.entries.first().map(|entry| entry.key.clone()).expect("a change");
    app.toggle_entry(&key);
    app.read_history();
}

/// An opened change with one of its folders opened too.
fn history_folder(app: &mut App) {
    history_files(app);
    let group = app.history_lines.iter().find_map(|line| match line {
        Line::Folder(group) if group.name == "Documents" => Some(group.key.clone()),
        _ => None,
    });
    app.toggle_folder(&group.expect("a folder"));
    draw_pictures(app);
}

pub const ALL: &[Scene] = &[
    ("all", all_folders),
    ("all-open", all_folders_open),
    ("all-sorted", all_folders_sorted),
    ("all-copies", all_copies),
    ("all-copies-kept", all_copies_kept),
    ("all-search", all_search),
    ("all-history", all_history),
    ("setup", setup),
    ("setup-more", setup_more),
    ("setup-agents", setup_agents),
    ("setup-copied", setup_copied),
    ("setup-folder", setup_folder),
    ("setup-again", setup_again),
    ("new-folder", new_folder),
    ("new-folder-no-templates", new_folder_no_templates),
    ("no-rules", no_rules),
    ("picked", picked),
    ("lesson-pick", lesson_pick),
    ("lesson-move", lesson_move),
    ("lesson-undo", lesson_undo),
    ("lesson-keep", lesson_keep),
    ("lesson-arrived", lesson_arrived),
    ("lesson-rule", lesson_rule),
    ("lesson-done", lesson_done),
    ("updating", updating),
    ("welcome", welcome),
    ("sort", sort),
    ("folder-icon", folder_icon),
    ("dragging", dragging),
    ("file-menu", file_menu),
    ("look", look),
    ("moved", moved),
    ("sorting", sorting),
    ("joining", joining),
    ("renaming", renaming),
    ("all-sorted", all_sorted),
    ("many", many),
    ("some-stayed", some_stayed),
    ("arrived", arrived),
    ("missing", missing),
    ("trouble", trouble),
    ("project", project),
    ("duplicates", duplicates),
    ("set-aside", set_aside),
    ("no-copies", no_copies),
    ("copied-folder", copied_folder),
    ("rename", rename),
    ("rename-build", rename_build),
    ("rename-mistake", rename_mistake),
    ("rename-replace", rename_replace),
    ("rename-unchanged", rename_unchanged),
    ("rules", rules),
    ("rule-also", rule_also),
    ("rules-waiting", rules_waiting),
    ("never-touch", never_touch),
    ("rules-picker", rules_picker),
    ("results", results),
    ("templates", templates),
    ("template-open", template_open),
    ("template-naming", template_naming),
    ("changed-template", changed_template),
    ("conditions", conditions),
    ("rule-conditions", rule_conditions),
    ("new-rule", new_rule),
    ("rule-names", rule_names),
    ("empty-rule", empty_rule),
    ("rule-actions", rule_actions),
    ("rule-folders", rule_folders),
    ("rule-tags", rule_tags),
    ("rule-more", rule_more),
    ("rule-search", rule_search),
    ("jump", jump),
    ("jump-empty", jump_empty),
    ("jump-names", jump_names),
    ("jump-part", jump_part),
    ("rule-parts", rule_parts),
    ("rule-part", rule_part),
    ("jump-trash", jump_trash),
    ("jump-find", jump_find),
    ("jump-unknown", jump_unknown),
    ("jump-panel-empty", panel_empty),
    ("jump-panel", panel),
    ("rule-sentence", rule_sentence),
    ("rule-convert", rule_convert),
    ("rule-compress", rule_compress),
    ("rule-leave", rule_leave),
    ("rules-actions", rules_actions),
    ("rule-sentence-unsure", rule_sentence_unsure),
    ("switched-off", switched_off),
    ("back-now", back_now),
    ("back", back_some),
    ("back-all", back_all),
    ("back-many", back_many),
    ("back-many-list", back_many_list),
    ("back-nothing", back_nothing),
    ("history", history),
    ("history-empty", history_empty),
    ("history-files", history_files),
    ("history-folder", history_folder),
    ("history-long", history_long),
    ("history-rules", history_rules),
    ("history-find", history_find),
    ("history-nothing", history_nothing),
    ("today", today),
    ("dropped", dropped),
    ("dropped-on-window", dropped_on_window),
    ("nothing-today", nothing_today),
    ("not-watching", not_watching),
    ("today-not-watching", today_not_watching),
    ("settings", settings),
    ("settings-window", settings_in_window),
    ("settings-window-appearance", settings_look),
    ("settings-window-about", settings_about),
    ("green", green),
    ("update-ready", update_ready),
];
