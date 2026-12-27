//! Uses the app the way a person would: by finding things on screen and pressing them.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rune::TextEdit;
use rune::{Env, Key, KeyEvent, Mods, PhysicalInput, Runtime};

use crate::back;
use crate::history::{self, Line};
use crate::lesson::Task;
use crate::rename::{Kind, NameField};
use crate::scenes;
use crate::shortcuts::{self, Command};
use crate::show;
use crate::state::{App, Page, Step};
use crate::system::Trouble;
use crate::update::Status;
use crate::view::{arrivals, pages, view};
use sorta_words::Ask;

const FRAME: f64 = 1.0 / 60.0;

struct Ui {
    rt: Runtime<App>,
    downloads: PathBuf,
}

impl Ui {
    fn new() -> Self {
        Ui::with(scenes::demo())
    }

    fn with(app: App) -> Self {
        Ui::showing(app, view)
    }

    fn showing(app: App, view: fn(&App, &mut rune::Cx<App>) -> rune::El) -> Self {
        Ui::sized(app, view, (940.0, 1000.0))
    }

    fn sized(app: App, view: fn(&App, &mut rune::Cx<App>) -> rune::El, size: (f32, f32)) -> Self {
        let downloads = app.settings.folders[0].path.clone();
        let mut rt = Runtime::new(app, view, size, Env { system_dark: false, scale: 1.0 });
        rt.hooks.on_key_capture = Some(shortcuts::on_key);
        rt.frame(0.0);
        Ui { rt, downloads }
    }

    /// With Downloads open.
    fn open() -> Self {
        let mut ui = Ui::new();
        let key = format!("folder:{}", ui.downloads.display());
        ui.click(&key);
        ui
    }

    /// Lets work finish and draws the result.
    fn wait(&mut self) {
        // Presses are handled at the start of a frame.
        self.rt.frame(FRAME);
        self.rt.update(|app, _| app.settle());
        for _ in 0..30 {
            self.rt.frame(FRAME);
        }
    }

    fn sees(&self, key: &str) -> bool {
        self.rt.find(key).is_some()
    }

    /// The rules of the folder that was looked at last, as the menu opens them.
    fn open_rules(&mut self) {
        self.rt.update(|app, _| app.open_rules(None));
        self.wait();
    }

    fn click(&mut self, key: &str) {
        let (x, y) = self.rt.find(key).unwrap_or_else(|| panic!("{key} is not on screen"));
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
        self.wait();
    }

    /// Drags one thing onto another, and does something before letting go.
    fn drag(&mut self, from: &str, to: &str, before_drop: impl FnOnce(&mut Self)) {
        let (x, y) = self.rt.find(from).unwrap_or_else(|| panic!("{from} is not on screen"));
        let (to_x, to_y) = self.rt.find(to).unwrap_or_else(|| panic!("{to} is not on screen"));
        self.rt.pointer_down(x, y);
        for part in 1..=8 {
            let part = part as f32 / 8.0;
            self.rt.pointer_move(x + (to_x - x) * part, y + (to_y - y) * part);
            self.rt.frame(FRAME);
        }
        before_drop(self);
        self.rt.pointer_up(to_x, to_y);
        self.wait();
    }

    /// Where a file would go now.
    fn goes_to(&self, file: &str) -> Option<&str> {
        self.app().folder_of(file)
    }

    fn type_in(&mut self, key: &str, text: &str) {
        self.click(key);
        self.rt.key(KeyEvent { key: Key::Text(text.into()), mods: Mods::default() });
        self.wait();
    }

    /// Types into whatever has the focus.
    fn type_keys(&mut self, text: &str) {
        self.rt.key(KeyEvent { key: Key::Text(text.into()), mods: Mods::default() });
        self.wait();
    }

    fn press(&mut self, key: Key) {
        self.rt.key(KeyEvent { key, mods: Mods::default() });
        self.wait();
    }

    /// Presses a key with Command on a Mac, or Ctrl elsewhere.
    fn shortcut(&mut self, key: Key) {
        self.rt.key(KeyEvent { key, mods: Mods { cmd: true, ctrl: cfg!(not(target_os = "macos")), ..Mods::NONE } });
        self.wait();
    }

    /// Tabs to a control and presses Space, as someone without a pointer would.
    fn tab_to(&mut self, key: &str) {
        for _ in 0..80 {
            if self.rt.presented_focus_key() == Some(key) {
                let space = KeyEvent { key: Key::Text(" ".into()), mods: Mods::default() };
                self.rt.key(space.clone());
                self.rt.key_up(space);
                return self.wait();
            }
            self.press(Key::Tab);
        }
        panic!("Tab does not reach {key}");
    }

    /// Shows the history as it is now.
    fn history(&mut self) {
        self.rt.update(|app, _| {
            app.page = Page::History;
            app.read_history();
        });
        self.wait();
    }

    fn wait_for(&mut self, key: &str) {
        let start = std::time::Instant::now();
        while !self.sees(key) {
            assert!(start.elapsed().as_secs() < 10, "{key} never came");
            std::thread::sleep(std::time::Duration::from_millis(10));
            self.wait();
        }
    }

    /// Waits until the rule editor shows that these files fit, by the names they get.
    fn wait_for_files(&mut self, names: &[&str]) {
        let start = std::time::Instant::now();
        let shown = |ui: &Ui| -> Vec<String> {
            let hits = ui.app().rule.preview.iter().flat_map(|preview| &preview.hits);
            hits.map(|hit| crate::rows::file_name(hit.to.as_ref().unwrap_or(&hit.file)).to_owned()).collect()
        };
        // The files of the rule before the last change are still there while it looks.
        while shown(self) != names || !self.app().rule.is_fresh {
            assert!(start.elapsed().as_secs() < 10, "{:?} instead of {names:?}", shown(self));
            std::thread::sleep(std::time::Duration::from_millis(10));
            self.wait();
        }
    }

    /// Opens the search of a folder with a rule in it, and waits for what it finds.
    fn start(&mut self, rule: fn(&mut App)) {
        self.rt.update(move |app, _| rule(app));
        self.look();
    }

    /// Waits until the files next to the rule are those of the rule as it is now.
    fn look(&mut self) {
        let start = Instant::now();
        self.wait();
        // With a mistake in it, there is nothing to look for.
        while !self.app().rule.is_fresh && self.app().rule.rule(false).is_ok() {
            assert!(start.elapsed().as_secs() < 10, "it never looked");
            std::thread::sleep(Duration::from_millis(10));
            self.wait();
        }
    }

    /// Adds an action from the menu. A way of renaming is picked on the line that the menu adds.
    fn act(&mut self, key: &str) {
        use crate::builder::Act;
        self.click("add-act-trigger");
        if !Act::NAMING.iter().any(|way| way.key() == key) {
            return self.click(&format!("add-{key}"));
        }
        let added = Act::NAMING.into_iter().find(|way| !self.app().rule.has(*way)).expect("a way").key();
        self.click("add-rename");
        if added != key {
            self.click(&format!("way-{added}-trigger"));
            self.click(&format!("way-{added}-option-{key}"));
        }
    }

    /// Adds a condition from the menu, and fills it in.
    fn ask(&mut self, field: &str, text: &str) {
        self.click("add-condition-trigger");
        self.click(&format!("ask-{field}"));
        self.type_keys(text);
    }

    /// Says something else about the last condition.
    fn compare(&mut self, words: &str) {
        let key = self.app().rule.lines.last().unwrap().key.clone();
        self.click(&format!("how-{key}-trigger"));
        self.click(&format!("how-{key}-option-{words}"));
    }

    fn app(&self) -> &App {
        &self.rt.state
    }

    fn app_mut(&mut self) -> &mut App {
        &mut self.rt.state
    }

    fn has(&self, rel: &str) -> bool {
        self.downloads.join(rel).exists()
    }
}

#[test]
fn nothing_is_read_before_a_folder_is_chosen() {
    let ui = Ui::new();
    assert_eq!(ui.app().page, Page::Welcome);
    assert!(ui.app().folder.plan.is_none() && ui.sees("choose-folder"));
}

#[test]
fn the_first_launch_hands_out_the_prompt_and_opens_a_folder() {
    let mut ui = Ui::with(scenes::first_launch());
    assert!(ui.sees("setup-next") && !ui.sees("settings"));
    ui.click("setup-skip");
    assert_eq!(ui.app().page, Page::Setup(Step::Agents));
    let home = ui.downloads.parent().unwrap().to_path_buf();
    ui.click("copy-prompt");
    assert!(ui.sees("skill-note"));
    assert!(!home.join(".claude/skills").exists() && !home.join(".agents").exists(), "the agent adds it, not Sorta");
    ui.click("setup-next");
    ui.click("setup-folder:0");
    assert_eq!((ui.app().page, &ui.app().folder.path), (Page::Folder, &ui.downloads));
    assert!(ui.sees("pick:0") && ui.sees("pick-empty") && !ui.sees("apply"), "it asks first");
    ui.click("pick:0");
    assert!(ui.has("beach.jpg") && ui.sees("apply"), "it only shows what would change");
    ui.click("other:1");
    assert!(ui.has("beach.jpg") && ui.sees("apply") && ui.sees("other:0"), "the other way, still nothing moved");

    let again = App::new(ui.app().sorta.clone(), None);
    assert_eq!(again.page, Page::Welcome);
}

#[test]
fn a_skill_that_is_on_the_computer_can_be_removed() {
    let mut ui = Ui::with(scenes::first_launch());
    ui.click("setup-skip");
    ui.click("setup-skip");
    ui.click("setup-skip");
    let skill = ui.downloads.with_file_name(".claude").join("skills/sorta");
    ui.click("settings");
    assert!(ui.sees("copy-prompt") && !ui.sees("remove-skill"));
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "the skill").unwrap();
    ui.click("settings");
    ui.click("remove-skill");
    assert!(!skill.exists() && !ui.sees("remove-skill"));
}

#[test]
fn the_first_run_can_be_done_with_the_keyboard() {
    let mut ui = Ui::with(scenes::first_launch());
    ui.tab_to("setup-skip");
    ui.tab_to("copy-prompt");
    ui.tab_to("setup-next");
    ui.tab_to("setup-folder:0");
    assert_eq!((ui.app().page, &ui.app().folder.path), (Page::Folder, &ui.downloads));
    ui.tab_to("pick:0");
    assert!(ui.sees("apply"), "a way of sorting was chosen");
}

#[test]
fn the_setup_can_be_run_again_and_changes_nothing() {
    let mut ui = Ui::new();
    let saved = |ui: &Ui| serde_json::to_string(&ui.app().settings).unwrap();
    let before = saved(&ui);
    ui.click("settings");
    ui.click("setup-again");
    assert_eq!(ui.app().page, Page::Setup(Step::Hello));
    ui.click("setup-skip");
    assert_eq!(ui.app().page, Page::Settings, "back where it started");

    ui.click("setup-again");
    ui.click("setup-next");
    ui.click("lesson-end");
    ui.click("setup-next");
    ui.click("setup-skip");
    ui.click("setup-skip");
    assert_eq!((ui.app().page, saved(&ui)), (Page::Settings, before));

    // Closing the app halfway doesn't bring the setup back.
    ui.click("setup-again");
    assert_eq!(App::new(ui.app().sorta.clone(), None).page, Page::Welcome);
    ui.click("setup-next");
    ui.click("lesson-end");
    ui.click("setup-next");
    ui.click("setup-skip");
    ui.click("setup-folder:0");
    assert_eq!((ui.app().page, &ui.app().folder.path), (Page::Folder, &ui.downloads));
}

#[test]
fn someone_practices_on_made_up_files_and_their_own_are_left_alone() {
    let mut app = scenes::first_launch();
    // As installed: Sorta's own folder is `.sorta`, which otherwise can't be opened.
    let home = app.sorta.data_dir().parent().unwrap().to_owned();
    app.sorta = sorta_core::Sorta::new(home.join(".sorta"));
    let mut ui = Ui::with(app);
    let data = ui.app().sorta.data_dir().to_path_buf();
    let folders = ui.app().settings.folders.clone();
    ui.click("setup-next");
    let practice = ui.app().folder.path.clone();
    assert!(practice.ends_with("practice/Practice") && !ui.sees("settings") && !ui.sees("apply"));

    ui.click("pick:0");
    ui.click("apply");
    assert!(practice.join("Documents/Invoice March.pdf").exists());
    ui.click("lesson-undo");
    assert!(practice.join("Invoice March.pdf").exists() && !practice.join("Documents").exists());
    ui.click("lesson-keep");
    ui.app_mut().deliver();
    ui.wait();
    assert!(practice.join("Documents/Invoice May.pdf").exists(), "the new file is sorted by itself");
    assert!(practice.join("Invoice March.pdf").exists(), "those that were there stay");
    ui.click("lesson-next");
    ui.click("lesson-rule");
    ui.app_mut().rule.add(Ask::Name, "invoice");
    ui.app_mut().rule.folder = TextEdit::new("Invoices");
    ui.app_mut().save_rule();
    ui.wait();
    assert_eq!(ui.app().lesson.as_ref().map(|lesson| lesson.task), Some(Task::Done));

    ui.click("lesson-end");
    assert_eq!(ui.app().page, Page::Setup(Step::More));
    ui.click("setup-next");
    assert_eq!(ui.app().page, Page::Setup(Step::Agents));
    assert_eq!((ui.app().sorta.data_dir(), &ui.app().settings.folders), (data.as_path(), &folders));
    assert!(ui.has("beach.jpg") && !ui.has(".sorta"), "the real folder is as it was");
    assert!(ui.app().sorta.look_back(10, &Default::default()).unwrap().is_empty(), "and so is the history");

    // A second try starts with new files and no rules.
    ui.app_mut().start_lesson();
    ui.wait();
    assert!(ui.sees("pick:0") && practice.join("Invoice March.pdf").exists());

    // The other way to sort works there too.
    ui.click("pick:1");
    ui.click("apply");
    assert!(!practice.join("Invoice March.pdf").exists() && ui.app().notice.is_none());
    ui.click("lesson-undo");
    assert!(practice.join("Invoice March.pdf").exists());
}

#[test]
fn practicing_can_be_left_at_any_time() {
    let mut ui = Ui::with(scenes::first_launch());
    ui.click("setup-next");
    ui.click("lesson-end");
    assert!(ui.app().lesson.is_none() && ui.app().settings.setup_due);
    assert_eq!(ui.app().page, Page::Setup(Step::More));

    // Opening a real folder ends it too.
    ui.app_mut().start_lesson();
    let downloads = ui.downloads.clone();
    ui.app_mut().open_folder(downloads.clone());
    ui.wait();
    assert!(ui.app().lesson.is_none());
    assert_eq!((ui.app().page, &ui.app().folder.path), (Page::Folder, &downloads));
}

#[test]
fn a_folder_that_starts_empty_is_not_asked_about_again() {
    let mut ui = Ui::with(scenes::first_launch());
    let downloads = ui.downloads.clone();
    ui.app_mut().open_folder(downloads.clone());
    ui.wait();
    ui.click("pick-empty");
    assert!(!ui.sees("pick:0") && !ui.sees("apply"));
    ui.app_mut().preview();
    ui.wait();
    assert!(!ui.sees("pick:0"));
}

#[test]
fn without_templates_a_folder_is_not_asked_about_and_offers_a_rule() {
    let mut ui = Ui::with(scenes::first_launch());
    ui.app().sorta.save_templates(&[]).unwrap();
    let downloads = ui.downloads.clone();
    ui.app_mut().open_folder(downloads.clone());
    ui.wait();
    assert!(ui.sees("no-rules") && !ui.sees("question"));
    ui.click("pick-empty");
    assert!(!ui.sees("no-rules") && !ui.sees("picked"), "the files are listed, and there is nothing else to try");
    for file in std::fs::read_dir(&downloads).unwrap().map(|file| file.unwrap().path()).filter(|path| path.is_file()) {
        std::fs::remove_file(file).unwrap();
    }
    ui.app_mut().preview();
    ui.wait();
    assert!(ui.sees("no-rules") && !ui.sees("toy") && !ui.sees("pick-empty"), "no rules is not all sorted");
    ui.click("first-rule");
    assert!(ui.sees("rule-search"));
}

#[test]
fn a_new_folder_without_templates_goes_straight_to_a_rule() {
    let mut ui = Ui::with(scenes::first_launch());
    ui.app().sorta.save_templates(&[]).unwrap();
    let downloads = ui.downloads.clone();
    ui.app_mut().open_folder(downloads);
    ui.wait();
    ui.click("first-rule");
    assert!(ui.sees("rule-search") && !ui.app().folder.asks);
    assert!(ui.app().rules.document.as_ref().unwrap().config.rules.is_empty(), "no built-in rules come along");
}

#[test]
fn the_cross_empties_a_search() {
    let mut ui = Ui::open();
    ui.click("find-files");
    ui.type_keys("d");
    assert!(!ui.app().rule.ideas.is_empty());
    ui.click("action");
    assert!(ui.app().rule.query.text.is_empty() && ui.app().rule.ideas.is_empty());
    ui.type_keys("beach");
    assert_eq!(ui.app().rule.query.text, "beach", "the box keeps the focus");
    ui.click("remove-act:move");
    assert!(!ui.sees("act:move"));

    let mut ui = Ui::open();
    ui.click("apply");
    ui.history();
    ui.type_in("find-file", "beach");
    ui.click("action");
    assert!(ui.app().finding.text.is_empty());
    ui.type_keys("img");
    assert_eq!(ui.app().finding.text, "img");
}

#[test]
fn a_long_message_wraps_and_leaves_room_to_close_it() {
    let mut ui = Ui::open();
    let words = "Couldn't open the folder picker: no XDG desktop portal FileChooser is available".repeat(2);
    ui.rt.update(|app, _| app.notice = Some(words.clone()));
    ui.wait();
    let tree = ui.rt.accessibility_tree();
    let close = tree.nodes.iter().find(|(_, node)| node.author_id() == Some("close-message"));
    let close = close.unwrap().1.bounds().unwrap();
    let said = tree.nodes.iter().filter(|(_, node)| node.value().or(node.label()) == Some(&words));
    let right = said.filter_map(|(_, node)| node.bounds()).map(|bounds| bounds.x1).fold(0.0, f64::max);
    assert!(right > 0.0 && right <= close.x0, "the words end at {right}, the cross starts at {}", close.x0);
}

#[test]
fn a_folder_is_sorted_and_put_back() {
    let mut ui = Ui::open();
    assert!(ui.has("beach.jpg"), "a preview moved something");
    ui.click("open:to:Documents");
    ui.click("check:to:Music");
    ui.click("apply");
    assert!(ui.has("Images/beach.jpg") && ui.has("Documents/Invoice March.pdf"));
    assert!(ui.has("Rain sounds.mp3"), "its group was unchecked");
    assert_eq!(std::fs::read_to_string(ui.downloads.join("Documents/Reading list.md")).unwrap(), "an older one");
    assert!(ui.has("Documents/Reading list 2.md") && !ui.has("Reading list.md"), "its name was taken");

    ui.click("undo");
    assert!(ui.has("beach.jpg") && !ui.has("Images"));
    assert!(ui.app().folder.error.is_none());
}

#[test]
fn a_result_says_what_stayed_and_what_was_unticked_stays_unticked() {
    let mut ui = Ui::new();
    ui.rt.update(|app, _| scenes::ALL.iter().find(|scene| scene.0 == "some-stayed").unwrap().1(app));
    ui.downloads = ui.app().folder.path.clone();
    ui.wait();
    let said = ui.app().folder.finished.as_ref().unwrap().sentence();
    assert_eq!(said, "Moved 15 files to 6 folders. Budget 2026.xlsx stayed: it changed after the preview.");
    assert!(ui.sees("done") && ui.sees("stayed") && ui.has("beach.jpg"));
    // What stayed for no reason of the user's is ticked, to try again.
    let app = ui.app();
    let ticked = |op: &&sorta_core::Operation| !app.folder.unchecked.contains(&op.id);
    let ticked = app.folder.plan.iter().flat_map(|plan| &plan.operations).filter(ticked);
    assert_eq!(ticked.map(|op| op.source.as_str()).collect::<Vec<_>>(), ["Budget 2026.xlsx"]);
    ui.click("apply");
    assert!(ui.has("Documents/Budget 2026.xlsx") && ui.has("beach.jpg"));
    assert!(ui.sees("undo") && !ui.sees("apply"), "nothing ticked is left");
}

#[test]
fn news_does_not_take_away_a_fresh_undo() {
    let mut ui = Ui::open();
    ui.click("apply");
    let mine = ui.app().folder.finished.as_ref().unwrap().undo.clone();
    let mut record = ui.app().sorta.records(None).unwrap().remove(0);
    record.id = "news".into();
    ui.rt.update(|app, _| app.arrived(record));
    ui.wait();
    assert_eq!(ui.app().folder.finished.as_ref().unwrap().undo, mine);
}

