//! Uses the app the way a person would: by finding things on screen and pressing them.

use std::path::{Path, PathBuf};

use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::scenes;
use crate::state::{App, Page, Step, Tab};
use crate::view::view;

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
        let downloads = app.settings.folders[0].path.clone();
        let mut rt = Runtime::new(app, view, (940.0, 1000.0), Env { system_dark: false, scale: 1.0 });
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

    fn click(&mut self, key: &str) {
        let (x, y) = self.rt.find(key).unwrap_or_else(|| panic!("{key} is not on screen"));
        self.rt.pointer_down(x, y);
        self.rt.pointer_up(x, y);
        self.wait();
    }

    fn type_in(&mut self, key: &str, text: &str) {
        self.click(key);
        self.rt.key(KeyEvent { key: Key::Text(text.into()), mods: Mods::default() });
        self.wait();
    }

    fn app(&self) -> &App {
        &self.rt.state
    }

    fn has(&self, rel: &str) -> bool {
        self.downloads.join(rel).exists()
    }
}

impl Drop for Ui {
    fn drop(&mut self) {
        let home = self.downloads.parent().map(Path::to_path_buf).unwrap_or_default();
        assert!(home.starts_with(std::env::temp_dir()));
        std::fs::remove_dir_all(home).ok();
    }
}

#[test]
fn nothing_is_read_before_a_folder_is_chosen() {
    let ui = Ui::new();
    assert_eq!(ui.app().page, Page::Welcome);
    assert!(ui.app().folder.plan.is_none() && ui.sees("choose-folder"));
}

#[test]
fn the_first_launch_adds_the_skill_and_opens_a_folder() {
    let mut ui = Ui::with(scenes::first_launch());
    assert!(ui.sees("setup-next") && !ui.sees("settings"));
    ui.click("setup-next");
    assert_eq!(ui.app().page, Page::Setup(Step::Agents));
    let home = ui.downloads.parent().unwrap().to_path_buf();
    assert!(!home.join(".claude/skills").exists(), "nobody asked for it yet");
    ui.click("setup-next");
    assert!(ui.sees("skill-added"));
    for agent in [".claude", ".agents"] {
        assert!(home.join(agent).join("skills/sorta/SKILL.md").is_file());
    }
    ui.click("setup-next");
    ui.click("setup-folder:0");
    assert_eq!((ui.app().page, &ui.app().folder.path), (Page::Folder, &ui.downloads));
    assert!(ui.has("beach.jpg") && ui.sees("apply"), "it only shows what would change");

    let again = App::new(ui.app().sorta.clone(), None);
    assert_eq!(again.page, Page::Welcome);
}

#[test]
fn the_first_launch_can_be_skipped_and_the_skill_added_later() {
    let mut ui = Ui::with(scenes::first_launch());
    ui.click("setup-next");
    ui.click("setup-skip");
    ui.click("setup-skip");
    assert_eq!(ui.app().page, Page::Welcome);
    let skill = ui.downloads.with_file_name(".claude").join("skills/sorta");
    assert!(!skill.exists());
    ui.click("settings");
    ui.click("skill");
    assert!(skill.join("SKILL.md").is_file());
    ui.click("skill");
    assert!(!skill.exists());
}

#[test]
fn a_folder_is_tidied_and_put_back() {
    let mut ui = Ui::open();
    assert!(ui.has("beach.jpg"), "a preview moved something");
    ui.click("open:to:Documents");
    ui.click("check:to:Music");
    ui.click("apply");
    assert!(ui.has("Images/beach.jpg") && ui.has("Documents/Invoice March.pdf"));
    assert!(ui.has("Rain sounds.mp3"), "its group was unchecked");
    assert_eq!(std::fs::read_to_string(ui.downloads.join("Documents/Reading list.md")).unwrap(), "an older one");
    assert!(ui.has("Reading list.md"));

    ui.click("undo");
    assert!(ui.has("beach.jpg") && !ui.has("Images"));
    assert!(ui.app().folder.error.is_none());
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
    ui.rt.update(|app, _| app.history = app.sorta.records(None).ok());
    ui.wait();
    let id = ui.app().history.as_ref().unwrap()[0].id.clone();
    ui.click(&format!("undo:{id}"));
    assert!(ui.has("beach.jpg"));
}

#[test]
fn copies_are_set_aside_put_back_and_deleted() {
    let mut ui = Ui::open();
    ui.click("tab:duplicates");
    assert_eq!(ui.app().folder.tab, Tab::Duplicates);
    ui.click("apply");
    assert!(ui.has("beach.jpg") && !ui.has("beach copy.jpg"));
    ui.click("undo");
    assert!(ui.has("beach copy.jpg"));

    ui.click("apply");
    ui.click("delete");
    assert!(ui.sees("delete-confirm") && ui.has(".sorta/duplicates/beach copy.jpg"));
    ui.click("delete-confirm");
    std::thread::sleep(std::time::Duration::from_millis(200));
    ui.wait();
    assert!(!ui.has(".sorta/duplicates/beach copy.jpg") && ui.has("beach.jpg"));
    assert!(!ui.sees("undo"));
}

#[test]
fn names_change_to_the_chosen_style() {
    let mut ui = Ui::open();
    ui.click("tab:rename");
    assert!(!ui.sees("apply"));
    ui.click("case:kebab");
    ui.click("apply");
    assert!(ui.has("invoice-march.pdf"));
}

#[test]
fn tidy_duplicates_and_rename_are_tabs() {
    use rune::a11y::Role;
    let ui = Ui::open();
    let tree = ui.rt.accessibility_tree();
    let count = |role| tree.nodes.iter().filter(|(_, node)| node.role() == role).count();
    assert_eq!((count(Role::TabList), count(Role::Tab), count(Role::TabPanel)), (1, 3, 1));
}

#[test]
fn a_file_without_a_rule_gets_one() {
    let mut ui = Ui::open();
    ui.rt.update(|app, _| app.new_rule(Some("poster-draft.psd")));
    ui.wait();
    assert_eq!(ui.app().rule.words.text, ".psd");
    ui.click("rule-save");
    assert!(ui.sees("rule-error"), "it has no folder yet");
    ui.type_in("rule-folder", "Design");
    assert!(ui.sees("rule-matches"));
    ui.click("rule-save");
    assert!(!ui.sees("rule-save"));
    ui.click("apply");
    assert!(ui.has("Design/poster-draft.psd"));

    ui.click("rules");
    ui.click("delete-rule:6");
    assert_eq!(ui.app().rules.document.as_ref().unwrap().config.rules.len(), 6);
}

#[test]
fn a_dropped_folder_opens_and_is_remembered() {
    let mut ui = Ui::new();
    let folder = ui.downloads.parent().unwrap().join("Elsewhere");
    std::fs::create_dir(&folder).unwrap();
    ui.rt.drop_files(vec![folder.clone()], Some((500.0, 300.0)));
    ui.wait();
    assert_eq!(ui.app().folder.path, folder);
    assert!(ui.sees("empty"));
    let again = App::new(ui.app().sorta.clone(), None);
    assert!(again.settings.folder(&folder).is_some());
}

#[test]
fn sorting_automatically_is_off_until_switched_on() {
    let mut ui = Ui::open();
    assert!(ui.app().watched.lock().unwrap().is_empty());
    ui.click("automatic");
    assert_eq!(*ui.app().watched.lock().unwrap(), [ui.downloads.clone()]);
    ui.click("automatic");
    assert!(ui.app().watched.lock().unwrap().is_empty());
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
fn every_control_has_a_name_for_screen_readers() {
    use rune::a11y::Role;
    for (scene, prepare) in scenes::ALL {
        let mut ui = Ui::new();
        ui.rt.update(|app, _| prepare(app));
        ui.wait();
        ui.downloads = ui.app().settings.folders[0].path.clone();
        for (_, node) in &ui.rt.accessibility_tree().nodes {
            if matches!(node.role(), Role::Button | Role::CheckBox | Role::TextInput) {
                let named = node.label().is_some_and(|label| !label.is_empty()) || !node.labelled_by().is_empty();
                assert!(named, "{scene}: a {:?} has no name: {node:?}", node.role());
            }
        }
    }
}