#[cfg(unix)]
#[test]
fn a_folder_that_may_not_be_read_is_said_in_plain_words() {
    use std::os::unix::fs::PermissionsExt;
    let mut ui = Ui::new();
    let locked = ui.downloads.with_file_name("Locked");
    std::fs::create_dir(&locked).unwrap();
    let may = |mode| std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(mode)).unwrap();
    may(0);
    // Root may read it all the same.
    if std::fs::read_dir(&locked).is_ok() {
        return;
    }
    let folder = locked.clone();
    ui.rt.update(move |app, _| app.open_folder(folder));
    ui.wait();
    let said = ui.app().folder.unreadable().map(str::to_owned);
    may(0o755);
    let expected =
        if cfg!(target_os = "macos") { "Privacy & Security, Files & Folders" } else { "your account may open" };
    assert!(said.as_deref().is_some_and(|said| said.contains(expected)), "{said:?}");
}

#[cfg(unix)]
#[test]
fn a_folder_opened_through_a_link_can_be_undone() {
    let mut ui = Ui::new();
    let link = ui.downloads.with_file_name("Link");
    std::os::unix::fs::symlink(&ui.downloads, &link).unwrap();
    ui.rt.update(move |app, _| app.open_folder(link));
    ui.wait();
    ui.click("apply");
    assert!(!ui.has("beach.jpg"));
    ui.click("undo");
    assert!(ui.has("beach.jpg"));
}

#[test]
fn history_undoes_an_older_change() {
    let mut ui = Ui::open();
    ui.click("apply");
    ui.click("history");
    ui.wait();
    ui.rt.update(|app, _| app.read_history());
    ui.wait();
    let id = ui.app().history.as_ref().unwrap()[0].record.id.clone();
    ui.click(&format!("undo:{id}"));
    assert!(ui.has("beach.jpg"));
}

#[test]
fn history_shows_the_files_of_a_change_and_undoes_one() {
    let mut ui = Ui::open();
    ui.click("apply");
    ui.click("history");
    ui.rt.update(|app, _| app.read_history());
    ui.wait();
    let id = ui.app().history.as_ref().unwrap()[0].record.id.clone();
    let key = |what: &str, file: &str| format!("{what}:{id}:{file}");
    let (photo, film) = ("Images/IMG_2041.HEIC", "Images/IMG_2042.HEIC");
    assert!(!ui.sees(&key("undo", photo)));

    std::fs::remove_file(ui.downloads.join(film)).unwrap();
    ui.click(&format!("open:{id}"));
    ui.rt.update(|app, _| app.read_history());
    ui.wait();
    let folder = format!("in:{id}::Images");
    assert!(ui.sees(&folder) && !ui.sees(&key("undo", photo)), "folders start closed");
    ui.click(&folder);
    assert!(ui.sees(&key("undo", photo)) && ui.sees(&key("show", photo)));
    assert!(!ui.sees(&key("undo", film)) && !ui.sees(&key("show", film)), "it was deleted");

    ui.click(&key("undo", photo));
    ui.rt.update(|app, _| app.read_history());
    ui.wait();
    assert!(ui.has("IMG_2041.HEIC") && ui.has("Images/beach.jpg"), "only that one goes back");
    assert!(!ui.sees(&key("undo", photo)) && ui.sees(&key("sort-again", photo)));
    assert!(ui.sees(&format!("undo:{id}")), "the others can still be undone");

    ui.click(&format!("open:{id}"));
    assert!(!ui.sees(&key("undo", "Images/beach.jpg")));
}

#[test]
fn history_names_the_rule_that_moved_a_file_and_opens_it() {
    let mut ui = Ui::open();
    ui.click("apply");
    ui.history();
    let record = ui.app().history.as_ref().unwrap()[0].record.clone();
    let photo = record.operations.iter().find(|op| op.destination == "Images/beach.jpg").unwrap().clone();
    let rule = sorta_core::rule_behind(&record.rules, &record.operations, &photo).unwrap();
    ui.click(&format!("open:{}", record.id));
    ui.rt.update(|app, _| app.read_history());
    ui.wait();
    let heading = ui.app().history_lines.iter().find_map(|line| match line {
        Line::Folder(group) if group.name == "Images" => Some(group.clone()),
        _ => None,
    });
    let heading = heading.unwrap();
    let (change, file) = heading.rule.expect("one rule moved all of them");
    let named = &ui.app().history.as_ref().unwrap()[change].record.operations[file].destination;
    ui.click(&format!("rule:{}:{named}", record.id));

    assert!(ui.app().page == Page::Rules && ui.app().is_building());
    let index = ui.app().rule.index.expect("an existing rule, not a new one");
    assert!(ui.app().rules.document.as_ref().unwrap().config.rules[index].same_as(&rule));

    // The rule sends files elsewhere now, and is still found.
    let rules = ui.app().rules.document.as_ref().unwrap().config.rules.clone();
    let mut moved = rules.clone();
    moved[index].folder = "Pictures".into();
    assert_eq!(history::rule_now(&moved, &rule), Some(index));
    moved.remove(index);
    assert_eq!(history::rule_now(&moved, &rule), None);
}

#[test]
fn history_puts_files_back_with_what_belongs_to_them() {
    let mut ui = Ui::new();
    std::fs::write(ui.downloads.join("IMG_2041.MOV"), "the film of a live photo").unwrap();
    ui.click(&format!("folder:{}", ui.downloads.display()));
    ui.click("apply");
    ui.click("history");
    ui.rt.update(|app, _| app.read_history());
    ui.wait();
    let id = ui.app().history.as_ref().unwrap()[0].record.id.clone();
    ui.click(&format!("open:{id}"));
    ui.rt.update(|app, _| app.read_history());
    ui.wait();
    ui.click(&format!("in:{id}::Images"));
    ui.click(&format!("undo:{id}:Images/IMG_2041.MOV"));
    assert!(ui.has("IMG_2041.MOV") && ui.has("IMG_2041.HEIC") && !ui.has("IMG_2042.HEIC"));
}

#[test]
fn a_change_with_thousands_of_files_opens_at_once() {
    let mut ui = Ui::new();
    let folder = ui.downloads.with_file_name("Many");
    std::fs::create_dir(&folder).unwrap();
    for i in 0..3000 {
        std::fs::write(folder.join(format!("Scan {i:04}.pdf")), "").unwrap();
    }
    scenes::give_usual_rules(ui.app(), &folder);
    ui.rt.update(move |app, _| app.open_folder(folder));
    ui.wait();
    ui.click("apply");
    ui.click("history");
    ui.rt.update(|app, _| app.read_history());
    ui.wait();
    let id = ui.app().history.as_ref().unwrap()[0].record.id.clone();
    ui.click(&format!("open:{id}"));
    ui.rt.update(|app, _| app.read_history());
    ui.wait();
    assert_eq!(ui.app().history_lines.len(), 3002);
    assert!(ui.sees(&format!("undo:{id}:Documents/Scan 0000.pdf")));
    assert!(!ui.sees(&format!("undo:{id}:Documents/Scan 2999.pdf")), "only what is on screen is drawn");
}

#[test]
fn todays_files_are_put_back_one_by_one() {
    let mut ui = Ui::showing(scenes::watched(), arrivals::view);
    let id = ui.app().arrivals()[0].record.id.clone();
    let undo = |file: &str| format!("undo:{id}:{file}");
    let bill = undo("Documents/Bills/Invoice March paid.pdf");
    assert!(ui.has("Rain sounds.mp3") && !ui.sees(&undo("Music/Rain sounds.mp3")), "it was put back before");
    ui.click(&bill);
    ui.rt.update(|app, _| app.read_history());
    ui.wait();
    assert!(ui.has("Invoice March.pdf") && ui.has("Documents/Bills/Invoice April paid.pdf"));
    assert!(!ui.sees(&bill) && ui.sees(&undo("Documents/Bills/Invoice April paid.pdf")));

    std::fs::remove_file(ui.downloads.join("Documents/Bills/Invoice April paid.pdf")).unwrap();
    ui.click(&undo("Documents/Bills/Invoice April paid.pdf"));
    assert!(ui.sees("arrivals-note"), "it says that the file is gone");
}

#[test]
fn files_the_user_moved_or_put_back_are_sorted_again() {
    let mut ui = Ui::showing(scenes::watched(), arrivals::view);
    let id = ui.app().arrivals()[0].record.id.clone();
    let key = |what: &str, file: &str| format!("{what}:{id}:{file}");
    let (trip, song) = ("Images/IMG_2042.HEIC", "Music/Rain sounds.mp3");
    let gone = "Images/Screenshot 2026-12-02 at 09.14.png";
    for file in [trip, song] {
        assert!(!ui.sees(&key("undo", file)) && ui.sees(&key("sort-again", file)), "{file}");
    }
    assert!(!ui.sees(&key("undo", gone)) && !ui.sees(&key("sort-again", gone)), "nobody knows where it is");
    assert!(!ui.sees(&key("show", gone)) && ui.sees(&key("show", trip)));

    let count = ui.app().arrivals().len();
    for file in [trip, song] {
        ui.click(&key("sort-again", file));
        ui.rt.update(|app, _| app.read_history());
        ui.wait();
        assert!(ui.has(file) && !ui.sees(&key("sort-again", file)));
    }
    assert_eq!(ui.app().arrivals().len(), count, "each file is listed once");
    let again = ui.app().arrivals()[0].record.id.clone();
    ui.click(&format!("undo:{again}:{song}"));
    assert!(ui.has("Rain sounds.mp3"));
}

#[test]
fn history_sorts_a_change_again() {
    let mut ui = Ui::open();
    ui.click("apply");
    ui.click("undo");
    ui.history();
    let id = ui.app().entries[0].key.clone();
    assert_eq!(ui.app().entries.len(), 1, "the undo is no line of its own");
    assert!(ui.has("beach.jpg") && !ui.sees(&format!("undo:{id}")));
    ui.click(&format!("sort-again:{id}"));
    assert!(ui.has("Images/beach.jpg"));
    ui.history();
    let entries: Vec<_> = ui.app().entries.iter().map(|entry| entry.key.clone()).collect();
    assert!(entries.len() == 1 && entries[0] != id, "the newer change has the files of the old one");
    assert!(ui.sees(&format!("undo:{}", entries[0])));
}

#[test]
fn history_puts_a_day_of_new_files_on_one_line() {
    let mut ui = Ui::new();
    ui.rt.update(|app, _| scenes::history_files(app));
    ui.downloads = ui.app().settings.folders[0].path.clone();
    ui.history();
    let past = ui.app().history.as_ref().unwrap();
    let days: Vec<_> = ui.app().entries.iter().filter(|entry| entry.key.starts_with("new:")).cloned().collect();
    assert!((3..=6).contains(&days.len()) && past.len() > 30);
    let day = days.into_iter().find(|day| day.changes.len() > 1).unwrap();
    let files: Vec<_> = day.changes.iter().map(|c| past[*c].record.operations[0].clone()).collect();
    assert!(day.title(past).starts_with(&format!("Sorted {} new files into ", files.len())));
    let whole = ui.app().entries[0].clone();
    assert_eq!(whole.state(past).unwrap(), "1 put back");

    // One line, but every file can still go back alone.
    ui.click(&format!("open:{}", whole.key));
    ui.click(&format!("open:{}", day.key));
    let first = ui.app().history.as_ref().unwrap()[day.changes[0]].record.id.clone();
    ui.rt.update({
        let file = files[0].destination.clone();
        move |app, _| app.undo_file(&first, &file)
    });
    ui.wait();
    ui.history();
    assert!(ui.has(&files[0].source) && !ui.has(&files[1].source));
    ui.click(&format!("undo:{}", day.key));
    assert!(files.iter().all(|op| ui.has(&op.source)));
    ui.history();
    let entry = ui.app().entries.iter().find(|entry| entry.key == day.key).unwrap();
    assert_eq!(entry.state(ui.app().history.as_ref().unwrap()).unwrap(), "Undone");
}

#[test]
fn history_finds_a_file_and_says_where_it_is() {
    let mut ui = Ui::new();
    ui.rt.update(|app, _| scenes::history_files(app));
    ui.downloads = ui.app().settings.folders[0].path.clone();
    ui.history();
    ui.type_in("find-file", "2042 img");
    ui.history();
    let found = |ui: &Ui| {
        let past = ui.app().history.as_ref().unwrap();
        let found = ui.app().history_lines.iter().filter_map(|line| match line {
            Line::Found((change, file)) => Some(history::now(&past[*change], *file)),
            _ => None,
        });
        found.map(|(name, place)| format!("{name}: {place}")).collect::<Vec<_>>()
    };
    assert_eq!(found(&ui), ["IMG_2042.HEIC: You moved this to Downloads/Trip"]);

    // Sorted again, it is found once, where it is now.
    let id = ui.app().entries[0].key.clone();
    ui.click(&format!("sort-again:{id}:Images/IMG_2042.HEIC"));
    ui.history();
    assert_eq!(found(&ui), ["IMG_2042.HEIC: In Downloads/Images"]);

    ui.press(Key::Escape);
    assert!(ui.app().finding.text.is_empty() && ui.sees(&format!("open:{id}")));
    ui.click("settings");
    ui.shortcut(Key::Text("f".into()));
    ui.type_keys("passport");
    assert!(ui.sees("nothing-found"));
}

#[test]
fn folders_are_watched_from_their_page_and_all_of_them_from_the_menu_bar() {
    let watched = |ui: &Ui| ui.app().settings.watched();
    let mut bar = Ui::showing(scenes::demo(), arrivals::view);
    bar.click("watch");
    assert!(watched(&bar).is_empty(), "there is nothing to turn on yet");
    assert!(!bar.sees("quit"), "it is in the menu");
    bar.click("more");
    assert!(bar.sees("quit"));
    bar.press(Key::Escape);

    let mut ui = Ui::open();
    let downloads = ui.downloads.clone();
    ui.click("automatic");
    assert_eq!(watched(&ui), [downloads]);
    ui.click("automatic");
    assert!(watched(&ui).is_empty());

    let first = bar.app().settings.folders[0].path.clone();
    let on = first.clone();
    bar.rt.update(move |app, _| app.set_automatic(&on, true));
    bar.wait();
    // The folder is remembered, and turning it on again also ends the pause.
    bar.click("watch");
    assert!(watched(&bar).is_empty());
    bar.click("watch");
    assert_eq!(watched(&bar), [first]);
}

#[test]
fn it_says_when_watching_does_not_work() {
    let mut ui = Ui::open();
    let downloads = ui.downloads.clone();
    ui.click("automatic");
    assert!(!ui.sees("not-watching"));
    ui.rt.update(|app, _| app.watching_went(downloads.clone(), Some(Trouble::NotAllowed)));
    ui.wait();
    assert!(ui.sees("not-watching") && ui.sees("watch-again"));
    assert_eq!(ui.sees("privacy-settings"), cfg!(target_os = "macos"));
    ui.click("watch-again");
    ui.rt.update(|app, _| app.watching_went(downloads.clone(), None));
    ui.wait();
    assert!(!ui.sees("not-watching"));

    // Nothing is wrong with a folder that isn't watched.
    ui.click("automatic");
    ui.rt.update(|app, _| app.watching_went(downloads.clone(), Some(Trouble::Missing)));
    ui.wait();
    assert!(!ui.sees("not-watching"));
}

/// With the real threads and the system's own news.
#[test]
fn watching_carries_on_when_a_folder_comes_back() {
    let mut app = scenes::demo();
    let folder = app.settings.folders[0].path.clone();
    let away = folder.with_file_name("away");
    let wait = |app: &mut App, what: &str, done: &dyn Fn(&App) -> bool| {
        let start = Instant::now();
        while !done(app) {
            assert!(start.elapsed().as_secs() < 40, "{what} never happened");
            std::thread::sleep(Duration::from_millis(20));
            app.receive();
        }
    };
    app.watched.start(app.sorta.clone(), app.link.clone());
    app.set_automatic(&folder, true);
    wait(&mut app, "watching", &|app| {
        app.sorta.data_dir().join("watched").read_dir().is_ok_and(|dir| dir.count() == 1)
    });

    std::fs::write(folder.join("new.pdf"), "new").unwrap();
    wait(&mut app, "sorting", &|_| folder.join("Documents/new.pdf").exists());
    std::fs::rename(&folder, &away).unwrap();
    wait(&mut app, "noticing", &|app| app.troubles.get(&folder) == Some(&Trouble::Missing));
    std::fs::rename(&away, &folder).unwrap();
    wait(&mut app, "carrying on", &|app| app.troubles.is_empty());
    std::fs::write(folder.join("newer.pdf"), "newer").unwrap();
    wait(&mut app, "sorting again", &|_| folder.join("Documents/newer.pdf").exists());

    app.set_automatic(&folder, false);
    std::fs::write(folder.join("later.pdf"), "later").unwrap();
    std::thread::sleep(Duration::from_secs(2));
    assert!(folder.join("later.pdf").exists());
}

#[test]
fn files_the_user_sorted_did_not_arrive() {
    let mut ui = Ui::open();
    ui.click("apply");
    ui.rt.update(|app, _| app.read_history());
    assert!(ui.app().history.as_ref().is_some_and(|records| !records.is_empty()));
    assert!(ui.app().arrivals().is_empty());
}

/// With files outside of Downloads, and the window at the icon.
fn with_dropped(names: &[&str]) -> (Ui, Vec<PathBuf>) {
    let mut ui = Ui::showing(scenes::demo(), arrivals::view);
    let home = ui.downloads.parent().unwrap().to_path_buf();
    let paths: Vec<PathBuf> = names.iter().map(|name| home.join(name)).collect();
    for path in &paths {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        if !path.exists() {
            std::fs::write(path, "dropped").unwrap();
        }
    }
    let dropped = paths.clone();
    ui.rt.update(|app, _| app.drop_files(dropped));
    ui.wait();
    ui.rt.update(|app, _| app.read_history());
    ui.wait();
    (ui, paths)
}

#[test]
fn dropped_files_are_sorted_listed_and_put_back() {
    let (mut ui, paths) = with_dropped(&["Work/plan.pdf", "Work/odd.qqq", "Downloads/beach.jpg"]);
    assert!(ui.has("Documents/plan.pdf") && ui.has("Images/beach.jpg") && ui.has("Invoice March.pdf"));
    assert!(!paths[0].exists() && paths[1].exists());
    assert_eq!(ui.app().drops.note.as_deref(), Some("No rule fits odd.qqq, so it stayed."));
    assert!(ui.sees("drop-note"));
    let arrivals = ui.app().arrivals();
    let plan = arrivals.iter().find(|arrival| arrival.operation.source.ends_with("plan.pdf")).unwrap();
    let undo = format!("undo:{}:{}", plan.record.id, plan.operation.destination);
    ui.click(&undo);
    assert!(paths[0].exists() && !ui.has("Documents/plan.pdf") && ui.has("Images/beach.jpg"));
    // The list follows in the background.
    ui.rt.update(|app, _| app.read_history());

    let app = ui.app();
    let past = app.history.as_ref().unwrap();
    let titles: Vec<_> = app.entries.iter().map(|entry| entry.title(past)).collect();
    assert_eq!(titles, ["Sorted beach.jpg into Images", "Sorted plan.pdf into Documents"]);
    let places: Vec<_> = past.iter().filter(|past| past.record.dropped).map(|past| history::now(past, 0).1).collect();
    assert_eq!(places, ["In Downloads/Images", "Put back in Work"]);
}

#[test]
fn many_dropped_files_are_one_line_with_one_undo() {
    let names: Vec<String> = (0..1000).map(|i| format!("Work/{i}.pdf")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let (mut ui, paths) = with_dropped(&names);
    assert_eq!((ui.app().today().len(), ui.app().history.as_ref().unwrap().len()), (1, 1));
    let id = ui.app().arrivals()[0].record.id.clone();
    ui.click(&format!("show:{id}"));
    let app = ui.app();
    assert!(app.page == Page::History && app.opened.contains(&id));
    assert_eq!(app.entries[0].title(app.history.as_ref().unwrap()), "Sorted 1000 dropped files into Documents");
    ui.click(&format!("undo:{id}"));
    assert!(paths.iter().all(|path| path.exists()));
}

#[test]
fn a_dropped_folder_opens_and_a_project_does_not() {
    let (ui, _) = with_dropped(&["Trip/beach.png"]);
    let trip = ui.downloads.with_file_name("Trip");
    let mut ui = ui;
    ui.rt.update(|app, _| app.drop_files(vec![trip.clone()]));
    ui.wait();
    assert!(ui.app().page == Page::Folder && ui.app().folder.path == trip);

    let code = trip.with_file_name("code");
    std::fs::create_dir_all(code.join(".git")).unwrap();
    ui.rt.update(|app, _| app.drop_files(vec![code.clone()]));
    ui.wait();
    assert!(ui.app().settings.folder(&code).is_none() && ui.app().folder.path == trip);
    assert!(ui.app().drops.note.as_ref().unwrap().contains("is a project"));
}

#[test]
fn drops_wait_for_each_other_and_go_to_the_chosen_folder() {
    let (mut ui, paths) = with_dropped(&["Work/a.pdf"]);
    let desktop = ui.app().settings.folders[1].path.clone();
    let (b, c) = (paths[0].with_file_name("b.pdf"), paths[0].with_file_name("c.pdf"));
    std::fs::write(&b, "b").unwrap();
    std::fs::write(&c, "c").unwrap();
    ui.rt.update(|app, _| {
        app.set_inbox(desktop.clone());
        app.drop_files(vec![b]);
        app.drop_files(vec![c]);
    });
    ui.wait();
    assert!(desktop.join("Documents/b.pdf").exists() && desktop.join("Documents/c.pdf").exists());
    ui.rt.update(|app, _| app.read_history());
    assert_eq!(ui.app().history.as_ref().unwrap().len(), 3);
}

#[test]
fn files_dropped_on_the_window_are_sorted_and_put_back() {
    let mut ui = Ui::open();
    let work = ui.downloads.with_file_name("Work");
    std::fs::create_dir_all(&work).unwrap();
    let (plan, odd) = (work.join("plan.pdf"), work.join("odd.qqq"));
    std::fs::write(&plan, "plan").unwrap();
    std::fs::write(&odd, "odd").unwrap();
    // Away from the folder's page, where results are shown otherwise.
    ui.click("history");
    ui.rt.drop_files(vec![plan.clone(), odd.clone()], Some((500.0, 300.0)));
    ui.wait();
    assert!(ui.has("Documents/plan.pdf") && odd.exists() && ui.app().page == Page::History);
    assert!(ui.sees("drop-note") && ui.sees("undo"));
    ui.click("undo");
    assert!(plan.exists() && !ui.has("Documents/plan.pdf") && ui.app().drops.done.is_empty());

    // A folder alone opens, also a project, which says why it isn't sorted.
    let code = ui.downloads.with_file_name("code");
    std::fs::create_dir_all(code.join(".git")).unwrap();
    ui.rt.drop_files(vec![code.clone()], Some((500.0, 300.0)));
    ui.wait();
    assert!(ui.app().page == Page::Folder && ui.app().folder.path == code);
}

#[test]
fn copies_that_were_set_aside_come_back_with_undo() {
    let mut ui = Ui::open();
    ui.rt.update(|app, _| scenes::set_copies_aside(app));
    ui.wait();
    assert!(ui.has(".sorta/duplicates/beach copy.jpg") && !ui.has("beach copy.jpg"));
    ui.click("undo");
    assert!(ui.has("beach copy.jpg") && ui.has("beach.jpg"));
}

/// This uses the system's real Trash, and takes the files back out.
#[test]
fn copies_can_go_to_the_trash() {
    let mut ui = Ui::open();
    ui.start(scenes::find_copies);
    ui.click("keep:beach copy.jpg");
    ui.look();
    ui.click("tick:photos-export (1).zip");
    ui.click("rule-once");
    assert!(!ui.sees("rule-once"), "back on the folder");
    assert!(ui.has("beach copy.jpg") && !ui.has("beach.jpg") && !ui.has("beach (1).jpg"));
    assert!(ui.has("photos-export (1).zip") && ui.has("photos-export.zip"), "it was unticked");
    ui.click("undo");
    assert!(ui.has("beach.jpg") && ui.has("beach (1).jpg"));
}

#[test]
fn a_copied_folder_goes_as_one_and_what_may_be_needed_stays() {
    let mut ui = Ui::open();
    ui.start(scenes::coursework);
    ui.start(scenes::find_copies);
    let root = ui.app().rule.root.clone();
    assert_eq!(ui.app().rule.ready(), 4, "three in the copied folder and the stray one");
    assert!(ui.sees("folder-copy:Review - Copy") && ui.sees("rule-also"));
    // One press leaves the whole folder out, and another takes it in again.
    ui.click("tick-folder:Review - Copy");
    assert_eq!(ui.app().rule.ready(), 1);
    ui.click("tick-folder:Review - Copy");
    ui.click("folder-copy:Review - Copy");
    assert!(ui.sees("tick:Review - Copy/Report.pdf"));
    ui.click("rule-once");
    assert!(!root.join("Review - Copy/evidence").exists() && root.join("Review - Copy/notes.md").exists());
    assert!(root.join("Review/Report.pdf").exists() && !root.join("Assignment 3 (1).docx").exists());
    assert!(root.join("maven/clean/LICENSE.txt").exists() && root.join("maven/surefire/LICENSE.txt").exists());
    assert!(root.join("Week 1/certificate.pdf").exists() && root.join("Week 2/certificate.pdf").exists());
}

/// The files that are kept are never touched, however often the rule runs.
#[test]
fn a_rule_can_collect_extra_copies() {
    let mut ui = Ui::open();
    ui.start(scenes::find_copies);
    ui.act("move");
    ui.type_keys("Copies");
    ui.wait_for_files(&["beach (1).jpg", "beach copy.jpg", "photos-export (1).zip"]);
    ui.click("rule-save");
    ui.click(&format!("folder:{}", ui.downloads.display()));
    assert_eq!((ui.goes_to("beach copy.jpg"), ui.goes_to("beach.jpg")), (Some("Copies"), Some("Images")));
    ui.click("apply");
    assert!(ui.has("Copies/beach copy.jpg") && ui.has("Images/beach.jpg"));
}

#[test]
fn names_are_cleaned_up_or_get_a_letter_case() {
    let mut ui = Ui::open();
    ui.start(scenes::clean_names);
    assert!(ui.app().rule.ready() > 0, "cleaning up needs no choices");
    ui.click("remove-act:clean");
    ui.look();
    assert_eq!(ui.app().rule.ready(), 0, "there is nothing to do");
    ui.act("case");
    ui.click("rule-case-trigger");
    ui.click("rule-case-option-kebab");
    ui.look();
    ui.click("rule-once");
    assert!(ui.has("invoice-march.pdf") && ui.has("beach-(1).jpg"), "only the letter case changes");
    ui.click("undo");
    assert!(ui.has("Invoice March.pdf"));
}

#[test]
fn the_files_of_a_rule_scroll_in_wide_and_narrow_windows() {
    for (width, height) in [(1100.0, 760.0), (700.0, 500.0)] {
        let mut ui = Ui::sized(scenes::demo(), view, (width, height));
        for i in 0..60 {
            std::fs::write(ui.downloads.join(format!("Scan {i:02}.pdf")), "").unwrap();
        }
        ui.click(&format!("folder:{}", ui.downloads.display()));
        ui.click("find-files");
        ui.type_keys("scan");
        ui.press(Key::Enter);
        ui.look();
        let last = |ui: &Ui| ui.rt.find("hit:Scan 59.pdf").unwrap().1;
        assert!(last(&ui) > height, "it is far below");
        for _ in 0..12 {
            ui.rt.wheel(width * 0.45, height * 0.6, -400.0);
            ui.wait();
        }
        assert!(last(&ui) < height, "at {width}, the last file is at {}", last(&ui));
        for _ in 0..12 {
            ui.rt.wheel(width * 0.45, height * 0.6, 400.0);
            ui.wait();
        }
        ui.click("rule-matches");
        ui.press(Key::End);
        assert!(last(&ui) < height, "the keyboard gets there too");
    }
}

#[test]
fn files_with_a_new_name_can_stay_without_saying_so() {
    let mut ui = Ui::open();
    ui.click("find-files");
    ui.type_keys("invoice");
    ui.press(Key::Enter);
    ui.act("replace");
    ui.type_keys("Invoice");
    ui.type_in("rule-with", "Bill");
    ui.look();
    assert!(ui.sees("rule-folder") && ui.app().rule.stays());
    // The pattern is a choice right below, for whoever needs it.
    ui.click("rule-regex");
    ui.look();
    ui.click("rule-once");
    assert!(ui.has("Bill March.pdf") && ui.has("Bill April.pdf"));
    ui.click("undo");

    // Something that needs a folder still asks for one.
    ui.click("find-files");
    ui.type_keys("invoice");
    ui.press(Key::Enter);
    ui.act("clean");
    ui.act("copy");
    assert!(ui.app().rule.rule(false).is_err());
}

#[test]
fn a_rule_needs_all_of_its_conditions_or_any() {
    let mut ui = Ui::open();
    ui.click("find-files");
    ui.ask("Name", "april");
    assert!(!ui.sees("fit-any"), "one has nothing to choose between");
    ui.ask("Name", "march");
    ui.type_in("rule-folder", "Bills");
    ui.wait_for_files(&[]);
    ui.click("fit-any");
    ui.wait_for_files(&["Invoice April.pdf", "Invoice March.pdf"]);
    ui.click("rule-split-trigger");
    ui.click("rule-split-option-A folder for each year");
    ui.look();
    let to = ui.app().rule.preview.as_ref().unwrap().hits[0].to.clone().unwrap();
    assert!(to.starts_with("Bills/20"), "{to}");
}

#[test]
fn a_name_is_built_from_pieces() {
    let mut ui = Ui::open();
    ui.start(scenes::clean_names);
    let every = ui.app().rule.lines[0].key.clone();
    ui.click(&format!("remove-{every}"));
    ui.ask("Type", "images");
    ui.act("rename");
    let written = |ui: &Ui| ui.app().rule.name.pattern();
    ui.rt.update(|app, _| app.rule.name = NameField::new("{date} {place|name}", Kind::Photos));
    ui.wait();
    // A part is in the name or it isn't, however often it is picked.
    ui.click("add-part-trigger");
    ui.click("part:date");
    assert_eq!(written(&ui), "{place|name}");
    ui.click("rule-pattern");
    ui.press(Key::End);
    ui.type_keys(" {plaec}");
    assert_eq!(written(&ui), "{place|name} {plaec}");
    ui.look();
    assert!(ui.app().rule.ready() == 0, "it is a mistake");
    ui.rt.update(|app, _| {
        app.rule.name = NameField::new("{date} {place|name}", Kind::Photos);
        app.try_rule();
    });
    ui.look();
    ui.click("tick:beach.jpg");
    ui.click("rule-once");
    assert!(ui.has("2026-12-19 Panjim.HEIC") && ui.has("2026-12-19 Panjim 2.HEIC") && ui.has("beach.jpg"));
}

#[test]
fn a_typed_block_becomes_a_piece() {
    let mut ui = Ui::open();
    ui.start(scenes::clean_names);
    ui.act("rename");
    ui.press(Key::End);
    while !ui.app().rule.name.edit.text.is_empty() {
        ui.press(Key::Backspace);
    }
    let field = |ui: &Ui| (ui.app().rule.name.edit.text.clone(), ui.app().rule.name.pattern());
    assert_eq!(field(&ui), (String::new(), String::new()));
    ui.type_keys("Trip {number:2}");
    assert_eq!(field(&ui), ("Trip Number 01".into(), "Trip {number:2}".into()));
    ui.shortcut(Key::Text("z".into()));
    assert_eq!(field(&ui), ("Trip {number:2}".into(), "Trip {number:2}".into()), "undo goes on from there");
    ui.type_keys(" {Title | name}");
    assert_eq!(
        field(&ui),
        ("Trip Number 01 Title inside the file or current name".into(), "Trip {number:2} {Title | name}".into())
    );
    ui.press(Key::Backspace);
    assert_eq!(field(&ui).1, "Trip {number:2} ", "a piece goes as a whole");
}

#[test]
fn files_that_keep_their_names_are_in_a_closed_group() {
    let mut ui = Ui::open();
    ui.start(scenes::clean_names);
    ui.click("remove-act:clean");
    ui.act("replace");
    ui.type_keys("invoice m");
    ui.look();
    assert!(ui.sees("hit:Invoice March.pdf") && !ui.sees("hit:Invoice April.pdf"));
    ui.click("rule-settled");
    assert!(ui.sees("hit:Invoice April.pdf") && !ui.sees("tick:Invoice April.pdf"));
    ui.click("rule-find");
    ui.press(Key::End);
    ui.press(Key::Backspace);
    ui.press(Key::Backspace);
    ui.look();
    assert!(ui.sees("tick:Invoice April.pdf"), "it moves up as soon as it matches");
    assert!(ui.sees("hit:beach.jpg"), "the group stays open while typing");
    ui.type_keys(" zzz");
    ui.look();
    assert!(ui.sees("rule-nothing") && ui.app().rule.ready() == 0);
}

#[test]
fn what_was_found_is_marked_in_the_old_names() {
    let mut ui = Ui::open();
    ui.start(scenes::clean_names);
    ui.click("remove-act:clean");
    ui.act("replace");
    ui.type_keys("i");
    ui.look();
    let found = |ui: &Ui, name| ui.app().rule.found(name);
    assert_eq!(found(&ui, "Invoice April.pdf"), [0..1, 4..5, 11..12]);
    ui.click("rule-regex");
    let find = |ui: &mut Ui, words: &str| {
        let words = words.to_owned();
        ui.rt.update(move |app, _| {
            app.rule.replace.as_mut().unwrap().find = rune::TextEdit::new(words);
            app.try_rule();
        });
        ui.look();
    };
    find(&mut ui, "[a-z]+$");
    assert_eq!(found(&ui, "invoice.pdf"), std::iter::once(0..7).collect::<Vec<_>>(), "the ending is left alone");
    find(&mut ui, "(");
    assert!(ui.sees("rule-stuck") && ui.app().rule.ready() == 0);
    ui.click("remove-act:replace");
    ui.look();
    assert!(found(&ui, "invoice.pdf").is_empty());
}

#[test]
fn one_name_can_be_typed() {
    let mut ui = Ui::open();
    ui.start(scenes::clean_names);
    ui.click("remove-act:clean");
    ui.act("replace");
    ui.type_keys("Invoice");
    ui.type_in("rule-with", "Bill");
    ui.look();
    ui.click("type:Invoice March.pdf");
    assert!(ui.sees("typed-name"));
    ui.type_keys("Rent");
    ui.press(Key::Enter);
    ui.look();
    assert!(!ui.sees("typed-name"));
    ui.click("type:Invoice April.pdf");
    ui.type_keys("Nothing");
    ui.press(Key::Escape);
    assert!(ui.sees("rule-once"), "Escape only leaves the name");
    ui.click("rule-once");
    assert!(ui.has("Rent.pdf") && ui.has("Bill April.pdf"), "typing replaces the proposed name");
}

#[test]
fn a_rule_names_its_files_and_its_editor_fits_a_small_window() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("add-rule");
    ui.ask("Name", "invoice");
    ui.type_in("rule-folder", "Bills");
    ui.click("add-act-trigger");
    ui.click("add-rename");
    ui.click("add-part-trigger");
    ui.click("part:date");
    ui.press(Key::End);
    ui.type_keys(" paid");
    assert_eq!(ui.app().rule.name.pattern(), "{name} paid");
    ui.wait_for_files(&["Invoice April paid.pdf", "Invoice March paid.pdf"]);
    ui.click("rule-save");
    ui.click(&format!("folder:{}", ui.downloads.display()));
    ui.click("apply");
    assert!(ui.has("Bills/Invoice March paid.pdf"));

    let app = scenes::demo();
    let mut small = Runtime::new(app, view, (680.0, 460.0), Env { system_dark: false, scale: 1.0 });
    small.update(|app, _| app.new_rule());
    for _ in 0..30 {
        small.frame(FRAME);
    }
    let (_, y) = small.find("rule-save").unwrap();
    assert!((0.0..460.0).contains(&y), "Save is at {y}");
    // The files are below the rule here, so nothing is on the left of it.
    let tree = small.accessibility_tree();
    let mut words = tree.nodes.iter().filter_map(|(_, node)| node.label().or(node.value()));
    assert!(!words.any(|words| words.contains("on the left")));
}

#[test]
fn everything_starts_from_one_list() {
    use rune::a11y::Role;
    let mut ui = Ui::open();
    let tabs = ui.rt.accessibility_tree().nodes.iter().filter(|(_, node)| node.role() == Role::Tab).count();
    assert_eq!(tabs, 0);
    ui.click("find-files");
    assert!(ui.app().rule.for_now, "doing it once is the main button");
    ui.type_keys("invoice");
    assert!(ui.sees("idea:0"), "the search has the focus");
    ui.press(Key::Escape);
    assert!(ui.sees("rule-search"), "first it clears the search");
    ui.press(Key::Escape);
    assert!(!ui.sees("rule-search") && ui.sees("apply"), "nothing would be lost, so it just closes");
}

#[test]
fn every_search_is_as_high() {
    let mut ui = Ui::open();
    let height = |ui: &Ui, key: &str| {
        let tree = ui.rt.accessibility_tree();
        let node = tree.nodes.iter().find(|(_, node)| node.author_id() == Some(key));
        node.unwrap_or_else(|| panic!("{key} is not on screen")).1.bounds().unwrap().height()
    };
    let search = height(&ui, "find-files");
    ui.click("find-files");
    assert_eq!(height(&ui, "rule-search"), search);
    ui.press(Key::Escape);
    ui.click("apply");
    ui.history();
    assert_eq!(height(&ui, "find-file"), search);
}

#[test]
fn a_search_on_the_page_of_a_folder_is_for_once() {
    let mut ui = Ui::open();
    ui.click("find-files");
    ui.type_keys("invoice");
    ui.press(Key::Enter);
    ui.type_in("rule-folder", "Bills");
    ui.press(Key::Enter);
    ui.look();
    assert!(ui.sees("rule-once"), "Return in a field keeps no rule");
    ui.shortcut(Key::Enter);
    assert!(ui.has("Bills/Invoice March.pdf") && ui.has("beach.jpg"));
    ui.open_rules();
    assert!(ui.app().rules.document.as_ref().unwrap().config.rules.iter().all(|rule| rule.folder != "Bills"));

    ui.click("add-rule");
    assert!(!ui.app().rule.for_now, "a rule from this page is for keeping");
}

#[test]
fn a_rule_asks_for_more_than_a_name() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("add-rule");
    ui.ask("Size", "huge");
    ui.click("add-act-trigger");
    ui.click("add-trash");
    assert!(!ui.sees("rule-folder"));
    ui.click("add-act-trigger");
    assert!(!ui.sees("add-rename") && ui.sees("add-move"), "what is in the Trash needs no name");
    ui.press(Key::Escape);
    ui.click("rule-save");
    assert!(ui.sees("rule-error"), "that is not a size");
    ui.click(&format!("remove-{}", ui.app().rule.lines[0].key));
    ui.ask("Size", "1 GB");
    ui.compare("smaller than");
    ui.wait_for("rule-matches");
    ui.click("rule-save");
    assert!(!ui.sees("rule-save"));
    let rule = ui.app().rules.document.as_ref().unwrap().config.rules[0].clone();
    assert_eq!((rule.trash, rule.only_if.describe()), (true, vec!["smaller than 1 GB".to_owned()]));

    // It opens again as it was.
    ui.click("rule:0");
    assert_eq!(ui.app().rule.lines[0].edit.text, "1 GB");
    assert!(ui.app().rule.trash);
    ui.press(Key::Escape);

    // With everything asked, the buttons are still on screen in the smallest window.
    let mut small = Runtime::new(scenes::demo(), view, (680.0, 460.0), Env { system_dark: false, scale: 1.0 });
    small.update(|app, _| {
        app.new_rule();
        for ask in Ask::ALL.into_iter().filter(|ask| *ask != Ask::Every) {
            app.add_ask(ask);
        }
    });
    for _ in 0..30 {
        small.frame(FRAME);
    }
    let (_, y) = small.find("rule-save").unwrap();
    assert!((0.0..460.0).contains(&y), "Save is at {y}");
}

#[test]
fn a_file_without_a_rule_gets_one() {
    let mut ui = Ui::open();
    ui.rt.update(|app, _| {
        app.new_rule();
        assert!(app.rule.lines.is_empty(), "nothing is filled in from a file");
        app.rule.add(Ask::Type, ".psd");
    });
    ui.wait();
    ui.click("rule-save");
    assert!(ui.sees("rule-error"), "it has no folder yet");
    ui.type_in("rule-folder", "Design");
    ui.wait_for("rule-matches");
    ui.click("rule-save");
    assert!(!ui.sees("rule-save"));
    ui.click("apply");
    assert!(ui.has("Design/poster-draft.psd"));

    ui.open_rules();
    ui.click("delete-rule:0");
    assert_eq!(ui.app().rules.document.as_ref().unwrap().config.rules.len(), 6);
}

#[test]
fn a_name_can_need_several_words() {
    let mut ui = Ui::open();
    for name in ["Acme invoice.pdf", "Acme invoice draft.pdf", "Acme bill.txt", "Acme.pdf"] {
        std::fs::write(ui.downloads.join(name), name).unwrap();
    }
    ui.rt.update(|app, _| app.preview());
    ui.wait();
    ui.open_rules();
    ui.click("add-rule");
    ui.wait_for("rule-matches");
    assert!(ui.app().rule.preview.as_ref().unwrap().everything, "nothing says yet what it is for");
    ui.ask("Type", "pdf");
    ui.ask("Name", "invoice, bill");
    ui.ask("Name", "ACME");
    ui.ask("Name", "");
    ui.compare("doesn't contain");
    ui.wait_for_files(&["Acme invoice draft.pdf", "Acme invoice.pdf"]);
    let last = ui.app().rule.lines[3].key.clone();
    ui.type_in(&last, "draft");
    ui.type_in("rule-folder", "Acme");
    ui.wait_for_files(&["Acme invoice.pdf"]);
    ui.click("rule-save");
    ui.click(&format!("folder:{}", ui.downloads.display()));
    assert_eq!(ui.goes_to("Acme invoice.pdf"), Some("Acme"));
    assert_eq!(ui.goes_to("Acme invoice draft.pdf"), Some("Documents"));
}

#[test]
fn a_rule_can_be_switched_off_and_on() {
    let mut ui = Ui::open();
    let images = |ui: &Ui| {
        let rules = &ui.app().rules.document.as_ref().unwrap().config.rules;
        rules.iter().position(|rule| rule.folder == "Images").unwrap()
    };
    ui.open_rules();
    let place = images(&ui);
    ui.click(&format!("switch-rule:{place}"));
    assert_eq!(images(&ui), place, "it stays where it is");
    ui.click(&format!("folder:{}", ui.downloads.display()));
    assert_eq!(ui.goes_to("beach.jpg"), None);
    ui.open_rules();
    ui.click(&format!("switch-rule:{place}"));
    ui.click(&format!("folder:{}", ui.downloads.display()));
    assert_eq!(ui.goes_to("beach.jpg"), Some("Images"));

    // One with a mistake is something else.
    let path = ui.downloads.join(".sorta/config");
    let text =
        "top_rule_wins: true\nrules:\n  - {folder: Big, larger_than: huge}\n  - {folder: Papers, keywords: [.pdf]}";
    std::fs::write(&path, text).unwrap();
    ui.open_rules();
    assert!(ui.sees("warnings"));
    ui.click("switch-rule:0");
    assert!(!ui.sees("warnings"));
    assert!(std::fs::read_to_string(path.with_extension("backup")).unwrap().contains("huge"));
}

#[test]
fn a_rule_can_send_files_to_a_folder_somewhere_else() {
    let mut ui = Ui::open();
    let other = ui.app().settings.folders[1].path.clone();
    let downloads = ui.downloads.clone();
    ui.open_rules();
    ui.click("add-rule");
    ui.ask("Name", "beach");
    ui.rt.update(move |app, _| app.choose_place(&downloads.join("Trips/Goa")));
    assert_eq!(ui.app().rule.folder.text, "Trips/Goa");
    let place = other.clone();
    ui.rt.update(move |app, _| app.choose_place(&place));
    ui.wait_for("rule-files");
    ui.click("rule-save");
    ui.rt.drop_files(vec![ui.downloads.join("beach.jpg")], Some((500.0, 300.0)));
    std::thread::sleep(std::time::Duration::from_millis(200));
    ui.wait();
    assert!(other.join("beach.jpg").is_file() && !ui.has("beach.jpg"));
}

#[test]
fn a_rule_cannot_send_files_where_they_would_run() {
    let mut ui = Ui::open();
    ui.open_rules();
    let before = rule_folders(&ui);
    ui.click("add-rule");
    ui.ask("Name", "key");
    ui.type_in("rule-folder", "~/.ssh");
    assert!(ui.sees("rule-refused"), "it says so as soon as it is typed");
    ui.click("rule-save");
    assert!(ui.app().rule.open);
    assert_eq!(rule_folders(&ui), before);
}

#[test]
fn templates_are_copied_into_folders() {
    let mut ui = Ui::open();
    let folders: Vec<_> = ui.app().settings.folders.iter().map(|folder| folder.path.clone()).collect();
    ui.open_rules();
    ui.click("add-rule");
    ui.ask("Name", "invoice");
    ui.type_in("rule-folder", "Invoices");
    ui.click("rule-more-trigger");
    ui.click("save-as-template-new");
    assert!(ui.sees("rule-note"));
    ui.click("rule-save");

    ui.click("rules-for-trigger");
    ui.click(&format!("rules-for-option-{}", folders[1].display()));
    let before = rule_folders(&ui);
    // The folder has all of the first one, which can't be added again.
    assert!(!ui.sees("use-template:0"));
    ui.click("use-template:2");
    assert!(!ui.sees("use-template:2"));
    assert_eq!(rule_folders(&ui)[0], "Invoices");
    assert_eq!(rule_folders(&ui).len(), before.len() + 1);

    // Desktop goes its own way, so a change to the template is only for Downloads.
    let change = |ui: &mut Ui, folder: &str| {
        let start = Instant::now();
        while ui.app().templates.used.is_empty() {
            assert!(start.elapsed().as_secs() < 10, "nobody looked who has them");
            ui.wait();
        }
        if ui.app().templates.open != Some(2) {
            ui.click("open-template:2");
        }
        ui.click("change-template-rule:0");
        ui.rt.update(|app, _| app.rule.folder = rune::TextEdit::default());
        ui.type_in("rule-folder", folder);
        ui.click("rule-save");
    };
    change(&mut ui, "Bills");
    assert_eq!(ui.app().templates.changed.as_ref().unwrap().folders.len(), 2);
    ui.click("update-folder:0");
    ui.click("update-folders");
    assert_eq!(rule_folders(&ui)[0], "Bills");
    change(&mut ui, "Money");
    let asked: Vec<_> = ui.app().templates.changed.as_ref().unwrap().folders.iter().map(|(path, _)| path).collect();
    assert_eq!(asked, [&folders[1]], "Downloads didn't want the last change");
    ui.click("only-template");
    let template = ui.app().templates.list[2].rules[0].folder.clone();
    assert_eq!((rule_folders(&ui)[0].as_str(), template.as_str()), ("Bills", "Money"));
}

#[test]
fn a_template_holds_several_rules() {
    let mut ui = Ui::open();
    ui.open_rules();
    let names = |ui: &Ui| ui.app().templates.list.iter().map(|one| one.title().to_owned()).collect::<Vec<_>>();
    let sizes = |ui: &Ui| ui.app().templates.list.iter().map(|one| one.rules.len()).collect::<Vec<_>>();
    let rules = rule_folders(&ui);
    assert_eq!(names(&ui), ["By type", "By month"]);

    // All rules of a folder under one name.
    ui.click("rules-more-trigger");
    ui.click("save-folder-template");
    ui.rt.update(|app, _| app.templates.naming = Some(rune::TextEdit::new("School")));
    ui.click("save-named-template");
    assert_eq!(
        (names(&ui), sizes(&ui)),
        (vec!["By type".to_owned(), "By month".to_owned(), "School".to_owned()], vec![5, 1, 6])
    );

    // One more rule from the page, and one that is made for it.
    ui.click("open-template:2");
    ui.click("delete-template-rule:0");
    assert_eq!(sizes(&ui), [5, 1, 5]);
    ui.click("keep-rule:0-trigger");
    ui.click("keep-into-2");
    assert_eq!(sizes(&ui), [5, 1, 6]);
    ui.click("add-template-rule");
    ui.ask("Name", "lecture");
    ui.type_in("rule-folder", "Lectures");
    ui.click("rule-save");
    assert_eq!(sizes(&ui), [5, 1, 7]);
    assert_eq!(rule_folders(&ui), rules, "no folder got it");

    ui.rt.update(|app, _| app.move_template_rule(2, 0, 1));
    assert_eq!(ui.app().templates.list[2].rules[1].folder, "Lectures");
    ui.rt.update(|app, _| app.templates.name = rune::TextEdit::new("by TYPE"));
    ui.rt.update(|app, _| app.rename_template());
    assert!(ui.app().templates.error.is_some(), "two can't have one name");
    ui.rt.update(|app, _| app.templates.name = rune::TextEdit::new("Uni"));
    ui.rt.update(|app, _| app.rename_template());
    assert_eq!(names(&ui), ["By type", "By month", "Uni"]);

    ui.click("use-template:2");
    assert_eq!(rule_folders(&ui)[0], "Lectures");
    assert_eq!(rule_folders(&ui).len(), rules.len() + 1, "only what it lacked");

    ui.click("template-menu:2-trigger");
    ui.click("duplicate-template");
    assert_eq!(names(&ui), ["By type", "By month", "Uni", "Uni copy"]);
    ui.click("template-menu:3-trigger");
    ui.click("delete-template");
    assert_eq!(names(&ui), ["By type", "By month", "Uni"]);
}

#[test]
fn a_template_can_be_made_next_to_the_rules() {
    let mut ui = Ui::open();
    ui.open_rules();
    let (templates, rules) = (ui.app().templates.list.len(), rule_folders(&ui));
    ui.click("new-template");
    ui.ask("Name", "invoice");
    ui.type_in("rule-folder", "Invoices");
    ui.click("rule-save");
    assert_eq!(ui.app().templates.list.len(), templates + 1);
    assert_eq!(rule_folders(&ui), rules, "no folder got it");
    ui.click("use-template:2");
    assert_eq!(rule_folders(&ui)[0], "Invoices");
    assert!(!ui.sees("use-template:2"), "it has it now");
}

#[test]
fn a_rule_can_have_a_name() {
    let mut ui = Ui::open();
    let name = |ui: &Ui| ui.app().rules.document.as_ref().unwrap().config.rules[0].name.clone();
    ui.open_rules();
    ui.click("add-rule");
    ui.type_keys("pdf");
    assert_eq!(ui.app().rule.query.text, "pdf", "the files come first");
    ui.press(Key::Enter);
    assert_eq!(ui.app().rule.lines.len(), 1);
    ui.type_in("rule-folder", "Bills");
    ui.click("rule-save");
    assert_eq!(name(&ui), None, "it goes by its folder");
    ui.click("rule:0");
    ui.type_in("rule-name", "What I owe");
    ui.click("rule-more-trigger");
    ui.click("save-as-template-new");
    ui.click("rule-save");
    assert_eq!(name(&ui).as_deref(), Some("What I owe"));

    // Another name doesn't make it another rule.
    let template = ui.app().templates.list[2].rules[0].clone();
    assert_eq!(template.name.as_deref(), Some("What I owe"));
    assert!(ui.app().has_rule(&sorta_core::config::Rule { name: Some("Debts".into()), ..template }));
    ui.click("rule:0");
    ui.rt.update(|app, _| app.rule.title = rune::TextEdit::new("Bills"));
    ui.click("rule-save");
    assert_eq!(name(&ui), None);
}

#[test]
fn searching_builds_a_rule_that_can_be_done_once() {
    let mut ui = Ui::open();
    ui.open_rules();
    let before = rule_folders(&ui);
    ui.click("add-rule");
    ui.type_keys("invoice");
    ui.wait_for_files(&["Invoice April.pdf", "Invoice March.pdf"]);
    let start = Instant::now();
    while ui.app().rule.ideas[0].count != Some(2) {
        assert!(start.elapsed().as_secs() < 10, "{:?}", ui.app().rule.ideas[0].count);
        ui.wait();
    }
    assert!(ui.app().rule.lines.is_empty(), "looking is not choosing");
    ui.press(Key::Down);
    ui.press(Key::Up);
    ui.press(Key::Enter);
    assert!(ui.app().rule.query.text.is_empty() && ui.app().rule.ideas.is_empty());
    ui.type_keys("april");
    ui.press(Key::Enter);
    let said: Vec<_> = ui.app().rule.lines.iter().map(|line| line.edit.text.as_str()).collect();
    assert_eq!(said, ["invoice", "april"], "one after the other, without leaving the search");
    ui.type_in("rule-folder", "Bills");
    ui.wait_for_files(&["Invoice April.pdf"]);
    assert_eq!(ui.app().rule.ready(), 1);
    ui.click("rule-once");
    assert!(ui.has("Bills/Invoice April.pdf") && ui.has("Invoice March.pdf") && ui.has("beach.jpg"));
    assert!(!ui.sees("rule-save") && ui.app().page == Page::Folder);
    ui.shortcut(Key::Command('z'));
    assert!(ui.has("Invoice April.pdf"));
    ui.open_rules();
    assert_eq!(rule_folders(&ui), before, "no rule stays behind");
}

#[test]
fn a_rule_can_rename_files_where_they_are() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("add-rule");
    ui.ask("Name", "IMG_");
    ui.compare("starts with");
    ui.click("remove-act:move");
    ui.act("replace");
    ui.type_keys("IMG_");
    ui.type_in("rule-with", "Goa ");
    ui.wait_for_files(&["Goa 2041.HEIC", "Goa 2042.HEIC"]);
    ui.click("rule-save");
    assert!(!ui.sees("rule-save"));
    ui.click(&format!("folder:{}", ui.downloads.display()));
    ui.click("apply");
    assert!(ui.has("Goa 2041.HEIC"));
}

#[test]
fn a_file_dropped_on_the_rules_is_sorted_and_one_on_the_builder_stays() {
    let mut ui = Ui::open();
    let file = ui.downloads.join("beach.jpg");
    ui.open_rules();
    ui.click("add-rule");
    ui.rt.drop_files(vec![file.clone()], Some((500.0, 300.0)));
    ui.wait();
    assert!(ui.app().is_building() && ui.has("beach.jpg"));

    ui.click("rule-cancel");
    ui.rt.drop_files(vec![file], Some((500.0, 300.0)));
    std::thread::sleep(std::time::Duration::from_millis(200));
    ui.wait();
    assert!(ui.has("Images/beach.jpg") && ui.app().page == Page::Rules);
    ui.click("undo");
    assert!(ui.has("beach.jpg"));
}

fn rule_folders(ui: &Ui) -> Vec<String> {
    let rules = &ui.app().rules.document.as_ref().unwrap().config.rules;
    rules.iter().map(|rule| rule.place().to_owned()).collect()
}

/// What to drag a rule by.
fn handle(ui: &Ui, i: usize) -> String {
    let ids = pages::rule_ids(&ui.app().rules.document.as_ref().unwrap().config.rules);
    rune_kit::sortable::item_handle_key(pages::RULES, &ids[i])
}

#[test]
fn rules_are_dragged_into_order() {
    let mut ui = Ui::open();
    let rules = "rules:\n  - {folder: Papers, keywords: [.pdf]}\n  - {folder: Bills, keywords: [invoice]}\n  \
                 - {folder: 'A/B', keywords: [.md]}\n  - {folder: Rest, catch_all: true}";
    ui.app().sorta.save_config(&ui.downloads.join(".sorta/config"), rules).unwrap();
    ui.open_rules();
    assert_eq!(rule_folders(&ui), ["A/B", "Bills", "Papers", "Rest"], "the lower one won in this file");

    let (from, to) = (ui.rt.find(&handle(&ui, 2)).unwrap(), ui.rt.find(&handle(&ui, 0)).unwrap());
    ui.rt.pointer_move(from.0, from.1);
    ui.rt.pointer_down(from.0, from.1);
    ui.rt.frame(FRAME);
    for step in 1..=5 {
        ui.rt.pointer_move(from.0, from.1 + (to.1 - 14.0 - from.1) * step as f32 / 5.0);
        ui.rt.frame(FRAME);
    }
    ui.rt.pointer_up(from.0, to.1 - 14.0);
    ui.wait();
    assert_eq!(rule_folders(&ui), ["Papers", "A/B", "Bills", "Rest"]);
    ui.click(&format!("folder:{}", ui.downloads.display()));
    ui.click("apply");
    assert!(ui.has("Papers/Invoice March.pdf"), "the top one wins");
}

#[test]
fn rules_change_places_from_the_keyboard() {
    let mut ui = Ui::open();
    ui.open_rules();
    let before = rule_folders(&ui);
    let first = handle(&ui, 0);
    ui.rt.update(move |_, tx| tx.focus(first, true));
    ui.wait();
    let alt = |ui: &mut Ui, key| {
        ui.rt.key(KeyEvent { key, mods: Mods { alt: true, ..Mods::NONE } });
        ui.wait();
    };
    alt(&mut ui, Key::Down);
    alt(&mut ui, Key::Down);
    assert_eq!(rule_folders(&ui)[2], before[0], "it keeps the focus");
    alt(&mut ui, Key::Up);
    assert_eq!(rule_folders(&ui)[1], before[0]);
    ui.press(Key::Text(" ".into()));
    ui.press(Key::Up);
    ui.press(Key::Enter);
    assert_eq!(rule_folders(&ui), before);
}

#[test]
fn a_folder_can_be_taken_off_the_list_from_the_keyboard() {
    let mut ui = Ui::open();
    let downloads = ui.downloads.clone();
    let row = format!("folder:{}", downloads.display());
    ui.rt.update(move |_, tx| tx.focus(row, true));
    ui.wait();
    ui.shortcut(Key::Backspace);
    assert!(ui.app().settings.folders.iter().all(|folder| folder.path != downloads));
    assert!(downloads.is_dir(), "only the list changed");
}

#[test]
fn a_rule_can_be_made_with_the_keyboard() {
    let mut ui = Ui::open();
    ui.shortcut(Key::Text("2".into()));
    let before = rule_folders(&ui);
    ui.shortcut(Key::Text("n".into()));
    ui.type_keys("pdf");
    ui.press(Key::Enter);
    ui.tab_to("add-act-trigger");
    ui.press(Key::Enter);
    ui.type_keys("Invoices");
    ui.tab_to("rule-save");
    assert_eq!(rule_folders(&ui).len(), before.len() + 1);
}

#[test]
fn every_folder_has_its_own_rules() {
    let mut ui = Ui::open();
    let desktop = ui.app().settings.folders[1].path.clone();
    let choose = |ui: &mut Ui, folder: &std::path::Path| {
        ui.click("rules-for-trigger");
        ui.click(&format!("rules-for-option-{}", folder.display()));
    };
    ui.click("folder-rules");
    let usual = rule_folders(&ui);
    ui.click("add-rule");
    ui.ask("Name", "beach");
    ui.type_in("rule-folder", "Trips");
    ui.click("rule-save");
    assert_eq!(rule_folders(&ui)[0], "Trips");
    assert!(ui.has(".sorta/config"));
    choose(&mut ui, &desktop);
    assert_eq!(rule_folders(&ui), usual, "a change is only for one folder");

    let downloads = ui.downloads.clone();
    choose(&mut ui, &downloads);
    ui.click("rules-more-trigger");
    ui.click("start-over");
    assert!(ui.sees("rules-note") && downloads.join(".sorta/config.backup").exists());
    assert!(rule_folders(&ui).is_empty());
}

#[test]
fn shared_rules_become_one_copy_for_each_folder() {
    let ui = Ui::open();
    let sorta = ui.app().sorta.clone();
    let shared = sorta.global_config_path();
    std::fs::write(&shared, "Papers = .pdf\nPics = .jpg").unwrap();
    // As the folders of that time were, without rules of their own.
    for folder in &ui.app().settings.folders {
        std::fs::remove_dir_all(folder.path.join(".sorta")).unwrap();
    }
    ui.app().settings.save(sorta.data_dir()).unwrap();
    let mut again = App::new(sorta.clone(), None);
    let start = std::time::Instant::now();
    while again.settings.folders.iter().any(|folder| !folder.path.join(".sorta/config").is_file()) {
        assert!(start.elapsed().as_secs() < 10, "a folder has no rules");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    for folder in again.settings.folders.clone() {
        again.open_rules(Some(folder.path));
        assert_eq!(again.rules.document.as_ref().unwrap().config.rules[0].folder, "Papers");
    }
    again.delete_rule(0);
    assert!(std::fs::read_to_string(&shared).unwrap().contains("Papers"), "an older version still finds it");

    // One that is added later is asked about, and starts with none of the old ones.
    let folder = ui.downloads.parent().unwrap().join("Later");
    std::fs::create_dir(&folder).unwrap();
    again.remember_folder(&folder);
    assert!(!again.sorta.has_own_rules(&folder));
}

#[test]
fn a_dropped_folder_opens_and_is_remembered() {
    let mut ui = Ui::new();
    let folder = ui.downloads.parent().unwrap().join("Elsewhere");
    std::fs::create_dir(&folder).unwrap();
    ui.rt.drop_files(vec![folder.clone()], Some((500.0, 300.0)));
    ui.wait();
    assert_eq!(ui.app().folder.path, folder);
    assert!(ui.sees("pick:0"), "a new folder is asked about");
    let again = App::new(ui.app().sorta.clone(), None);
    assert!(again.settings.folder(&folder).is_some());
}

#[test]
fn a_folder_from_the_right_click_menu_opens_with_its_list() {
    let mut ui = Ui::new();
    let elsewhere = ui.downloads.parent().unwrap().join("Elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("Bill.pdf"), "bill").unwrap();
    scenes::give_usual_rules(ui.app(), &elsewhere);
    let folders = [elsewhere.clone(), ui.downloads.clone()];
    ui.rt.update(move |app, _| app.sort_from_outside(&folders));
    ui.wait();
    assert_eq!((ui.app().folder.path.clone(), ui.app().selected()), (elsewhere.clone(), 1));
    assert!(elsewhere.join("Bill.pdf").exists() && ui.app().settings.watched().is_empty());

    // Once more, from a search with nothing in it yet, with a file that is new since.
    ui.rt.update(|app, _| app.start_search());
    ui.wait();
    std::fs::write(elsewhere.join("Bill 2.pdf"), "bill 2").unwrap();
    for _ in 0..2 {
        let folder = elsewhere.clone();
        ui.rt.update(move |app, _| app.sort_from_outside(&[folder]));
        ui.wait();
        assert!(!ui.app().is_building() && ui.app().selected() == 2);
    }
}

#[test]
fn a_folder_from_the_right_click_menu_waits_for_a_move() {
    let mut ui = Ui::open();
    let elsewhere = ui.downloads.parent().unwrap().join("Elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let folder = elsewhere.clone();
    ui.rt.update(move |app, _| {
        app.apply();
        app.sort_from_outside(&[folder]);
        assert!(app.is_applying() && app.folder.path != elsewhere);
    });
    ui.wait();
    ui.wait();
    assert!(ui.app().folder.path.ends_with("Elsewhere") && ui.has("Documents/Invoice March.pdf"));
}

#[test]
fn sorting_automatically_is_off_until_switched_on() {
    let mut ui = Ui::open();
    assert!(!ui.app().watched.contains(&ui.downloads));
    ui.click("automatic");
    assert!(ui.app().watched.contains(&ui.downloads));
    ui.click("automatic");
    assert!(!ui.app().watched.contains(&ui.downloads));
}

#[test]
fn an_unreadable_folder_says_so() {
    let mut ui = Ui::open();
    let missing = ui.downloads.join("missing");
    ui.rt.update(move |app, _| app.open_folder(missing));
    ui.wait();
    assert!(ui.sees("error") && ui.sees("try-again"));
}

#[test]
fn a_project_opens_only_on_purpose() {
    let mut ui = Ui::new();
    ui.rt.update(|app, _| scenes::project(app));
    ui.wait();
    assert!(ui.sees("closed") && !ui.sees("apply") && !ui.sees("automatic"));
    ui.click("anyway");
    assert!(!ui.sees("closed") && ui.sees("apply"));
    let site = ui.app().folder.path.clone();
    ui.rt.update(move |app, _| {
        app.remove_folder(&site);
        app.open_folder(site);
    });
    ui.wait();
    assert!(ui.sees("closed"), "removing the folder forgets the choice");
}

#[test]
fn replacing_a_demo_removes_its_temporary_home() {
    let mut app = scenes::demo();
    let home = app.scene_home.as_ref().unwrap().path().to_owned();
    assert!(home.exists());
    scenes::open(&mut app);
    assert!(!home.exists());
    assert!(app.home.exists());
}

#[test]
fn every_control_has_a_name_for_screen_readers() {
    use rune::a11y::Role;
    let windows = scenes::ALL.iter().flat_map(|scene| [(scene, view as fn(&_, &mut _) -> _), (scene, arrivals::view)]);
    for ((scene, prepare), view) in windows {
        let mut ui = Ui::showing(scenes::demo(), view);
        ui.rt.update(|app, _| prepare(app));
        ui.wait();
        for (_, node) in &ui.rt.accessibility_tree().nodes {
            if matches!(node.role(), Role::Button | Role::CheckBox | Role::TextInput) {
                let named = node.label().is_some_and(|label| !label.is_empty()) || !node.labelled_by().is_empty();
                assert!(named, "{scene}: a {:?} has no name: {node:?}", node.role());
            }
        }
    }
}

#[test]
fn a_new_version_offers_a_restart() {
    let mut ui = Ui::new();
    ui.click("settings");
    // It is below the version, at the end of the page.
    ui.rt.update(|_, tx| tx.scroll_into_view("update-automatically"));
    ui.wait();
    ui.click("update-automatically");
    assert!(ui.app().settings.no_updates);
    ui.click("update-automatically");
    assert!(!ui.app().settings.no_updates && !ui.sees("restart-to-update"));

    ui.rt.update(|app, _| app.updates.status = Status::Ready("99.0.0".into()));
    ui.wait();
    assert!(ui.sees("restart-to-update"));
}

#[test]
fn an_update_on_its_way_shows_how_far_it_is() {
    let mut ui = Ui::new();
    assert!(!ui.sees("updating"));
    ui.rt.update(|app, _| app.updates.status = Status::Downloading("99.0.0".into(), Some(40)));
    ui.wait();
    ui.click("updating");
    assert!(ui.app().page == Page::Settings && ui.sees("update-progress"));
    assert_eq!(ui.app().updates.describe(), "Downloading Sorta 99.0.0… 40%");

    ui.rt.update(|app, _| app.updates.status = Status::Ready("99.0.0".into()));
    ui.wait();
    assert!(!ui.sees("updating") && !ui.sees("update-progress") && ui.sees("restart-to-update"));
}

#[test]
fn the_keyboard_does_what_the_buttons_do() {
    let mut ui = Ui::open();
    ui.shortcut(Key::Command('3'));
    assert_eq!(ui.app().page, Page::History);
    ui.shortcut(Key::Command(','));
    assert!(ui.app().page == Page::Settings && ui.sees("show-shortcuts"));
    ui.click("show-shortcuts");
    assert!(ui.sees("shortcuts"));
    ui.shortcut(Key::Command('2'));
    ui.type_in("ignore", "*.sketch");
    ui.shortcut(Key::Command('1'));
    assert_eq!(ui.app().page, Page::Folder);
    assert_eq!(
        ui.app().rules.document.as_ref().unwrap().config.ignore.last().unwrap(),
        "*.sketch",
        "typing isn't lost"
    );

    let open = ui.app().sidebar.is_open();
    ui.rt.key(KeyEvent {
        key: Key::Command('b'),
        mods: Mods { cmd: true, ctrl: cfg!(not(target_os = "macos")), shift: true, ..Mods::NONE },
    });
    ui.wait();
    assert_ne!(ui.app().sidebar.is_open(), open);

    ui.shortcut(Key::Enter);
    assert!(!ui.has("beach.jpg") && ui.sees("undo"));
    ui.shortcut(Key::Command('z'));
    assert!(ui.has("beach.jpg"));
}

#[test]
fn shortcuts_stay_out_of_dialogs_and_text() {
    let mut ui = Ui::open();
    ui.shortcut(Key::Command('n'));
    assert!(ui.sees("rule-save") && ui.app().page == Page::Folder);
    ui.shortcut(Key::Enter);
    ui.shortcut(Key::Command('3'));
    assert!(ui.has("beach.jpg") && ui.app().page == Page::Folder, "the rule comes first");
    ui.press(Key::Escape);
    assert!(!ui.sees("rule-save"));

    ui.start(scenes::clean_names);
    ui.click("remove-act:clean");
    ui.act("replace");
    ui.type_keys("Invoice");
    ui.type_in("rule-with", "Bill");
    ui.look();
    ui.shortcut(Key::Enter);
    assert!(ui.has("Bill March.pdf"), "right from the field");
    ui.start(scenes::clean_names);
    ui.click("remove-act:clean");
    ui.act("replace");
    ui.type_keys("later");
    for _ in 0..5 {
        ui.shortcut(Key::Command('z'));
    }
    assert!(ui.has("Bill March.pdf"), "that was about the text");
}

#[test]
fn the_first_launch_has_no_way_around_it() {
    let mut ui = Ui::with(scenes::first_launch());
    for key in ['1', '4', '5', 'n', ','] {
        ui.shortcut(Key::Command(key));
    }
    assert!(matches!(ui.app().page, Page::Setup(_)) && !ui.sees("rule-save"));
}

#[test]
fn every_shortcut_is_its_own() {
    let labels: std::collections::HashSet<_> = Command::ALL.map(Command::label).into_iter().collect();
    assert_eq!(labels.len(), Command::ALL.len());
    assert!(!shortcuts::menu(false).is_empty());
}

#[test]
fn a_toast_goes_by_itself_and_undo_still_works() {
    let mut ui = Ui::open();
    let pass = |ui: &mut Ui, seconds: f64| {
        ui.rt.update(|app, tx| {
            app.tick(tx);
        });
        ui.rt.frame(seconds);
        ui.rt.update(|app, tx| {
            app.tick(tx);
        });
        ui.wait();
    };
    ui.click("apply");
    pass(&mut ui, 5.0);
    let list = ui.rt.find("open:unmatched").unwrap();
    assert!(ui.sees("undo"));
    // It stays under the pointer, and the time starts over after that.
    let (x, y) = ui.rt.find("done").unwrap();
    ui.rt.pointer_move(x, y);
    pass(&mut ui, 20.0);
    assert!(ui.sees("undo"));
    ui.rt.pointer_move(5.0, 5.0);
    ui.wait();
    pass(&mut ui, 5.0);
    assert!(ui.sees("undo"));
    pass(&mut ui, 5.0);
    assert!(!ui.sees("undo") && !ui.sees("done"));
    assert_eq!(ui.rt.find("open:unmatched").unwrap(), list, "it never moved the list");
    ui.shortcut(Key::Command('z'));
    assert!(ui.has("beach.jpg") && ui.sees("done"));
}

/// Goes on by some seconds, a frame at a time.
fn play(ui: &mut Ui, seconds: f64) {
    for _ in 0..(seconds / FRAME) as usize {
        ui.rt.update(|app, tx| {
            app.tick(tx);
        });
        ui.rt.frame(FRAME);
    }
}

#[test]
fn files_slip_into_the_folders_of_the_list_and_nothing_waits_for_it() {
    let mut ui = Ui::open();
    ui.click("open:to:Documents");
    ui.click("apply");
    assert!(ui.has("Images/beach.jpg"), "they have moved before it starts");
    play(&mut ui, 0.2);
    assert!(ui.sees("show") && ui.sees("undo"));

    // Undo works in the middle of it, and ends it.
    ui.click("undo");
    assert!(ui.has("beach.jpg") && !ui.sees("show") && ui.app().folder.show.is_none());

    ui.click("apply");
    play(&mut ui, 0.1);
    ui.click("show");
    assert!(!ui.sees("show"), "a press ends it");

    ui.shortcut(Key::Command('z'));
    ui.click("apply");
    play(&mut ui, 1.4);
    assert!(!ui.sees("show") && ui.sees("undo") && ui.sees("open:unmatched"));
}

#[test]
fn the_show_begins_where_the_list_is_and_is_short_for_any_number_of_files() {
    let mut ui = Ui::new();
    for i in 0..1000 {
        std::fs::write(ui.downloads.join(format!("{i:04}.pdf")), i.to_string()).unwrap();
    }
    ui.click(&format!("folder:{}", ui.downloads.display()));
    ui.click("open:to:Documents");
    let (x, y) = ui.rt.find("list").unwrap();
    ui.rt.wheel(x, y, -50.0);
    ui.wait();
    let (_, folder) = ui.rt.find("open:to:Documents").unwrap();
    let (_, file) = ui.rt.find("file:0003.pdf").unwrap();
    let top = ui.app().stage[1];
    ui.click("apply");
    let show = ui.app().folder.show.as_ref().unwrap();
    let is_at = |y: f32| show.lines.iter().any(|line| (line.offset.get()[1] + top - y).abs() < 1.0);
    assert!(is_at(folder) && is_at(file), "every line stays where it was");
    assert!(show.lines.len() < 40 && show.cards.len() <= 4 * 6 && show.duration() < 1.3);
    play(&mut ui, 1.4);
    assert!(!ui.sees("show") && ui.has("Documents/0999.pdf"));
}

#[test]
fn there_is_no_show_with_less_motion() {
    let mut ui = Ui::open();
    ui.rt.set_system_reduced_motion(true);
    ui.wait();
    ui.click("apply");
    assert!(ui.has("Images/beach.jpg") && ui.sees("done") && ui.app().folder.show.is_none());
}

#[test]
fn extra_copies_slide_into_the_file_that_is_kept() {
    let mut ui = Ui::open();
    ui.start(scenes::find_copies);
    ui.click("rule-once");
    let show = ui.app().folder.show.as_ref().unwrap();
    let flying = show.lines.iter().filter(|line| line.flies).count();
    assert!(flying == show.cards.len() && show.lines.iter().all(|line| !line.catches), "each from its own line");
    play(&mut ui, 0.2);
    assert!(ui.sees("show") && ui.sees("done"));
    play(&mut ui, 1.4);
    assert!(!ui.sees("show") && ui.sees("apply"));
}

#[test]
fn new_names_take_the_place_of_the_old_ones() {
    let mut ui = Ui::new();
    for name in ["Report (1).pdf", "Notes copy.txt", "Plain.txt"] {
        std::fs::write(ui.downloads.join(name), name).unwrap();
    }
    ui.click(&format!("folder:{}", ui.downloads.display()));
    ui.start(scenes::clean_names);
    ui.click("rule-once");
    assert!(ui.has("Report.pdf") && ui.has("Notes.txt"));
    let show = ui.app().folder.show.as_ref().unwrap();
    let turns = |line: &&show::Line| matches!(&line.content, show::Content::Rename { turn: Some(_), .. });
    let count = show.lines.iter().filter(turns).count();
    assert!(count >= 2 && show.cards.is_empty(), "nothing flies, the names do it all");
    play(&mut ui, 1.5);
    assert!(!ui.sees("show") && ui.sees("apply"), "the list is back");
}

#[test]
fn a_toast_with_something_to_read_stays_until_it_is_closed() {
    let mut ui = Ui::open();
    ui.rt.update(|app, _| {
        let mut done = crate::finished::Finished::new("Moved 2 files");
        done.detail = Some("One thing to read.".into());
        app.folder.finished = Some(done);
    });
    ui.wait();
    ui.rt.update(|app, tx| {
        app.tick(tx);
    });
    ui.rt.frame(60.0);
    ui.rt.update(|app, tx| {
        app.tick(tx);
    });
    ui.wait();
    assert!(ui.sees("done"));
    ui.click("close-message");
    assert!(!ui.sees("done"));
}

#[test]
fn a_file_is_dragged_to_another_folder() {
    let mut ui = Ui::open();
    ui.click("open:to:Images");
    assert_eq!(ui.goes_to("beach.jpg"), Some("Images"));
    ui.drag("file:beach.jpg", "to:Documents", |ui| {
        let folder = &ui.app().folder;
        assert_eq!(folder.dragged.as_deref(), Some("beach.jpg"));
        assert_eq!(folder.over, Some(("to:Documents".into(), "Documents".into())));
    });
    assert_eq!(ui.goes_to("beach.jpg"), Some("Documents"));
    assert_eq!(ui.goes_to("beach (1).jpg"), Some("Images"));
    assert!(ui.app().folder.dragged.is_none() && ui.app().folder.over.is_none());
    assert!(ui.has("beach.jpg"), "nothing moves before the button is pressed");

    // The last choice is taken back first.
    ui.shortcut(Key::Text("z".into()));
    assert_eq!(ui.goes_to("beach.jpg"), Some("Images"));

    // A file without a rule can be put somewhere too, onto another file in there.
    ui.click("open:unmatched");
    ui.drag("file:beach.jpg", "to:Documents", |_| {});
    ui.drag("unmatched:poster-draft.psd", "file:IMG_2042.HEIC", |_| {});
    assert_eq!(ui.goes_to("poster-draft.psd"), Some("Images"));
    ui.click("apply");
    assert!(ui.has("Documents/beach.jpg") && ui.has("Images/poster-draft.psd") && ui.has("Images/beach (1).jpg"));
    ui.shortcut(Key::Text("z".into()));
    assert!(ui.has("beach.jpg") && ui.has("poster-draft.psd"));
    assert_eq!(ui.goes_to("beach.jpg"), Some("Images"), "it was only for that move");
}

#[test]
fn an_old_wait_becomes_part_of_the_rules() {
    let ui = Ui::open();
    let (sorta, folder) = (ui.app().sorta.clone(), ui.app().settings.folders[0].path.clone());
    let mut settings = crate::settings::Settings::load(sorta.data_dir(), None);
    settings.folders = ui.app().settings.folders.clone();
    settings.wait = 5 * 60;
    settings.save(sorta.data_dir()).expect("settings are saved");
    let mut app = App::new(sorta.clone(), None);
    let started = std::time::Instant::now();
    while app.settings.wait != 0 {
        assert!(started.elapsed().as_secs() < 20, "the rules never got it");
        std::thread::sleep(std::time::Duration::from_millis(10));
        app.receive();
    }
    let rules = sorta.config(Some(&folder), &sorta_core::Rules::Automatic).unwrap().config.rules;
    assert!(rules.iter().all(|rule| rule.only_if.unused_for.unwrap().to_string() == "5 minutes"));
}

#[test]
fn a_drag_can_be_given_up() {
    let mut ui = Ui::open();
    ui.click("open:to:Images");
    ui.drag("file:beach.jpg", "to:Documents", |ui| ui.press(Key::Escape));
    assert_eq!(ui.goes_to("beach.jpg"), Some("Images"));
    ui.drag("file:beach.jpg", "history", |_| {});
    assert_eq!((ui.goes_to("beach.jpg"), ui.app().page), (Some("Images"), Page::Folder));
    assert!(ui.app().folder.dragged.is_none() && !ui.app().can_unchoose());
}

#[test]
fn a_dragged_file_never_replaces_another() {
    let mut ui = Ui::new();
    std::fs::write(ui.downloads.join("Documents/beach.jpg"), "another one").unwrap();
    ui.click(&format!("folder:{}", ui.downloads.display()));
    ui.click("open:to:Images");
    ui.drag("file:beach.jpg", "to:Documents", |_| {});
    assert_eq!(ui.goes_to("beach.jpg"), Some("Documents"));
    ui.click("apply");
    assert!(ui.has("Documents/beach 2.jpg"));
    assert_eq!(std::fs::read_to_string(ui.downloads.join("Documents/beach.jpg")).unwrap(), "another one");
}

#[test]
fn the_keyboard_previews_a_file_and_chooses_its_folder() {
    let mut ui = Ui::open();
    ui.click("open:to:Images");
    ui.click("file:beach copy.jpg");
    ui.press(Key::Down);
    assert_eq!(ui.app().current_file(), Some("beach.jpg"));
    ui.press(Key::Enter);
    let left_out = |ui: &Ui| ui.app().folder.left_out.contains("beach.jpg");
    assert!(left_out(&ui));

    ui.type_keys(" ");
    if cfg!(target_os = "macos") {
        assert_eq!(ui.rt.take_quick_look_requests().len(), 1);
    } else {
        ui.wait_for("look-picture");
        ui.type_keys(" ");
        assert!(ui.app().look.is_none());
        assert_eq!(ui.app().current_file(), Some("beach.jpg"));
    }

    let keys = Mods { cmd: true, ctrl: cfg!(not(target_os = "macos")), shift: true, ..Mods::NONE };
    ui.rt.key(KeyEvent { key: Key::Text("m".into()), mods: keys });
    ui.wait();
    assert!(ui.sees("menu:to:Documents") && !ui.sees("menu:to:Images"));
    // It starts at Preview. Below Open and Show, Archives is the first folder.
    for key in [Key::Down, Key::Down, Key::Down, Key::Down, Key::Enter] {
        ui.press(key);
    }
    assert_eq!(ui.goes_to("beach.jpg"), Some("Documents"));
    assert!(!left_out(&ui));
    assert!(ui.app().folder.menu.is_none());
    assert_eq!(ui.app().current_file(), Some("beach copy.jpg"), "the next line is up");
}

/// Clicks a line with these keys held.
fn click_with(ui: &mut Ui, key: &str, mods: Mods) {
    ui.rt.physical_input(PhysicalInput::Modifiers(mods));
    ui.click(key);
    ui.rt.physical_input(PhysicalInput::Modifiers(Mods::NONE));
}

#[test]
fn several_files_are_selected_and_moved_together() {
    let mut ui = Ui::open();
    ui.click("open:to:Images");
    let shown = ui.app().marked_files();
    assert!(shown.is_empty());
    let ticked = ui.app().selected();
    let command = Mods { cmd: true, ctrl: cfg!(not(target_os = "macos")), ..Mods::NONE };

    ui.click("file:beach.jpg");
    assert_eq!(ui.app().marked_files(), ["beach.jpg"]);
    click_with(&mut ui, "file:IMG_2042.HEIC", Mods { shift: true, ..Mods::NONE });
    let range = ui.app().marked_files();
    assert!(range.len() > 2, "{range:?}");
    assert!(range.contains(&"beach.jpg".to_owned()) && range.contains(&"IMG_2042.HEIC".to_owned()), "{range:?}");
    assert_eq!(ui.app().selected(), ticked, "selecting doesn't tick");

    click_with(&mut ui, "file:beach.jpg", command);
    assert!(!ui.app().marked_files().contains(&"beach.jpg".to_owned()));
    click_with(&mut ui, "file:beach.jpg", command);
    assert_eq!(ui.app().marked_files(), range);

    // The box of a line ticks, and leaves the selection alone.
    ui.click("check:beach.jpg");
    assert_eq!(ui.app().marked_files(), range);
    assert_eq!(ui.app().selected(), ticked - 1);
    ui.click("check:beach.jpg");

    // Dragging one of them takes all of them, and one undo brings all of them back.
    ui.drag("file:beach.jpg", "to:Documents", |_| {});
    for file in &range {
        assert_eq!(ui.goes_to(file), Some("Documents"), "{file}");
    }
    assert!(ui.app().folder.marked.is_empty());
    ui.shortcut(Key::Text("z".into()));
    for file in &range {
        assert_eq!(ui.goes_to(file), Some("Images"), "{file}");
    }
    assert!(!ui.app().can_unchoose());

    // A file outside the selection goes alone.
    ui.click("file:beach copy.jpg");
    ui.drag("file:beach.jpg", "to:Documents", |_| {});
    assert_eq!((ui.goes_to("beach.jpg"), ui.goes_to("beach copy.jpg")), (Some("Documents"), Some("Images")));
}

#[test]
fn the_keyboard_selects_several_files_and_sends_them() {
    let mut ui = Ui::open();
    ui.click("open:to:Images");
    ui.click("file:beach copy.jpg");
    let shift = Mods { shift: true, ..Mods::NONE };
    ui.rt.key(KeyEvent { key: Key::Down, mods: shift });
    ui.wait();
    assert_eq!(ui.app().marked_files(), ["beach copy.jpg", "beach.jpg"]);
    assert_eq!(ui.app().current_file(), Some("beach.jpg"));
    ui.press(Key::Escape);
    assert!(ui.app().folder.marked.is_empty());

    ui.rt.key(KeyEvent { key: Key::Up, mods: shift });
    ui.wait();
    assert_eq!(ui.app().marked_files(), ["beach copy.jpg", "beach.jpg"]);
    let keys = Mods { cmd: true, ctrl: cfg!(not(target_os = "macos")), shift: true, ..Mods::NONE };
    ui.rt.key(KeyEvent { key: Key::Text("m".into()), mods: keys });
    ui.wait();
    assert!(ui.sees("menu:to:Documents") && !ui.sees("menu:open") && !ui.sees("menu:show"));
    ui.click("menu:to:Documents");
    assert_eq!((ui.goes_to("beach.jpg"), ui.goes_to("beach copy.jpg")), (Some("Documents"), Some("Documents")));

    // Going on with a plain arrow lets go of the selection.
    ui.click("file:IMG_2042.HEIC");
    ui.press(Key::Up);
    assert!(ui.app().folder.marked.is_empty());
}

#[test]
fn broken_pictures_and_big_folders_do_not_hold_anything_up() {
    let mut ui = Ui::new();
    for i in 0..3000 {
        let ending = ["jpg", "png", "gif", "webp", "heic", "svg", "bmp", "ico"][i % 8];
        std::fs::write(ui.downloads.join(format!("a{i:04}.{ending}")), [0xFF, 0xD8, 0xFF, i as u8]).unwrap();
    }
    ui.click(&format!("folder:{}", ui.downloads.display()));
    ui.click("open:to:Images");
    let start = Instant::now();
    let (x, y) = ui.rt.find("list").unwrap();
    for _ in 0..60 {
        ui.rt.wheel(x, y, -400.0);
        ui.rt.frame(FRAME);
    }
    assert!(!ui.sees("file:a0000.jpg"), "it scrolled");
    while ui.app().pictures.is_busy() {
        assert!(start.elapsed() < Duration::from_secs(60), "the pictures never came");
        ui.wait();
    }
    assert!(ui.sees("apply"));
}

#[test]
fn each_rule_says_whether_it_includes_subfolders() {
    let mut ui = Ui::open();
    std::fs::create_dir(ui.downloads.join("Trip")).unwrap();
    std::fs::write(ui.downloads.join("Trip/lamp.jpg"), "x").unwrap();
    assert!(!ui.sees("subfolders"), "not on the page for sorting");
    ui.rt.update(|app, _| app.preview());
    ui.wait();
    assert_eq!(ui.goes_to("Trip/lamp.jpg"), None);

    ui.open_rules();
    ui.click("add-rule");
    ui.ask("Name", "lamp");
    ui.type_in("rule-folder", "Lamps");
    ui.wait_for_files(&["lamp.jpg"]);
    ui.click("rule-subfolders");
    ui.wait_for_files(&[]);
    ui.click("rule-subfolders");
    ui.wait_for_files(&["lamp.jpg"]);
    ui.click("rule-save");
    ui.click(&format!("folder:{}", ui.downloads.display()));
    assert_eq!(ui.goes_to("Trip/lamp.jpg"), Some("Lamps"));
    assert!(ui.app().rules.document.as_ref().is_none_or(|document| !document.config.rules[1].subfolders));
}

#[test]
fn a_folder_that_included_subfolders_does_so_in_each_rule() {
    let ui = Ui::open();
    let sorta = ui.app().sorta.clone();
    let mut settings = ui.app().settings.clone();
    settings.folders[0].subfolders = true;
    settings.save(sorta.data_dir()).unwrap();
    let mut app = App::new(sorta.clone(), None);
    let start = Instant::now();
    while app.settings.folders[0].subfolders {
        assert!(start.elapsed().as_secs() < 10, "the rules never got it");
        app.receive();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let subfolders = |i: usize| {
        let config = sorta.config(Some(&settings.folders[i].path), &sorta_core::Rules::Automatic).unwrap().config;
        config.rules.iter().map(|rule| rule.subfolders).collect::<Vec<_>>()
    };
    assert!(subfolders(0).iter().all(|on| *on) && subfolders(1).iter().all(|on| !on));
    let saved = crate::settings::Settings::load(sorta.data_dir(), None);
    assert!(!saved.folders[0].subfolders, "only once");
}

#[test]
fn a_folder_of_the_sidebar_can_have_another_icon() {
    let mut ui = Ui::open();
    let row = format!("folder:{}", ui.downloads.display());
    let press = |ui: &mut Ui| {
        let (x, y) = ui.rt.find(&row).expect("the folder");
        ui.rt.secondary_down(x, y);
        ui.rt.secondary_up(x, y);
        ui.wait();
    };
    press(&mut ui);
    assert!(ui.rt.state.folder_menu.is_some(), "the press was heard");
    ui.click("folder:icon");
    ui.type_keys("trip");
    ui.wait();
    assert!(ui.sees("icon:travel") && !ui.sees("icon:work"), "the search leaves what it finds");
    ui.rt.update(|app, _| app.icon_search = Default::default());
    ui.wait();
    ui.click("icon:work");
    ui.click("color:green");
    let data = ui.rt.state.sorta.data_dir().to_owned();
    let saved = |data: &Path| {
        let folder = crate::settings::Settings::load(data, None).folders[0].clone();
        (folder.icon, folder.color)
    };
    assert_eq!(saved(&data), (Some("work".into()), Some("green".into())));
    ui.click("usual-icon");
    assert_eq!(saved(&data), (None, None));
    assert!(!ui.sees("icon:work"), "going back closes it");
}

#[test]
fn files_that_are_read_fill_in_while_the_others_can_already_move() {
    let mut ui = Ui::open();
    let downloads = ui.downloads.clone();
    std::fs::write(downloads.join("letter.txt"), "account statement").unwrap();
    let rules =
        "rules:\n  - {folder: Bank, keywords: [.txt], text: [statement]}\n  - {folder: Images, keywords: [.png, .jpg]}";
    let request = sorta_core::Request {
        root: downloads.clone(),
        rules: sorta_core::Rules::Text(rules.into()),
        quick: true,
        ..Default::default()
    };
    let shown = std::sync::Mutex::new(Vec::new());
    let sorta = sorta_core::Sorta::new(downloads.parent().unwrap().join("steps"));
    let full = crate::state::plan_in_steps(&sorta, request, &Default::default(), |plan| {
        shown.lock().unwrap().push(plan);
    })
    .unwrap();
    assert!(full.pending.is_empty());
    assert!(full.operations.iter().any(|op| op.destination == "Bank/letter.txt"));
    let first = shown.into_inner().unwrap().remove(0);
    assert_eq!(first.pending, ["letter.txt"]);

    ui.rt.update(|app, _| {
        app.folder.work = Some(crate::state::Work::new("Reading inside 1 file…".into()).0);
        app.folder.plan = Some(first);
        app.toggle_group("pending");
    });
    ui.rt.frame(FRAME);
    assert!(ui.sees("pending:letter.txt"), "the file that isn't read yet has its own line");
    assert!(ui.app().is_reading() && ui.app().is_ready());
}

#[test]
fn appearance_is_chosen_in_settings() {
    let mut ui = Ui::open();
    ui.click("settings");
    ui.click("theme:light");
    let settings = crate::settings::Settings::load(ui.rt.state.sorta.data_dir(), None);
    assert_eq!(settings.theme, crate::settings::Theme::Light);
}

#[test]
fn the_accent_color_is_chosen_in_settings() {
    let saved = |ui: &Ui| crate::settings::Settings::load(ui.rt.state.sorta.data_dir(), None).accent;
    let mut ui = Ui::open();
    ui.click("settings");
    ui.click("accent:green");
    assert_eq!(saved(&ui).as_deref(), Some("green"));
    ui.click("accent:system");
    assert_eq!(saved(&ui).as_deref(), Some("system"));
    ui.click("accent:blue");
    assert_eq!(saved(&ui), None, "Sorta's own color needs no saving");
}

#[test]
fn the_app_icon_is_chosen_in_settings() {
    let mut ui = Ui::open();
    ui.click("settings");
    let saved = |ui: &Ui| crate::settings::Settings::load(ui.rt.state.sorta.data_dir(), None).app_icon;
    ui.click("app-icon:paper");
    assert_eq!(saved(&ui).as_deref(), Some("paper"));
    ui.click("app-icon:blue");
    assert_eq!(saved(&ui), None);
    assert_eq!(crate::app_icon::of(Some("from a later version")).key, "blue");
}

#[test]
fn an_accent_color_can_be_read_in_both_looks() {
    use crate::view::accent;
    let yellow = rune::Color::srgb(0xffcc00);
    let keys = accent::CHOICES.iter().map(|&(key, ..)| key).chain([accent::SYSTEM, "from a later version"]);
    for (key, dark) in keys.flat_map(|key| [(key, false), (key, true)]) {
        let mut k = rune_kit::Kit::neutral(dark);
        let color = accent::color(Some(key), yellow, dark);
        accent::apply(&mut k, color);
        let (a, b) = (k.c.text_accent.luminance() + 0.05, k.c.bg_base.luminance() + 0.05);
        assert!(a.max(b) / a.min(b) > 3.9, "{key} words, dark: {dark}");
        assert_eq!(k.c.bg_accent, color);
    }
    assert_ne!(accent::mark(yellow), rune::Color::WHITE);
}

#[test]
fn drawn_folders_take_the_accent_color() {
    use crate::view::{accent, objects};
    let usual = &objects::FOLDER;
    accent::draw_in(rune::tok::accent(0, false));
    assert!(std::ptr::eq(accent::tinted(usual), usual), "Sorta's blue is drawn as it always was");
    accent::draw_in(rune::tok::accent(4, false));
    let green = accent::tinted(usual);
    assert!(!green.body.contains("#174a99") && !green.body.contains("#4292f5"), "{}", green.body);
    assert!(std::ptr::eq(accent::tinted(usual), green), "a color is drawn once");
    let [_, a, _, _] = accent::shade(0x1f6fe5).to_oklab();
    assert!(a < -0.05, "a blue turns green");
}

#[test]
fn folders_of_the_sidebar_change_places() {
    let mut ui = Ui::open();
    let order = |ui: &Ui| {
        let folders = &crate::settings::Settings::load(ui.rt.state.sorta.data_dir(), None).folders;
        folders.iter().map(|folder| folder.path.clone()).collect::<Vec<_>>()
    };
    let downloads = ui.downloads.clone();
    let desktop = ui.app().settings.folders[1].path.clone();
    let row = |folder: &std::path::Path| format!("folder:{}", folder.display());

    let (from, to) = (ui.rt.find(&row(&desktop)).unwrap(), ui.rt.find(&row(&downloads)).unwrap());
    ui.rt.pointer_move(from.0, from.1);
    ui.rt.pointer_down(from.0, from.1);
    ui.rt.frame(FRAME);
    for step in 1..=5 {
        ui.rt.pointer_move(from.0, from.1 + (to.1 - 8.0 - from.1) * step as f32 / 5.0);
        ui.rt.frame(FRAME);
    }
    ui.rt.pointer_up(from.0, to.1 - 8.0);
    ui.wait();
    assert_eq!(order(&ui), [desktop.clone(), downloads.clone()]);

    // From the keyboard, the row that has its attention is the folder on screen.
    ui.click(&row(&desktop));
    let moved = row(&desktop);
    ui.rt.update(move |_, tx| tx.focus(moved, true));
    ui.wait();
    for (key, first) in [(Key::Down, &downloads), (Key::Up, &desktop)] {
        ui.rt.key(KeyEvent { key, mods: Mods { alt: true, ..Mods::NONE } });
        ui.wait();
        assert_eq!(&order(&ui)[0], first, "it keeps the focus");
    }
    // A press that doesn't move still opens the folder.
    ui.click(&row(&downloads));
    assert_eq!(ui.app().folder.path, downloads);
}

#[test]
fn a_fast_folder_switch_draws_only_the_new_list_at_the_top() {
    let mut app = scenes::demo();
    let reports = app.home.join("Reports");
    let receipts = app.home.join("Receipts");
    for (path, name) in [(&reports, "Report"), (&receipts, "Receipt")] {
        std::fs::create_dir(path).unwrap();
        let mut rules = String::from("rules:\n");
        for i in 1..=48 {
            let file = format!("file-{i:02}");
            std::fs::write(path.join(format!("{file}.probe")), "fixture").unwrap();
            rules.push_str(&format!("  - {{folder: '{name} {i:02}', keywords: [{file}]}}\n"));
        }
        app.sorta.give_own_rules(path, &sorta_core::Rules::Text(rules)).unwrap();
    }
    app.still.set(true);
    app.open_folder(reports);
    app.settle();
    let mut ui = Ui::sized(app, view, (940.0, 640.0));
    assert!(ui.sees("open:to:Report 01"));
    let (x, y) = ui.rt.find("list").unwrap();
    ui.rt.wheel(x, y, -700.0);
    ui.wait();
    assert!(!ui.sees("open:to:Report 01"));

    // The new preview is ready before Rune draws a loading frame.
    ui.rt.update(move |app, _| {
        app.still.set(true);
        app.open_folder(receipts);
        app.settle();
    });
    ui.rt.frame(FRAME);
    assert!(ui.sees("to:Receipt 01"));
    let text = ui.rt.elements();
    assert!(text.iter().any(|el| el.text.as_deref() == Some("Receipt 01") && el.opacity >= 0.99));
    assert!(!text.iter().any(|el| el.opacity > 0.0 && el.text.as_deref().is_some_and(|t| t.starts_with("Report "))));
}

#[test]
fn renamed_files_are_sorted_again_only_if_someone_switches_it_on() {
    let mut ui = Ui::new();
    ui.click("settings");
    assert!(!ui.app().settings.sort_renamed);
    ui.click("sort-renamed");
    assert!(ui.app().settings.sort_renamed);
}

/// The window with Downloads, Desktop, Documents and Photos in the sidebar. Photos has no rules yet.
fn with_several_folders() -> Ui {
    let mut ui = Ui::new();
    ui.rt.update(|app, _| scenes::three_folders(app));
    ui.downloads = ui.app().settings.folders[0].path.clone();
    ui.wait();
    ui
}

#[test]
fn all_folders_show_the_names_that_will_be_applied() {
    let mut ui = with_several_folders();
    let out = ui.app().home.join("Shared");
    std::fs::create_dir_all(&out).unwrap();
    let path = out.to_string_lossy().replace('\\', "/");
    for folder in &ui.app().settings.folders {
        let rules = folder.path.join(".sorta/config");
        std::fs::create_dir_all(rules.parent().unwrap()).unwrap();
        std::fs::write(rules, format!("rules: [{{folder: '{path}', keywords: [.report]}}]")).unwrap();
        std::fs::write(folder.path.join("one.report"), "test").unwrap();
    }
    ui.click("all-folders");
    let destinations = |ui: &Ui| {
        ui.app()
            .all
            .parts
            .iter()
            .filter_map(|part| part.list.plan.as_ref()?.operations.first())
            .map(|op| op.destination.clone())
            .collect::<Vec<_>>()
    };
    assert!(destinations(&ui)[1].ends_with("/Shared/one 2.report"));
    ui.rt.update(|app, _| app.check_part(0, &[0]));
    assert!(destinations(&ui)[1].ends_with("/Shared/one.report"));
    let expected = destinations(&ui).into_iter().skip(1).collect::<Vec<_>>();
    ui.click("apply");
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), expected.len());
    for name in expected {
        assert!(std::path::Path::new(&name).exists(), "{name}");
    }
}

#[test]
fn all_folders_are_sorted_with_one_press_and_put_back() {
    let mut ui = with_several_folders();
    let home = ui.app().home.clone();
    ui.click("all-folders");
    assert!(ui.sees("apply") && ui.has("beach.jpg"), "looking moves nothing");
    let (invoice, shot) =
        (home.join("Documents/Invoice March.pdf"), home.join("Desktop/Screenshot 2026-12-11 at 08.02.png"));
    assert!(invoice.exists() && shot.exists());

    ui.click("apply");
    assert!(!ui.has("beach.jpg") && !invoice.exists() && !shot.exists());
    assert!(home.join("Documents/Documents/Invoice March.pdf").exists(), "by the folder's own rules, inside it");
    ui.click("undo");
    assert!(ui.has("beach.jpg") && invoice.exists() && shot.exists() && !ui.has("Images"));
    assert!(ui.app().folder.error.is_none());
}

#[test]
fn a_folder_that_is_gone_does_not_stop_the_others_from_going_back() {
    let mut ui = with_several_folders();
    let home = ui.app().home.clone();
    ui.click("all-folders");
    ui.click("apply");
    let (documents, away) = (home.join("Documents"), home.join("Away"));
    std::fs::rename(&documents, &away).unwrap();
    ui.click("undo");
    assert!(ui.has("beach.jpg"));
    assert!(away.join("Documents/Invoice March.pdf").exists(), "nothing happens to what can't be reached");
    let said = ui.app().history_note.clone().or_else(|| ui.app().folder.error.clone());
    let said = said.or_else(|| ui.app().folder.finished.as_ref().map(|done| done.sentence()));
    assert!(said.as_deref().is_some_and(|said| said.contains("Documents")), "{said:?}");
}

#[test]
fn copies_in_different_folders_go_once_the_user_says_which_folder_keeps_them() {
    let mut ui = with_several_folders();
    let home = ui.app().home.clone();
    let (mine, theirs) = (home.join("Documents/Invoice March.pdf"), ui.downloads.join("Invoice March.pdf"));
    ui.click("all-folders");
    ui.start(scenes::find_copies);
    assert_eq!(ui.app().rule.ready(), 3, "only the ones next to each other");
    ui.rt.update(move |app, _| app.keep_folder(Some(app.home.join("Documents"))));
    ui.look();
    assert_eq!(ui.app().rule.ready(), 5);
    ui.click("rule-once");
    assert!(mine.exists() && !theirs.exists() && !ui.has("beach copy.jpg"));
    ui.click("undo");
    assert!(mine.exists() && theirs.exists() && ui.has("beach copy.jpg"));
}

#[test]
fn files_found_in_all_folders_move_within_their_own_and_are_one_line_of_history() {
    let mut ui = with_several_folders();
    let home = ui.app().home.clone();
    ui.click("all-folders");
    ui.start(App::new_rule);
    ui.type_in("rule-search", "invoice");
    ui.press(Key::Enter);
    ui.click("rule-folder");
    ui.type_keys("Bills");
    ui.wait_for_files(&["Invoice April.pdf", "Invoice March.pdf", "Invoice March.pdf"]);
    ui.click("rule-once");
    assert!(ui.has("Bills/Invoice April.pdf") && home.join("Documents/Bills/Invoice March.pdf").exists());

    ui.history();
    let entries = &ui.app().entries;
    assert_eq!(entries.len(), 1, "one press is one line");
    let undo = format!("undo:{}", entries[0].key);
    ui.click(&undo);
    assert!(ui.has("Invoice April.pdf") && home.join("Documents/Invoice March.pdf").exists() && !ui.has("Bills"));
}

impl Ui {
    /// Opens the page that looks back, and waits for what it reads.
    fn look_back(&mut self) {
        self.click("go-back");
        self.rt.update(|app, _| app.settle_past());
        for _ in 0..40 {
            self.rt.frame(FRAME);
        }
    }

    fn moment(&self) -> usize {
        self.app().looking_back().expect("the page that looks back").at
    }

    /// The files that are drawn, by name.
    fn drawn(&self) -> Vec<String> {
        let back = self.app().looking_back().expect("the page that looks back");
        let shown = back.tiles.iter().filter_map(|tile| back.there(tile.item, back.at));
        let mut names: Vec<_> =
            shown.filter(|there| there.within.is_empty()).map(|there| there.name.to_owned()).collect();
        names.sort();
        names
    }
}

#[test]
fn looking_back_moves_nothing_until_the_button_is_pressed() {
    let mut ui = Ui::open();
    ui.click("apply");
    ui.look_back();
    assert_eq!(ui.moment(), 1, "it starts at now");
    assert!(!ui.drawn().contains(&"beach.jpg".to_owned()) && !ui.sees("put-back"));

    ui.press(Key::Left);
    assert_eq!(ui.moment(), 0);
    assert!(ui.drawn().contains(&"beach.jpg".to_owned()), "{:?}", ui.drawn());
    assert!(ui.has("Images/beach.jpg"), "only looking");
    ui.press(Key::Right);
    assert_eq!((ui.moment(), ui.sees("put-back")), (1, false));
    ui.press(Key::Home);
    ui.click("put-back");
    assert!(ui.has("beach.jpg") && !ui.has("Images"));
    assert!(ui.app().looking_back().is_none() && ui.sees("apply"), "back at the folder");

    // Its toast takes it back again.
    ui.click("undo");
    assert!(ui.has("Images/beach.jpg") && !ui.has("beach.jpg"));
    assert!(ui.app().folder.error.is_none(), "{:?}", ui.app().folder.error);
}

#[test]
fn the_slider_and_the_keys_that_leave_looking_back() {
    let mut ui = Ui::open();
    ui.click("apply");
    ui.shortcut(Key::Text("y".into()));
    ui.rt.update(|app, _| app.settle_past());
    ui.wait();
    let (x, y) = ui.rt.find("back-time").expect("a slider");
    ui.rt.pointer_down(x, y);
    ui.rt.pointer_move(10.0, y);
    ui.rt.pointer_up(10.0, y);
    ui.wait();
    assert_eq!(ui.moment(), 0, "dragged to the start");
    ui.press(Key::Escape);
    assert!(ui.app().looking_back().is_none() && ui.has("Images/beach.jpg"));

    // Another page and back is the folder as usual.
    ui.look_back();
    ui.click("settings");
    let key = format!("folder:{}", ui.downloads.display());
    ui.click(&key);
    assert!(ui.app().looking_back().is_none());
}

#[test]
fn only_the_files_that_fit_are_drawn_when_looking_back_over_thousands() {
    let mut ui = Ui::new();
    let folder = ui.downloads.with_file_name("Many");
    std::fs::create_dir(&folder).unwrap();
    for i in 0..3000 {
        std::fs::write(folder.join(format!("Scan {i:04}.pdf")), "").unwrap();
    }
    scenes::give_usual_rules(ui.app(), &folder);
    ui.rt.update(move |app, _| app.open_folder(folder));
    ui.wait();
    ui.click("apply");
    ui.look_back();
    ui.press(Key::Left);
    let back = ui.app().looking_back().unwrap();
    assert_eq!(back.goes, (3000, 0));
    let hidden = back.grid.more.map(|(count, _)| count);
    assert!(back.tiles.len() < 80 && hidden == Some(3000 - back.tiles.len()), "{} {hidden:?}", back.tiles.len());
    ui.click("more-files");
    let list = ui.app().looking_back().unwrap().list.as_ref().expect("the full list");
    assert_eq!(list.lines.len(), 3001, "one folder, which is open");
    assert!(ui.sees("show-less"));
    ui.click("show-less");
    assert!(ui.app().looking_back().unwrap().list.is_none());
}

#[test]
fn a_file_that_cannot_go_back_is_apart_and_the_full_list_has_every_file() {
    let mut ui = Ui::open();
    ui.click("apply");
    std::fs::write(ui.downloads.join("beach.jpg"), "another").unwrap();
    ui.look_back();
    ui.press(Key::Left);
    let back = ui.app().looking_back().unwrap();
    let cant = back.grid.cant.as_ref().expect("one can't go back");
    assert_eq!((cant.count, cant.why.as_deref()), (1, Some("another file now has its old name")));
    assert!(back.grid.rest.is_some() && ui.sees("cant-why") && ui.sees("rest"));
    let goes = back.goes.0;

    ui.rt.update(|app, _| app.see_all_of_the_past(true));
    ui.wait();
    let folders: Vec<_> = {
        let back = ui.app().looking_back().unwrap();
        let lines = &back.list.as_ref().unwrap().lines;
        assert!(matches!(lines.last(), Some(back::Line::File(_))), "those that can't come last, listed");
        lines.iter().filter_map(|line| matches!(line, back::Line::Folder(..)).then_some(line.clone())).collect()
    };
    let listed: usize = folders.iter().map(|line| if let back::Line::Folder(_, n) = line { *n } else { 0 }).sum();
    assert_eq!(listed, goes);
    for line in folders {
        let back::Line::Folder(name, _) = line else { continue };
        ui.click(&format!("past-from:{name}"));
    }
    let lines = &ui.app().looking_back().unwrap().list.as_ref().unwrap().lines;
    assert_eq!(lines.iter().filter(|line| matches!(line, back::Line::File(_))).count(), goes + 1);

    // Escape closes the list, and then the page.
    ui.press(Key::Escape);
    assert!(ui.app().looking_back().is_some_and(|back| back.list.is_none()));
    ui.press(Key::Escape);
    assert!(ui.app().looking_back().is_none());
}

#[test]
fn a_folder_that_nothing_happened_in_says_so() {
    let mut ui = Ui::open();
    ui.look_back();
    assert!(ui.sees("nothing-back"));
}

#[test]
fn going_back_in_one_folder_leaves_the_others_that_were_sorted_with_it() {
    let mut ui = with_several_folders();
    let home = ui.app().home.clone();
    ui.click("all-folders");
    ui.click("apply");
    assert!(!ui.has("go-back"), "a folder has a past of its own");
    let key = format!("folder:{}", ui.downloads.display());
    ui.click(&key);
    ui.look_back();
    ui.press(Key::Home);
    ui.click("put-back");
    assert!(ui.has("beach.jpg") && !ui.has("Images"));
    assert!(home.join("Documents/Documents/Invoice March.pdf").exists());
}

fn said(ui: &Ui) -> Vec<(Ask, String)> {
    ui.app().rule.lines.iter().map(|line| (line.ask, line.edit.text.clone())).collect()
}

fn wait_until(ui: &mut Ui, what: &str, done: impl Fn(&Ui) -> bool) {
    let start = Instant::now();
    while !done(ui) {
        assert!(start.elapsed().as_secs() < 10, "{what}");
        ui.wait();
    }
}

#[test]
fn a_sentence_fills_in_the_rule_while_it_is_typed() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("add-rule");
    ui.type_keys("pdfs with invoice in the name to Bills");
    assert!(!ui.app().rule.query.text.is_empty(), "it stays in the box while it is typed");
    assert_eq!(said(&ui), [(Ask::Type, ".pdf".to_owned()), (Ask::Name, "invoice".to_owned())]);
    assert_eq!(ui.app().rule.folder.text, "Bills");
    wait_until(&mut ui, "two files", |ui| ui.app().rule.ready() == 2);

    // The words take back what they said.
    for _ in 0.."to Bills".len() {
        ui.rt.key(KeyEvent { key: Key::Backspace, mods: Mods::default() });
        ui.rt.frame(FRAME);
    }
    ui.wait();
    assert_eq!(said(&ui).len(), 2);
    assert_eq!(ui.app().rule.folder.text, "");

    ui.type_keys("to Bills");
    ui.press(Key::Enter);
    assert!(ui.app().rule.query.text.is_empty(), "kept");
    assert_eq!(said(&ui).len(), 2);
    assert_eq!(ui.app().rule.folder.text, "Bills");
}

#[test]
fn a_sentence_with_a_word_that_isnt_known_keeps_nothing_by_itself() {
    let mut ui = Ui::open();
    ui.open_rules();
    let before = rule_folders(&ui);
    ui.click("add-rule");
    ui.type_keys("old pdfs to Art");
    assert_eq!(ui.app().rule.not_understood(), ["old"]);
    wait_until(&mut ui, "preview", |ui| ui.app().rule.is_fresh);
    assert_eq!(ui.app().rule.ready(), 0, "the word would be left out");
    ui.click("rule-save");
    assert_eq!(rule_folders(&ui), before);
    assert!(ui.app().rule.error.as_ref().is_some_and(|error| error.contains("old")));

    // Return keeps the rest, and the word stays in the box.
    ui.click("rule-search");
    ui.press(Key::Enter);
    assert_eq!(ui.app().rule.query.text, "old");
    ui.click("rule-save");
    assert_eq!(rule_folders(&ui), before);

    ui.click("rule-search");
    ui.press(Key::Escape);
    ui.click("rule-save");
    assert_eq!(rule_folders(&ui)[0], "Art");
}

#[test]
fn a_sentence_can_be_done_once() {
    let mut ui = Ui::open();
    ui.open_rules();
    let before = rule_folders(&ui);
    ui.click("add-rule");
    ui.type_keys("move pdfs with invoice in the name to Bills");
    wait_until(&mut ui, "two files", |ui| ui.app().rule.ready() == 2);
    ui.click("rule-once");
    wait_until(&mut ui, "moved", |ui| ui.has("Bills/Invoice April.pdf") && ui.has("Bills/Invoice March.pdf"));
    assert_eq!(rule_folders(&ui), before, "no rule is kept");
}

#[test]
fn a_change_by_hand_keeps_what_the_sentence_said() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("add-rule");
    ui.type_keys("pdfs to Bills");
    ui.type_in("rule-folder", " 2026");
    assert!(ui.app().rule.query.text.is_empty());
    assert_eq!(said(&ui), [(Ask::Type, ".pdf".to_owned())]);
    assert_eq!(ui.app().rule.folder.text, "Bills 2026");
}

#[test]
fn the_number_of_a_condition_can_be_dragged() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("add-rule");
    ui.type_keys("pdfs older than 30 days to Bills");
    let line = |ui: &Ui| ui.app().rule.lines.iter().position(|line| line.ask == Ask::OlderThan).unwrap();
    let age = |ui: &Ui| ui.app().rule.lines[line(ui)].edit.text.clone();
    let handle = format!("scrub-{}", ui.app().rule.lines[line(&ui)].key);
    let (x, y) = ui.rt.find(&handle).expect("a handle beside the age");
    ui.rt.pointer_down(x, y);
    ui.rt.pointer_move(x - 60.0, y);
    ui.wait();
    assert_eq!(age(&ui), "20 days");
    // Back again, before letting go.
    ui.rt.pointer_move(x + 6.0, y);
    ui.wait();
    ui.rt.pointer_up(x + 6.0, y);
    ui.wait();
    assert_eq!(age(&ui), "35 days");
    // It is a change by hand, so the sentence lets go of the rule.
    assert!(ui.app().rule.query.text.is_empty());
    ui.click(&handle);
    ui.press(Key::Left);
    assert_eq!(age(&ui), "30 days");
}

#[test]
fn a_folder_that_is_there_is_finished_with_tab() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("add-rule");
    ui.type_keys("pdfs to ima");
    let offered: Vec<_> = ui.app().rule.completions.iter().map(|one| one.word.clone()).collect();
    assert_eq!(offered, ["Images"]);
    ui.press(Key::Tab);
    assert_eq!(ui.app().rule.query.text, "pdfs to Images ");
    assert_eq!(ui.app().rule.folder.text, "Images");
    assert!(ui.app().rule.completions.is_empty());
}

#[test]
fn a_sentence_stays_in_the_box_whatever_its_files_are() {
    for words in
        ["pdfs to Bills", "images older than a week to Old", "music rename to date name", "empty folders to Trash"]
    {
        let mut ui = Ui::open();
        ui.open_rules();
        ui.click("add-rule");
        ui.type_keys(words);
        assert_eq!(ui.app().rule.query.text, words);
        assert!(!ui.app().rule.lines.is_empty());
    }
}

#[test]
fn a_rule_can_name_the_folder_that_it_is_for() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("add-rule");
    ui.type_keys("pdfs in Downloads to Bills");
    assert_eq!(ui.app().rule.folder.text, "Bills");
    assert!(ui.app().rule.is_said() && ui.app().rule.lines.len() == 1);
}

/// Opens the bar with its keys and types into it.
fn typed_in_bar(words: &str) -> Ui {
    let mut ui = Ui::open();
    ui.shortcut(Key::Text("k".into()));
    ui.type_keys(words);
    ui
}

#[test]
fn a_typed_sort_happens_once_on_return_and_can_be_undone() {
    let mut ui = typed_in_bar("move PDFs to Work");
    let (first, work) = (ui.downloads.join("Invoice April.pdf"), ui.downloads.join("Work/Invoice April.pdf"));
    assert!(ui.sees("jump-hit:Invoice April.pdf") && first.exists(), "nothing moves before Return");
    let rules = ui.app().sorta.config(Some(&ui.downloads), &sorta_core::Rules::Automatic).unwrap().config.rules.len();
    ui.press(Key::Enter);
    assert!(!ui.app().jump.open && work.exists() && !first.exists());
    let after = ui.app().sorta.config(Some(&ui.downloads), &sorta_core::Rules::Automatic).unwrap().config.rules.len();
    assert_eq!(after, rules, "no rule is saved");
    ui.shortcut(Key::Text("z".into()));
    assert!(first.exists() && !work.exists());
}

#[test]
fn a_file_that_is_left_out_of_a_typed_sort_stays() {
    let mut ui = typed_in_bar("move PDFs to Work");
    ui.click("jump-tick:Invoice April.pdf");
    ui.click("jump-go");
    assert!(ui.downloads.join("Invoice April.pdf").exists());
    assert!(ui.downloads.join("Work/Invoice March.pdf").exists());
}

#[test]
fn return_does_nothing_until_every_word_is_understood() {
    for words in ["don't move PDFs to Work", "move to Work", "move PDFs to Work and trash", "PDFs in Recipts to Work"] {
        let mut ui = typed_in_bar(words);
        ui.press(Key::Enter);
        assert!(ui.app().jump.open && ui.app().jump.plans.is_empty(), "{words}");
        assert!(ui.sees("jump-note") && !ui.sees("jump-go") && !ui.downloads.join("Work").exists(), "{words}");
    }
}

#[test]
fn escape_closes_the_bar_and_nothing_else_listens_while_it_is_open() {
    let mut ui = typed_in_bar("move PDFs to Work");
    ui.shortcut(Key::Text("2".into()));
    assert!(ui.app().jump.open && ui.app().page == Page::Folder);
    ui.press(Key::Escape);
    assert!(!ui.app().jump.open && !ui.downloads.join("Work").exists());
    ui.shortcut(Key::Text("k".into()));
    assert!(ui.app().jump.open && ui.app().jump.query.text == "In Downloads, ", "it starts again");
}

#[test]
fn a_typed_sort_can_be_kept_as_a_rule() {
    let mut ui = typed_in_bar("move PDFs to Work");
    ui.click("jump-keep");
    assert!(!ui.app().jump.open && ui.app().is_building() && !ui.downloads.join("Work").exists());
    let rule = ui.app().rule.rule(false).unwrap();
    assert_eq!(rule.folder, "Work");
}

#[test]
fn words_that_only_say_which_files_find_them_and_move_nothing() {
    for words in ["PDFs", "PDFs under 50 MB"] {
        let mut ui = typed_in_bar(words);
        assert!(ui.sees("jump-hit:Invoice April.pdf") && ui.sees("jump-count"), "{words}");
        assert!(!ui.sees("jump-tick:Invoice April.pdf") && !ui.sees("jump-go") && !ui.sees("jump-keep"), "{words}");
        ui.press(Key::Enter);
        ui.shortcut(Key::Enter);
        assert!(ui.app().jump.open && ui.downloads.join("Invoice April.pdf").exists(), "{words}");
    }
    let mut ui = typed_in_bar("PDFs over 50 MB");
    assert!(ui.sees("jump-note") && !ui.sees("jump-hit:Invoice April.pdf"));
    ui.press(Key::Enter);
    assert!(ui.app().jump.open && ui.downloads.join("Invoice April.pdf").exists());
}

/// The bar in the window of its own, as the keys open it from any app.
fn bar_of_its_own() -> Ui {
    let mut app = scenes::demo();
    assert!(app.open_jump_window());
    let mut ui = Ui::sized(app, crate::view::jump::window, crate::global::SIZE);
    // The window gets the keyboard, and the field with it.
    ui.click("jump-field");
    ui
}

#[test]
fn the_bar_opens_on_the_saved_folders_without_the_window_and_return_sorts() {
    let mut ui = bar_of_its_own();
    ui.type_keys("move PDFs to Work");
    assert!(ui.sees("jump-hit:0:Invoice April.pdf"));
    ui.press(Key::Enter);
    assert!(ui.downloads.join("Work/Invoice April.pdf").exists());
    assert!(!ui.downloads.join("Invoice April.pdf").exists());
}

#[test]
fn the_keys_can_be_changed_or_turned_off_and_are_remembered() {
    let mut ui = Ui::new();
    let saved = |ui: &mut Ui| {
        let app = ui.app();
        crate::settings::Settings::load(app.sorta.data_dir(), None).hotkey
    };
    ui.rt.update(|app, _| app.change_hotkey("alt+shift+space".parse().ok()).unwrap());
    assert_eq!(saved(&mut ui).as_deref(), Some("alt+shift+space"));
    ui.rt.update(|app, _| app.change_hotkey(None).unwrap());
    assert_eq!(saved(&mut ui).as_deref(), Some(""));
    ui.rt.update(|app, _| app.change_hotkey(crate::global::DEFAULT.parse().ok()).unwrap());
    assert_eq!(saved(&mut ui), None);
}

#[test]
fn the_bar_of_its_own_says_what_it_did_and_can_undo_it() {
    let mut ui = bar_of_its_own();
    ui.type_keys("move PDFs to Work");
    ui.press(Key::Enter);
    assert!(ui.sees("jump-done") && !ui.sees("jump-field"));
    ui.click("jump-undo");
    assert!(ui.downloads.join("Invoice April.pdf").exists() && !ui.downloads.join("Work/Invoice April.pdf").exists());
}

#[test]
fn the_bar_of_its_own_sorts_every_folder_at_once() {
    let mut app = scenes::demo();
    let desktop = app.settings.folders[1].path.clone();
    std::fs::write(desktop.join("Plan.pdf"), "plan").unwrap();
    assert!(app.open_jump_window());
    let mut ui = Ui::sized(app, crate::view::jump::window, crate::global::SIZE);
    ui.click("jump-field");
    ui.type_keys("move PDFs to Work");
    assert!(ui.sees("jump-hit:1:Plan.pdf") && ui.sees("jump-hit:0:Invoice April.pdf"));
    ui.press(Key::Enter);
    assert!(desktop.join("Work/Plan.pdf").exists() && ui.downloads.join("Work/Invoice April.pdf").exists());
    ui.click("jump-undo");
    assert!(desktop.join("Plan.pdf").exists() && ui.downloads.join("Invoice April.pdf").exists());
}

#[test]
fn the_bar_on_the_all_page_works_on_every_folder() {
    let mut app = scenes::demo();
    std::fs::write(app.settings.folders[1].path.join("Plan.pdf"), "plan").unwrap();
    app.open_all();
    app.settle();
    let desktop = app.settings.folders[1].path.clone();
    let mut ui = Ui::with(app);
    ui.shortcut(Key::Text("k".into()));
    ui.type_keys("move PDFs to Work");
    ui.press(Key::Enter);
    assert!(!ui.app().jump.open && ui.app().page == Page::All);
    assert!(desktop.join("Work/Plan.pdf").exists() && ui.downloads.join("Work/Invoice April.pdf").exists());
}

impl Ui {
    /// Opens the bar over the first folder and types this in place of what it starts with.
    fn type_instead(&mut self, words: &str) {
        self.rt.update(|app, _| {
            app.open_folder(app.settings.folders[0].path.clone());
            app.settle();
        });
        self.shortcut(Key::Text("k".into()));
        self.rt.update(|app, _| app.jump.query = TextEdit::default());
        self.type_keys(words);
    }
}

/// The bar over the window, with a PDF in each of the first two folders and these words in place of what it starts with.
fn bar_with_two_pdfs(words: &str) -> (Ui, PathBuf) {
    let app = scenes::demo();
    let desktop = app.settings.folders[1].path.clone();
    std::fs::write(desktop.join("Plan.pdf"), "plan").unwrap();
    let mut ui = Ui::with(app);
    ui.type_instead(words);
    (ui, desktop)
}

#[test]
fn the_bar_over_an_open_folder_starts_with_its_name_and_covers_all_without_it() {
    let mut ui = Ui::open();
    ui.shortcut(Key::Text("k".into()));
    assert_eq!(ui.app().jump.query.text, "In Downloads, ");
    // Nothing is said about files yet, so it says what to say.
    assert!(ui.app().jump.roots.len() == 1 && ui.sees("jump-note"));
    let (mut ui, desktop) = bar_with_two_pdfs("PDFs to Taxes");
    assert!(ui.sees("jump-hit:0:Invoice April.pdf") && ui.sees("jump-hit:1:Plan.pdf"));
    ui.click("jump-go");
    assert!(desktop.join("Taxes/Plan.pdf").exists() && ui.downloads.join("Taxes/Invoice April.pdf").exists());
    assert!(ui.app().folder.finished.is_some() && ui.app().page == Page::Folder);
}

#[test]
fn a_folder_that_is_named_is_the_only_one_that_is_looked_in() {
    for words in ["PDFs in Desktop to Taxes", "PDFs not in Downloads to Taxes"] {
        let (mut ui, desktop) = bar_with_two_pdfs(words);
        ui.click("jump-go");
        assert!(desktop.join("Taxes/Plan.pdf").exists() && ui.downloads.join("Invoice April.pdf").exists(), "{words}");
        // What happened is said here too, though the files are in another folder.
        assert!(ui.app().folder.finished.is_some(), "{words}");
    }
}

#[test]
fn files_can_be_sent_to_another_folder_of_the_sidebar_by_its_name() {
    let (mut ui, desktop) = bar_with_two_pdfs("PDFs in Downloads to desktop");
    ui.click("jump-go");
    assert!(desktop.join("Invoice April.pdf").exists() && !ui.downloads.join("Invoice April.pdf").exists());
    assert!(!ui.downloads.join("desktop").exists());
    // Those that are there already stay.
    let (mut ui, desktop) = bar_with_two_pdfs("PDFs to Desktop");
    assert!(ui.sees("jump-hit:0:Invoice April.pdf") && !ui.sees("jump-hit:1:Plan.pdf"));
    ui.click("jump-go");
    assert!(desktop.join("Invoice April.pdf").exists() && desktop.join("Plan.pdf").exists());
}

#[test]
fn a_folder_inside_one_of_the_sidebar_can_be_named_too() {
    let app = scenes::demo();
    let downloads = app.settings.folders[0].path.clone();
    std::fs::create_dir_all(downloads.join("Taxes")).unwrap();
    std::fs::create_dir_all(downloads.join("Bills")).unwrap();
    std::fs::write(downloads.join("Taxes/Old.pdf"), "old").unwrap();
    let mut ui = Ui::with(app);
    ui.type_instead("PDFs in Taxes to Bills");
    assert!(ui.sees("jump-hit:Old.pdf") && !ui.sees("jump-keep"), "rules are for folders of the sidebar");
    ui.click("jump-go");
    assert!(downloads.join("Bills/Old.pdf").exists() && downloads.join("Invoice April.pdf").exists());
}

#[test]
fn other_words_are_looked_for_in_names() {
    let mut ui = typed_in_bar("april invoices to Work");
    assert!(ui.sees("part-jump:0"), "it shows what the words became");
    ui.press(Key::Enter);
    assert!(!ui.downloads.join("Work").exists(), "the month could be the date");
    let mut ui = typed_in_bar("invoices to Work");
    assert!(ui.sees("part-jump:0") && ui.sees("jump-hit:Invoice April.pdf"));
    ui.press(Key::Tab);
    ui.press(Key::Enter);
    assert!(ui.sees("part-remove"), "Return opens a part");
    ui.press(Key::Escape);
    assert!(!ui.sees("part-remove") && ui.app().jump.open, "Escape closes only the part");
    ui.click("jump-go");
    assert!(ui.downloads.join("Work/Invoice April.pdf").exists());
}

#[test]
fn the_bar_opens_before_any_folder_is_and_shows_where_it_sorted() {
    for (words, page) in [("PDFs in Downloads to Taxes", Page::Folder), ("PDFs to Taxes", Page::All)] {
        let app = scenes::demo();
        let desktop = app.settings.folders[1].path.clone();
        std::fs::write(desktop.join("Plan.pdf"), "plan").unwrap();
        let mut ui = Ui::with(app);
        ui.rt.update(|app, _| app.page = Page::Welcome);
        ui.shortcut(Key::Text("k".into()));
        ui.type_keys(words);
        ui.press(Key::Enter);
        assert!(ui.downloads.join("Taxes/Invoice April.pdf").exists() && ui.app().page == page, "{words}");
        assert_eq!(desktop.join("Taxes/Plan.pdf").exists(), page == Page::All);
        assert!(ui.app().folder.finished.is_some(), "{words}");
    }
}

#[test]
fn the_bar_opens_from_any_page_and_says_there_what_it_did() {
    let mut ui = Ui::open();
    ui.shortcut(Key::Text("2".into()));
    assert!(ui.app().page == Page::Rules);
    ui.shortcut(Key::Text("k".into()));
    assert!(ui.app().jump.open && ui.app().jump.query.text.is_empty());
    ui.type_keys("PDFs in Downloads to Work");
    ui.press(Key::Enter);
    assert!(ui.app().page == Page::Rules && ui.downloads.join("Work/Invoice April.pdf").exists());
    assert!(ui.sees("toasts"));
    ui.shortcut(Key::Text("z".into()));
    assert!(ui.downloads.join("Invoice April.pdf").exists());
}

#[test]
fn the_bar_stays_shut_while_looking_back() {
    let mut ui = Ui::open();
    ui.click("apply");
    ui.look_back();
    ui.shortcut(Key::Text("k".into()));
    assert!(!ui.app().jump.open && ui.app().looking_back().is_some());
}

#[test]
fn a_part_of_a_sentence_is_changed_where_it_is_shown() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("add-rule");
    ui.type_keys("pdfs older than 30 days to Bills");
    assert!(ui.sees("part-rule:0") && ui.sees("part-rule:2"));
    ui.click("part-rule:1");
    ui.click("choice:2");
    assert_eq!(ui.app().rule.query.text, "pdfs older than 1 month to Bills");
    assert!(said(&ui).contains(&(Ask::OlderThan, "1 month".to_owned())));
    ui.click("part-rule:1");
    ui.press(Key::Escape);
    assert!(!ui.sees("part-remove") && ui.sees("part-rule:1"), "Escape closes only the part");
    ui.click("part-rule:1");
    ui.click("part-remove");
    assert_eq!(ui.app().rule.query.text, "pdfs to Bills");
    ui.click("part-rule:0");
    ui.click("part-plain");
    assert_eq!(ui.app().rule.query.text, "\"pdfs\" to Bills");
    assert_eq!(said(&ui), [(Ask::Name, "pdfs".to_owned())]);
}

#[test]
fn a_rule_and_the_bar_read_the_same_words() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("add-rule");
    ui.type_keys("invoices to Bills");
    assert_eq!(said(&ui), [(Ask::Name, "invoices, invoice".to_owned())]);
    assert!(ui.app().rule.is_said());
}

#[test]
fn a_rule_says_that_it_cannot_look_in_another_folder() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("add-rule");
    ui.type_keys("pdfs on my Desktop to Bills");
    assert!(ui.sees("said-elsewhere"));
    assert!(!ui.app().rule.is_said());
    ui.click("part-rule:1");
    ui.click("part-remove");
    assert!(!ui.sees("said-elsewhere"));
    assert!(ui.app().rule.is_said());
}

#[test]
fn the_bar_says_where_the_files_went() {
    let mut ui = bar_of_its_own();
    ui.type_keys("move PDFs to Work");
    ui.press(Key::Enter);
    let said = ui.app().jump.done.as_ref().map(|(words, _)| words.clone()).unwrap_or_default();
    assert_eq!(said, "Moved 2 files to Work");
}

#[test]
fn the_bar_s_window_is_as_tall_as_what_is_in_it() {
    let tall = |ui: &Ui| crate::global::height(ui.app());
    let mut ui = bar_of_its_own();
    ui.type_keys("move songs to Work");
    let short = tall(&ui);
    assert!(short < crate::global::SIZE.1 && short == ui.app().hotkey.content.ceil());
    // It grows to hold the card from a part, and goes back.
    ui.click("part-jump:1");
    let card = ui.app().hotkey.top + ui.app().hotkey.card;
    assert!(tall(&ui) > short && tall(&ui) > card && tall(&ui) < card + 40.0);
    ui.press(Key::Escape);
    assert_eq!(tall(&ui), short);
}

#[test]
fn never_touch_is_a_tag_for_each_entry() {
    let mut ui = Ui::open();
    ui.shortcut(Key::Command('2'));
    let kept = |ui: &Ui| ui.app().rules.document.as_ref().unwrap().config.ignore.clone();
    ui.type_in("ignore", "*.psd, Work in progress");
    ui.press(Key::Enter);
    assert_eq!(kept(&ui), ["*.psd", "Work in progress"]);

    // Changing one leaves it in its place.
    ui.click("ignore-edit:*.psd");
    ui.type_keys("d");
    ui.press(Key::Enter);
    assert_eq!(kept(&ui), ["*.psdd", "Work in progress"]);
    ui.click("ignore-remove:*.psdd");
    assert_eq!(kept(&ui), ["Work in progress"]);

    // What is picked means that file only, and nothing from outside the folder can be.
    let root = ui.app().rules.root.clone().unwrap();
    std::fs::create_dir_all(root.join("Old")).unwrap();
    let outside = root.parent().unwrap().join("elsewhere.txt");
    let picked = [root.join("Work [1], final.pdf"), root.join("Old/a*.txt"), outside];
    ui.rt.update(move |app, _| app.leave_alone(&root, &picked));
    ui.wait();
    assert_eq!(kept(&ui), ["Work in progress", "Work \\[1], final.pdf", "Old/a\\*.txt"]);
    assert!(ui.app().rules.error.is_some());
    assert!(ui.sees("ignore-remove:Work \\[1], final.pdf"));
}

#[test]
fn rules_are_reached_from_their_folder_which_stays_selected_and_leads_back() {
    let mut ui = with_several_folders();
    let desktop = ui.app().settings.folders[1].path.clone();
    assert!(ui.sees("folders") && ui.sees("add-folder") && !ui.sees("rules"));
    ui.click(&format!("folder:{}", desktop.display()));
    ui.click("folder-rules");
    assert!(ui.app().page == Page::Rules && ui.app().rules.root.as_ref() == Some(&desktop));
    ui.click(&format!("folder:{}", desktop.display()));
    assert!(ui.app().page == Page::Folder && ui.app().folder.path == desktop);

    // From All folders, each line leads to its own rules, and Files leads to that folder's files.
    ui.click("all-folders");
    let photos = ui.app().settings.folders[3].path.clone();
    ui.click(&format!("all-rules:{}", photos.display()));
    assert!(ui.app().page == Page::Rules && ui.app().rules.root.as_ref() == Some(&photos));
    ui.shortcut(Key::Text("1".into()));
    assert!(ui.app().page == Page::Folder && ui.app().folder.path == photos);
}

#[test]
fn the_way_back_from_rules_leads_to_where_they_were_opened_from() {
    let mut ui = with_several_folders();
    let desktop = ui.app().settings.folders[1].path.clone();
    let photos = ui.app().settings.folders[3].path.clone();

    ui.click(&format!("folder:{}", desktop.display()));
    ui.click("folder-rules");
    ui.click("rules-back");
    assert!(ui.app().page == Page::Folder && ui.app().folder.path == desktop);

    // From All folders, it leads back there. The folder's name in the title leads to the folder itself.
    ui.click("all-folders");
    ui.click(&format!("all-rules:{}", photos.display()));
    ui.click("rules-back");
    assert!(ui.app().page == Page::All);
    ui.click(&format!("all-rules:{}", photos.display()));
    ui.click("rules-folder");
    assert!(ui.app().page == Page::Folder && ui.app().folder.path == photos);

    // The keys do the same, and keep what was being typed.
    ui.click("folder-rules");
    ui.type_in("ignore", "*.psd");
    ui.rt.key(match cfg!(target_os = "macos") {
        true => KeyEvent { key: Key::Command('['), mods: Mods { cmd: true, ..Mods::NONE } },
        false => KeyEvent { key: Key::Left, mods: Mods { alt: true, ..Mods::NONE } },
    });
    ui.wait();
    assert!(ui.app().page == Page::Folder && ui.app().folder.path == photos);
    ui.click("folder-rules");
    assert_eq!(ui.app().rules.document.as_ref().unwrap().config.ignore, ["*.psd"]);
}

#[test]
fn all_of_them_is_ticked_whatever_was_unticked_before() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("add-rule");
    ui.ask("Name", "beach");
    ui.rt.update(|app, _| app.rule.folder = TextEdit::new("Trips"));
    ui.rt.update(|app, _| app.try_rule());
    ui.look();
    let said = |ui: &mut Ui| ui.app().rule.ready();
    let all = said(&mut ui);
    assert!(all > 0);
    // A file that was unticked and that the rule no longer takes.
    ui.app_mut().rule.unticked.insert("gone.txt".into());
    ui.wait();
    let tree = ui.rt.accessibility_tree();
    let tick = tree.nodes.iter().find(|(_, node)| node.label() == Some("All of them")).expect("the box");
    assert_eq!(tick.1.toggled(), Some(rune::a11y::Toggled::True));
    ui.click("tick-all");
    assert_eq!(said(&mut ui), 0, "they were all ticked, so this unticks them");
}

#[test]
fn a_folder_without_rules_has_none_to_keep_as_a_template() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("rules-more-trigger");
    assert!(ui.sees("save-folder-template"));
    ui.press(Key::Escape);
    ui.rt.update(|app, _| app.start_over());
    ui.app().sorta.save_templates(&[]).unwrap();
    ui.rt.update(|app, _| app.save_rules(|config| config.rules.clear()).unwrap());
    ui.wait();
    ui.click("rules-more-trigger");
    assert!(ui.sees("start-over") && !ui.sees("save-folder-template"));
}

#[test]
fn one_undo_takes_back_all_that_was_sorted_again() {
    let mut ui = Ui::open();
    let sorta = ui.app().sorta.clone();
    // Two changes with a file each, both put back.
    let undone: Vec<String> = ["beach.jpg", "Rain sounds.mp3"]
        .into_iter()
        .map(|name| {
            let job = sorta_core::Job::default();
            let request = sorta_core::Request { root: ui.downloads.clone(), ..Default::default() };
            let plan = sorta.plan_sort(&request, &job).unwrap();
            let ids = plan.operations.iter().filter(|op| op.source == name).map(|op| op.id.clone()).collect();
            let record = sorta.apply(&plan, Some(&ids), &job).unwrap();
            sorta.apply(&sorta.undo_plan(&record.id).unwrap(), None, &job).unwrap();
            record.id
        })
        .collect();
    ui.rt.update(move |app, _| app.sort_changes_again(undone));
    ui.wait();
    let done = ui.app().folder.finished.as_ref().unwrap();
    assert_eq!(done.undo.len(), 2, "{}", done.sentence());
}

#[test]
fn undo_outside_the_folder_leaves_its_choices_alone() {
    let mut ui = Ui::open();
    ui.rt.update(|app, _| app.choose_folder("beach.jpg", "Trips"));
    ui.wait();
    assert!(ui.app().can_unchoose());
    let plan = ui.downloads.with_file_name("plan.pdf");
    std::fs::write(&plan, "plan").unwrap();
    ui.history();
    ui.rt.drop_files(vec![plan.clone()], Some((500.0, 300.0)));
    ui.wait();
    assert!(!plan.exists() && ui.app().page == Page::History);
    ui.shortcut(Key::Text("z".into()));
    assert!(plan.exists(), "the drop is what was done last");
    assert!(ui.app().can_unchoose(), "nothing that isn't on screen changes");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_picture_in_the_window_of_the_bar_is_no_button() {
    let mut ui = Ui::showing(scenes::demo(), crate::view::jump::window);
    ui.rt.update(|app, _| {
        assert!(app.open_jump_window());
        app.jump.query = TextEdit::new("jpg to Trips");
        app.jump_typed();
    });
    ui.wait();
    assert!(!ui.app().jump.plans.is_empty() && !ui.sees("look:beach.jpg"));
    let full = ui.downloads.join("beach.jpg");
    assert!(!ui.sees(&format!("look:{}", full.display())));
}

#[test]
fn all_of_a_long_copied_folder_can_be_shown() {
    let mut ui = Ui::open();
    for folder in ["shoot", "shoot - Copy"] {
        std::fs::create_dir(ui.downloads.join(folder)).unwrap();
        for i in 0..crate::builder::PAGE + 5 {
            std::fs::write(ui.downloads.join(format!("{folder}/{i:03}.txt")), format!("number {i}")).unwrap();
        }
    }
    ui.start(scenes::find_copies);
    let folder = ui.app().rule.preview.as_ref().unwrap().plan.folder_copies[0].folder.clone();
    ui.app_mut().rule.open_copies.insert(folder);
    ui.wait();
    assert!(ui.sees("rule-more"), "the last files of the folder are cut off");
}

#[test]
fn a_folder_to_copy_into_is_checked_in_every_searched_folder() {
    let mut ui = Ui::open();
    ui.open_rules();
    ui.click("add-rule");
    let home = ui.app().home.clone();
    let downloads = ui.downloads.clone();
    let rule = &mut ui.app_mut().rule;
    rule.root = home;
    rule.all = true;
    rule.folders_searched = vec![(downloads, "Downloads".into())];
    assert_eq!(rule.refused_in("Backup"), None);
    assert!(rule.refused_in("~/.ssh").is_some());
}

#[test]
fn all_folders_moves_nothing_from_a_list_that_is_being_read_again() {
    let mut app = scenes::demo();
    let downloads = app.settings.folders[0].path.clone();
    app.open_all();
    app.settle();
    assert!(app.is_all_ready());
    // Someone says never to touch any of them, and goes back.
    app.open_rules(Some(downloads.clone()));
    app.settle();
    app.rules.ignore = TextEdit::new("*.pdf");
    app.save_ignore();
    app.open_all();
    // Return comes before the folders are read again.
    app.apply_all();
    app.settle();
    assert!(downloads.join("Invoice April.pdf").exists());
}

#[test]
fn a_partial_list_from_before_a_choice_moves_nothing() {
    let mut ui = Ui::open();
    let app = ui.app_mut();
    // Files are still being read for the list on screen.
    let plan = app.folder.plan.as_mut().unwrap();
    plan.pending.push("Invoice April.pdf".into());
    app.folder.work = Some(crate::state::Work::new("Reading".into()).0);
    assert!(app.is_ready());
    app.choose_folder("Invoice April.pdf", "Elsewhere");
    app.apply();
    app.settle();
    assert!(ui.downloads.join("Invoice April.pdf").exists());
}
