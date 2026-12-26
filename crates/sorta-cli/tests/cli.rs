//! Runs the real program the way a script or an agent would.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

struct Bench {
    temp: tempfile::TempDir,
    dir: PathBuf,
}

impl Bench {
    fn new(files: &[(&str, &str)]) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("my files");
        for (rel, text) in files {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Bench { temp, dir }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sorta"));
        command.args(args).current_dir(&self.dir).env("SORTA_DIR", self.temp.path().join("data"));
        command
    }

    /// Runs with `--json` and returns the exit code and the one line it printed.
    fn json(&self, args: &[&str]) -> (i32, Value) {
        let out = self.command(args).arg("--json").output().unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}{}", String::from_utf8_lossy(&out.stderr));
        (out.status.code().unwrap(), serde_json::from_str(&text).unwrap())
    }

    fn ok(&self, args: &[&str]) -> Value {
        let (code, mut value) = self.json(args);
        assert_eq!((code, &value["ok"]), (0, &Value::Bool(true)), "{value}");
        value["result"].take()
    }

    fn error(&self, args: &[&str]) -> (i32, String) {
        let (code, value) = self.json(args);
        assert_eq!(value["ok"], false, "{value}");
        (code, value["error"]["code"].as_str().unwrap().to_owned())
    }

    fn text(&self, args: &[&str]) -> String {
        let out = self.command(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    /// Where each change of a preview would put a file.
    fn goes(&self, args: &[&str]) -> Vec<String> {
        let preview = self.ok(args);
        let changes = preview["changes"].as_array().unwrap().iter();
        changes.map(|op| op["to"].as_str().unwrap().to_owned()).collect()
    }

    fn write(&self, rel: &str, text: &str) {
        std::fs::write(self.dir.join(rel), text).unwrap();
    }

    /// Makes these the folder's only rules.
    fn rules(&self, yaml: &str) {
        std::fs::create_dir_all(self.dir.join(".sorta")).unwrap();
        self.write(".sorta/config", yaml);
    }

    fn has(&self, rel: &str) -> bool {
        Path::new(&self.dir).join(rel).exists()
    }
}

const RULES: &str =
    "top_rule_wins: true\nrules:\n  - {folder: Docs, keywords: [.txt]}\n  - {folder: Pics, keywords: [.png, .jpg]}\n";

#[test]
fn preview_apply_undo() {
    let bench = Bench::new(&[("a.txt", "a"), ("b.png", "b"), ("c.zip", "c"), ("deep/d.txt", "d")]);
    bench.rules(RULES);
    let preview = bench.ok(&["sort", "."]);
    assert_eq!(preview["status"], "preview");
    assert_eq!(preview["changes"].as_array().unwrap().len(), 2, "subfolders are left alone");
    assert!(bench.has("a.txt"));

    let token = preview["token"].as_str().unwrap();
    let id = preview["changes"][0]["id"].as_str().unwrap();
    let applied = bench.ok(&["apply", token, "--only", id]);
    assert_eq!(applied["changes"].as_array().unwrap().len(), 1);
    assert!(bench.has("Docs/a.txt") && bench.has("b.png"));

    let undo = bench.ok(&["undo", "."]);
    assert_eq!((&undo["status"], &undo["mode"]), (&"preview".into(), &"undo".into()));
    assert!(bench.has("Docs/a.txt"));
    assert_eq!(bench.ok(&["undo", ".", "--yes"])["status"], "applied");
    assert!(bench.has("a.txt") && !bench.has("Docs"));
    assert_eq!(bench.error(&["undo", "."]), (1, "nothing_to_undo".into()));

    let history = bench.ok(&["history"]);
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[1]["can_undo"], false);
}

#[test]
fn nothing_changes_without_a_yes() {
    let bench = Bench::new(&[("a.txt", "a")]);
    bench.rules(RULES);
    let text = bench.text(&["sort", "."]);
    assert!(text.contains("Docs (1)\n  a.txt\n") && text.contains("sorta apply "), "{text}");
    bench.text(&["sort", ".", "--dry-run"]);
    assert!(bench.has("a.txt"));
    let text = bench.text(&["sort", ".", "-y"]);
    assert!(text.starts_with("Moved 1 file.\nTo put them back: sorta undo \""), "{text}");
    assert!(bench.has("Docs/a.txt"));
}

#[test]
fn a_project_needs_a_deliberate_yes() {
    let bench = Bench::new(&[(".git/HEAD", "x"), ("a.txt", "a"), ("inner/go.mod", "x"), ("inner/b.txt", "b")]);
    let sort = ["do", ".", "--type", "txt", "--subfolders", "--move", "Docs"];
    assert_eq!(bench.error(&sort), (1, "protected_folder".into()));
    let out = bench.command(&sort).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("--anyway"));
    let preview = bench.ok(&[&sort[..], &["--anyway"]].concat());
    assert_eq!(preview["changes"].as_array().unwrap().len(), 1);
    bench.ok(&["apply", preview["token"].as_str().unwrap()]);
    bench.ok(&["undo", ".", "--yes"]);
    assert!(bench.has("a.txt"));
    assert_eq!(
        bench.text(&["why", "inner/b.txt", "--in", "."]).trim(),
        "inner/b.txt is left alone: inner is a project"
    );
}

/// A file that sorting passes by for what it is, as one that is only in the cloud. A test can't make one of those,
/// so this one is an alias.
#[cfg(target_os = "macos")]
#[test]
fn why_says_that_a_file_stays_for_what_it_is() {
    let bench = Bench::new(&[("a.pdf", "1")]);
    let info = format!("616c6973{}", "00".repeat(28));
    let xattr = std::process::Command::new("xattr")
        .args(["-wx", "com.apple.FinderInfo", &info])
        .arg(bench.dir.join("a.pdf"))
        .status();
    assert!(xattr.unwrap().success());
    assert_eq!(bench.text(&["why", "a.pdf", "--in", "."]).trim(), "a.pdf is left alone: a.pdf is a Finder alias");
}

#[test]
fn something_can_be_done_once() {
    let files = [("acme invoice.pdf", "1"), ("draft invoice.pdf", "2"), ("notes.txt", "3"), ("deep/invoice.pdf", "4")];
    let bench = Bench::new(&files);
    let once = ["do", ".", "--type", "pdf", "--name", "invoice", "--not-name", "draft", "--move", "Bills"];
    assert_eq!(bench.goes(&once), ["Bills/acme invoice.pdf"]);
    assert_eq!(bench.goes(&[&once[..], &["--subfolders"]].concat()).len(), 2);
    assert_eq!(bench.goes(&["do", ".", "--every", "--move", "All"]).len(), 3);
    assert_eq!(bench.goes(&["do", ".", "--named", "notes", "--find", "no", "--replace", "foot"]), ["foottes.txt"]);
    bench.ok(&[&once[..], &["--yes"]].concat());
    assert!(bench.has("Bills/acme invoice.pdf") && !bench.has(".sorta/config"), "no rule is saved");
    bench.ok(&["undo", ".", "--yes"]);
    assert!(bench.has("acme invoice.pdf"));

    for incomplete in [&["--move", "x"][..], &["--name", "a"], &["--name", "a", "--replace", "b"]] {
        assert_eq!(bench.error(&[&["do", "."], incomplete].concat()), (1, "usage".into()), "{incomplete:?}");
    }
    assert_eq!(bench.json(&["do", ".", "--every", "--older-than", "soon"]).0, 2);
    assert_eq!(bench.json(&["do", ".", "--every", "--move", "x", "--trash"]).0, 2);
    let run = ["do", ".", "--every", "--move", "x", "--run", "echo"];
    assert_eq!(bench.error(&run), (1, "command_not_allowed".into()));
    assert_eq!(bench.error(&["rules", "allow", "--command", "echo"]), (1, "not_interactive".into()));
    bench.ok(&["rules", "allow", "--command", "echo", "--yes"]);
    bench.ok(&run);
}

#[test]
fn rules_can_be_changed_from_the_command_line() {
    let bench = Bench::new(&[("a.epub", "a"), ("b.log", "b")]);
    assert_eq!(bench.ok(&["rules", "path"])["exists"], false);
    assert_eq!(bench.ok(&["rules"])["rules"], serde_json::json!([]), "a new folder has none");
    bench.ok(&["templates", "use", "By type"]);
    bench.ok(&["rules", "add", "--type", "epub", "--name", "a, z", "--not-name", "draft", "--move", "Books"]);
    bench.ok(&["rules", "ignore", "*.log"]);
    assert!(bench.has(".sorta/config"), "they are for this folder");
    let first = || bench.ok(&["rules"])["rules"][0].clone();
    let rule = first();
    assert_eq!((&rule["number"], &rule["move"]), (&1.into(), &"Books".into()));
    assert_eq!((&rule["type"], &rule["name"]), (&serde_json::json!(["epub"]), &serde_json::json!([["a", "z"]])));
    assert_eq!(rule["not_name"], serde_json::json!(["draft"]));
    assert_eq!(bench.goes(&["sort", "."]), ["Books/a.epub"]);
    assert_eq!(bench.ok(&["why", "b.log"])["pattern"], "*.log");
    assert_eq!(bench.ok(&["why", "a.epub"])["taken_by"], 1);

    // Each flag replaces its own part.
    bench.ok(&["rules", "edit", "Books", "--title", "Sagas", "--older-than", "1 day", "--without", "not-name"]);
    let rule = first();
    assert_eq!((&rule["title"], &rule["older_than"]), (&"Sagas".into(), &"1 day".into()));
    assert_eq!((&rule["name"], &rule["not_name"]), (&serde_json::json!([["a", "z"]]), &().into()));
    bench.ok(&["rules", "edit", "Sagas", "--without", "older-than,name,title", "--trash"]);
    let rule = first();
    assert_eq!((&rule["trash"], &rule["move"], &rule["title"]), (&true.into(), &().into(), &"Trash".into()));
    bench.ok(&["rules", "edit", "1", "--move", "Books"]);
    assert_eq!(first()["trash"], serde_json::Value::Null);

    bench.ok(&["rules", "off", "Books"]);
    assert_eq!(first()["off"], true);
    assert_ne!(bench.goes(&["sort", "."]), ["Books/a.epub"]);
    bench.ok(&["rules", "on", "1"]);
    bench.ok(&["rules", "move", "Books", "2"]);
    assert_eq!(first()["title"], "Documents");
    assert_eq!(bench.goes(&["sort", "."]), ["Documents/a.epub"]);
    bench.ok(&["rules", "add", "--every", "--move", "Rest"]);
    let rules = bench.ok(&["rules"]);
    let count = rules["rules"].as_array().unwrap().len();
    assert_eq!(rules["rules"][count - 1]["every"], true);
    assert_eq!(bench.error(&["rules", "move", "Rest", "1"]), (1, "usage".into()));

    bench.ok(&["rules", "add", "--type", "mobi", "--move", "Books"]);
    assert_eq!(bench.error(&["rules", "edit", "Books", "--clean"]), (1, "rule_ambiguous".into()));
    bench.ok(&["rules", "remove", "Books"]);
    assert_eq!(bench.error(&["rules", "remove", "Books"]), (1, "rule_not_found".into()));
    let dry = bench.ok(&["rules", "remove", "Documents", "--dry-run"]);
    assert_eq!(dry["saved"], false);
    assert_eq!(first()["title"], "Documents");

    std::fs::create_dir(bench.dir.join("other")).unwrap();
    bench.ok(&["rules", "add", "--type", "mkv", "--move", "Films", "--in", "other"]);
    assert_eq!(bench.ok(&["rules", "--in", "other"])["rules"][0]["move"], "Films");
    assert_ne!(first()["move"], "Films");
}

#[test]
fn saving_a_rule_says_that_nothing_watches_and_shows_the_folder_to_the_app() {
    let bench = Bench::new(&[("a", "1")]);
    let added = bench.temp.path().join("data/added");
    let saved = bench.ok(&["rules", "add", "--every", "--move", "All"]);
    assert_eq!(saved["watching"], false);
    let folder = bench.dir.canonicalize().unwrap();
    assert!(std::fs::read_to_string(&added).unwrap().trim().ends_with(folder.file_name().unwrap().to_str().unwrap()));
    assert!(bench.text(&["rules", "off", "All"]).contains("sorta watch"));
    assert_eq!(bench.ok(&["large", "."])[0]["path"], "a");
}

#[test]
fn templates_go_into_folders() {
    let bench = Bench::new(&[("a.log", "a"), ("b.bak", "b")]);
    let titles = |value: serde_json::Value| -> Vec<String> {
        let list = value["templates"].as_array().unwrap().iter();
        list.map(|one| one["title"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(titles(bench.ok(&["templates"])), ["By type", "By month"]);
    bench.ok(&["templates", "add", "--type", "log", "--move", "Logs", "--title", "Leftovers"]);
    bench.ok(&["templates", "add", "--type", "bak", "--move", "Old", "--into", "leftovers"]);
    let taken = ["templates", "add", "--every", "--move", "x", "--title", "by type"];
    assert_eq!(bench.error(&taken), (1, "template_exists".into()));
    bench.ok(&["templates", "use", "Leftovers", "--in", "."]);
    bench.ok(&["templates", "use", "3", "--in", "."]);
    let rules = bench.ok(&["rules"]);
    assert_eq!((&rules["rules"][0]["move"], &rules["rules"][1]["move"]), (&"Old".into(), &"Logs".into()));
    assert_eq!(rules["rules"].as_array().unwrap().iter().filter(|rule| rule["move"] == "Logs").count(), 1);
    assert_eq!(bench.goes(&["sort", "."]), ["Logs/a.log", "Old/b.bak"]);

    bench.ok(&["templates", "remove", "Leftovers"]);
    assert_eq!(bench.error(&["templates", "save", "1", "2"]), (1, "usage".into()));
    bench.ok(&["templates", "save", "2", "1", "--title", "Mine"]);
    let mine = bench.ok(&["templates"])["templates"][2].clone();
    assert_eq!((&mine["title"], &mine["rules"][0]["move"]), (&"Mine".into(), &"Old".into()));
    assert_eq!(bench.error(&["templates", "remove", "Leftovers"]), (1, "template_not_found".into()));
}

#[test]
fn a_rules_file_from_before_sorts_the_same_after_a_change() {
    let bench = Bench::new(&[("tax.pdf", "a"), ("b.pdf", "b"), ("c.txt", "c"), ("d.md", "d")]);
    let old = "rules:\n  - {folder: Papers, keywords: [.pdf]}\n  - {folder: Tax, keywords: [tax]}\n  \
               - {folder: Rest, catch_all: true}\n";
    std::fs::create_dir(bench.dir.join(".sorta")).unwrap();
    std::fs::write(bench.dir.join(".sorta/config"), old).unwrap();
    let places = || -> Vec<String> {
        let preview = bench.ok(&["sort", "."]);
        let changes = preview["changes"].as_array().unwrap().iter();
        changes.map(|op| op["to"].as_str().unwrap().to_owned()).collect()
    };
    let before = places();
    assert_eq!(before.len(), 4);
    assert!(["Tax/tax.pdf", "Papers/b.pdf", "Rest/c.txt"].iter().all(|to| before.iter().any(|other| other == to)));
    bench.ok(&["rules", "add", "--type", "md,pdf", "--move", "Notes"]);
    let after = places();
    assert!(after.contains(&"Notes/tax.pdf".to_owned()), "the new rule is on top: {after:?}");
    bench.ok(&["rules", "remove", "Notes"]);
    assert_eq!(places(), before);
}

#[test]
fn looking_changes_nothing() {
    let bench = Bench::new(&[("a", "1")]);
    assert_eq!(bench.ok(&["recover"]), serde_json::json!([]));
    assert_eq!(bench.ok(&["watch"])["folders"], serde_json::json!([]));
    assert!(bench.text(&["guide"]).contains("sorta apply TOKEN"));
}

#[test]
fn names_can_be_built_cleaned_and_replaced() {
    let bench = Bench::new(&[("Beach 2026-05-04 at 09.14 (1).txt", "1"), ("Lamp_final_v2.png", "2")]);
    let to = |args: &[&str]| bench.goes(&[&["do", ".", "--every"], args].concat());
    assert_eq!(to(&["--clean"]), ["Beach 2026-05-04 09.14.txt", "Lamp.png"]);
    assert_eq!(to(&["--clean", "--rename", "{folder} {number:2}"]), ["my files 01.txt", "my files 02.png"]);
    assert_eq!(to(&["--find", "LAMP", "--replace", "Light"]), ["Light_final_v2.png"]);
    assert_eq!(to(&["--find", r"_v(\d)", "--replace", " ${1}", "--regex"]), ["Lamp_final 2.png"]);
    assert_eq!(to(&["--case", "kebab", "--clean"]), ["beach-2026-05-04-09.14.txt", "lamp.png"]);
    let skipped = bench.ok(&["do", ".", "--every", "--rename", "{artist}"]);
    assert_eq!(skipped["skipped"].as_array().unwrap().len(), 2);
    assert_eq!(bench.error(&["do", ".", "--every", "--find", "(", "--regex"]), (1, "invalid_regex".into()));
    assert_eq!(bench.json(&["do", ".", "--every", "--rename", "{nam}"]).0, 2);
}

#[test]
fn a_rule_can_also_name_files() {
    let bench = Bench::new(&[("Acme invoice 2026-03-01 (1).pdf", "a")]);
    bench.ok(&["rules", "add", "--name", "invoice", "--move", "Bills", "--rename", "{date} {name}", "--clean"]);
    assert_eq!(bench.ok(&["rules"])["rules"][0]["rename"], "{date} {name}");
    assert!(bench.text(&["sort", "."]).contains("Acme invoice 2026-03-01 (1).pdf → 2026-03-01 Acme invoice.pdf"));
    bench.ok(&["sort", ".", "--yes"]);
    assert!(bench.has("Bills/2026-03-01 Acme invoice.pdf"));
    bench.ok(&["undo", ".", "--yes"]);
    assert!(bench.has("Acme invoice 2026-03-01 (1).pdf"));
}

/// This one uses the system's real Trash, and takes the file back out.
#[test]
fn a_rule_can_ask_for_more_than_a_name_and_use_the_trash() {
    let big = "x".repeat(3000);
    let bench = Bench::new(&[("sorta-test.dmg", &big), ("small.dmg", "x"), ("2025-03-04 note.xyz", "n")]);
    bench.ok(&["rules", "add", "--smaller-than", "1MB", "--move", "Archive/{year}-{month}"]);
    bench.ok(&["rules", "add", "--type", "dmg", "--larger-than", "2 KB", "--trash"]);
    let trash = bench.ok(&["rules"])["rules"][0].clone();
    assert_eq!((&trash["trash"], &trash["larger_than"]), (&true.into(), &"2 KB".into()));
    assert!(bench.text(&["rules"]).contains("--type dmg --larger-than \"2 KB\" --trash"));

    let to = bench.goes(&["sort", "."]);
    assert_eq!((to[0].as_str(), to[2].as_str()), ("Archive/2025-03/2025-03-04 note.xyz", "Trash/sorta-test.dmg"));
    assert!(to[1].starts_with("Archive/20") && to[1].ends_with("/small.dmg"), "it is from today: {}", to[1]);
    bench.ok(&["sort", ".", "--yes"]);
    assert!(!bench.has("sorta-test.dmg") && !bench.has("Trash"));
    bench.ok(&["undo", ".", "--yes"]);
    assert!(bench.has("sorta-test.dmg") && bench.has("small.dmg"));
}

/// So does this one.
#[test]
fn extra_copies_can_go_to_the_trash() {
    let bench = Bench::new(&[("sorta-a.txt", "same"), ("b/sorta-copy.txt", "same")]);
    let copies = ["do", ".", "--extra-copy", "--trash", "--subfolders"];
    let preview = bench.ok(&copies);
    assert_eq!(
        (&preview["changes"][0]["kind"], &preview["changes"][0]["from"]),
        (&"trash".into(), &"b/sorta-copy.txt".into())
    );
    let group = &preview["duplicate_groups"][0];
    assert_eq!(group["keep"], "sorta-a.txt");
    let keep = format!("{}=b/sorta-copy.txt", group["id"].as_str().unwrap());
    assert_eq!(bench.ok(&[&copies[..], &["--keep", &keep]].concat())["changes"][0]["from"], "sorta-a.txt");
    bench.ok(&["apply", preview["token"].as_str().unwrap()]);
    assert!(bench.has("sorta-a.txt") && !bench.has("b/sorta-copy.txt") && !bench.has(".sorta"));
    bench.ok(&["undo", ".", "--yes"]);
    assert!(bench.has("b/sorta-copy.txt"));
}

#[test]
fn a_copy_in_another_folder_has_to_be_picked() {
    let bench = Bench::new(&[("a.txt", "same"), ("work/b.txt", "same"), ("a (1).txt", "same")]);
    let copies = ["do", ".", "--extra-copy", "--subfolders", "--move", "Extras"];
    let preview = bench.ok(&copies);
    let optional = |from: &str| {
        let changes = preview["changes"].as_array().unwrap();
        changes.iter().find(|change| change["from"] == from).unwrap()["optional"].clone()
    };
    assert_eq!((optional("a (1).txt"), optional("work/b.txt")), (false.into(), true.into()));
    let text = bench.text(&copies);
    assert!(text.contains("Also identical, not picked (1)"), "{text}");
    bench.ok(&[&copies[..], &["--yes"]].concat());
    assert!(bench.has("work/b.txt") && bench.has("Extras/a (1).txt"));
}

/// A stand-in for the app: it notes what it was asked and changes its settings the way the app does.
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn watching_is_up_to_the_app() {
    use std::os::unix::fs::PermissionsExt;

    let bench = Bench::new(&[("a", "1")]);
    let data = bench.temp.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let app = bench.temp.path().join("app");
    let settings = data.join("app.json");
    let script = format!(
        "#!/bin/sh\n\
         [ \"$2\" = --watch ] && on=true || on=false\n\
         printf '{{\"program\":\"%s\",\"folders\":[{{\"path\":\"%s\",\"automatic\":%s}}]}}' \"$0\" \"$3\" $on > '{}'\n",
        settings.display()
    );
    std::fs::write(&app, script).unwrap();
    std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(&settings, serde_json::json!({"program": app}).to_string()).unwrap();

    assert_eq!(bench.ok(&["watch", "."])["watching"], true);
    assert_eq!(bench.ok(&["watch"])["folders"][0]["watching"], true);
    let mut paused: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    paused["paused"] = true.into();
    std::fs::write(&settings, paused.to_string()).unwrap();
    assert_eq!(bench.ok(&["unwatch", ".", "--dry-run"])["changed"], false);
    assert_eq!(bench.ok(&["unwatch", "."])["changed"], true);
    let saved: Value = serde_json::from_slice(&std::fs::read(&settings).unwrap()).unwrap();
    assert_eq!(saved["folders"][0]["automatic"], false);
    assert_eq!(bench.ok(&["unwatch", "."])["changed"], false);
    assert_eq!(bench.ok(&["watch"])["folders"][0]["watching"], false);
}

#[test]
fn an_agent_can_choose_every_move() {
    let files = [("IMG_1.jpg", "1"), ("scan.pdf", "2"), ("a", "3"), ("b", "4"), ("old/deep.txt", "5"), ("taken", "6")];
    let bench = Bench::new(&files);
    let list = bench.temp.path().join("list.json");
    let list = list.to_str().unwrap();
    let write = |text: &str| std::fs::write(list, text).unwrap();
    write(
        r#"{"IMG_1.jpg": "Lisbon/Tram.jpg", "scan.pdf": "Taxes/", "a": "Shopping list", "b": "taken",
            "old/deep.txt": "new/deep.txt", "missing": "x", "taken": "taken"}"#,
    );
    let preview = bench.ok(&["move", ".", list]);
    let kinds: Vec<_> = preview["changes"].as_array().unwrap().iter().map(|c| (&c["to"], &c["kind"])).collect();
    assert_eq!(kinds.len(), 4, "{preview}");
    assert!(kinds.contains(&(&"Shopping list".into(), &"rename".into())), "{preview}");
    assert_eq!(preview["skipped"].as_array().unwrap().len(), 2, "{preview}");
    bench.ok(&["apply", preview["token"].as_str().unwrap()]);
    for rel in ["Lisbon/Tram.jpg", "Taxes/scan.pdf", "Shopping list", "b", "new/deep.txt", "taken"] {
        assert!(bench.has(rel), "{rel}");
    }
    bench.ok(&["undo", ".", "--yes"]);
    assert!(files.iter().all(|(rel, _)| bench.has(rel)));

    for outside in ["../x", "/x", ".sorta/x", "x/../../y"] {
        write(&format!(r#"{{"a": "{outside}"}}"#));
        let (code, value) = bench.json(&["move", ".", list, "--yes"]);
        let changed = value["result"]["changes"].as_array().is_some_and(|changes| !changes.is_empty());
        assert!(!changed && bench.has("a"), "{outside}: {code} {value}");
    }
    write("[]");
    assert_eq!(bench.error(&["move", ".", list]), (1, "invalid_list".into()));
}

#[test]
fn a_list_can_come_from_standard_input() {
    use std::io::Write;
    let bench = Bench::new(&[("a", "1")]);
    let mut command = bench.command(&["move", ".", "--yes"]);
    let mut child = command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(br#"{"a": "b/c"}"#).unwrap();
    assert!(child.wait().unwrap().success());
    assert!(bench.has("b/c"));
}

#[test]
fn mistakes_are_json_too() {
    let bench = Bench::new(&[("a", "")]);
    assert_eq!(bench.error(&["sort"]), (2, "usage".into()));
    assert_eq!(bench.error(&["sort", "missing"]), (1, "invalid_root".into()));
    assert_eq!(bench.error(&["apply", "../../x"]), (1, "preview_not_found".into()));
    assert_eq!(bench.error(&["sort", ".", "--rules", "nope"]), (1, "config_not_found".into()));
    let out = bench.command(&["nonsense"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn agents_can_read_the_skill() {
    let bench = Bench::new(&[("a", "1")]);
    let skill = bench.text(&["skill"]);
    let (head, body) = skill.strip_prefix("---\n").unwrap().split_once("\n---\n").unwrap();
    let fields: Vec<_> = head.lines().filter_map(|line| line.split_once(": ")).collect();
    assert_eq!(fields.iter().map(|(name, _)| *name).collect::<Vec<_>>(), ["name", "description"]);
    assert_eq!(fields[0].1, "sorta");
    assert!(fields[1].1.len() < 1024 && !fields[1].1.contains(": "), "it must stay plain YAML");
    assert!(body.contains("sorta guide"));
}

#[cfg(unix)]
#[test]
fn a_file_name_cannot_talk_to_the_terminal() {
    let bench = Bench::new(&[("\u{1b}[2Jgone\nLeft alone.txt", "a"), ("\u{202e}txt.exe", "b")]);
    bench.rules("rules:\n  - folder: Text\n    keywords: [.txt, .exe]\n");
    let shown = [
        bench.text(&["sort", "."]),
        bench.text(&["large", "."]),
        bench.text(&["sort", ".", "--yes"]),
        bench.text(&["undo", "."]),
        bench.text(&["history"]),
    ];
    for text in &shown {
        assert!(!text.contains(['\u{1b}', '\u{202e}']) && !text.lines().any(|line| line.starts_with("Left")), "{text}");
    }
    assert!(shown[0].contains("gone\\nLeft alone.txt"), "{}", shown[0]);
}

#[cfg(unix)]
#[test]
fn the_undo_command_works_as_printed() {
    let bench = Bench::new(&[]);
    let dir = bench.temp.path().join("it's $HOME \"now\"");
    std::fs::create_dir_all(dir.join(".sorta")).unwrap();
    std::fs::write(dir.join("a.txt"), "a").unwrap();
    std::fs::write(dir.join(".sorta/config"), "rules:\n  - folder: Text\n    keywords: [.txt]\n").unwrap();
    std::fs::create_dir_all(&bench.dir).unwrap();
    let text = bench.text(&["sort", dir.to_str().unwrap(), "--yes"]);
    let line = text.lines().find_map(|line| line.strip_prefix("To put them back: sorta ")).unwrap();
    let mut shell = Command::new("sh");
    shell.args(["-c", &format!("'{}' {line} --yes", env!("CARGO_BIN_EXE_sorta"))]);
    let out = shell.env("SORTA_DIR", bench.temp.path().join("data")).output().unwrap();
    assert!(out.status.success() && dir.join("a.txt").exists(), "{line}\n{}", String::from_utf8_lossy(&out.stderr));
}

/// Adds folders to the sidebar of the app.
fn in_the_app(bench: &Bench, folders: &[&str]) {
    let folders: Vec<Value> =
        folders.iter().map(|name| serde_json::json!({"path": bench.dir.join(name), "automatic": false})).collect();
    let data = bench.temp.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let settings = serde_json::json!({"folders": folders, "language": "en"});
    std::fs::write(data.join("app.json"), settings.to_string()).unwrap();
}

#[test]
fn words_sort_files_of_every_folder_as_one_change() {
    let files =
        [("Inbox/a.pdf", "a"), ("Inbox/b.txt", "b"), ("Desk/a.pdf", "other"), ("Desk/c.pdf", "c"), ("Work/w.txt", "w")];
    let bench = Bench::new(&files);
    in_the_app(&bench, &["Inbox", "Desk", "Work"]);
    let preview = bench.ok(&["say", "pdfs to Work"]);
    assert_eq!((&preview["status"], &preview["rule"]["type"]), (&"preview".into(), &serde_json::json!(["pdf"])));
    let folders = preview["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 2, "{preview}");
    assert!(bench.has("Inbox/a.pdf") && bench.has("Desk/a.pdf"));

    let tokens: Vec<&str> = folders.iter().map(|folder| folder["token"].as_str().unwrap()).collect();
    let applied = bench.ok(&[&["apply"], &tokens[..]].concat());
    assert_eq!(applied["folders"].as_array().unwrap().len(), 2, "{applied}");
    // Both files called a.pdf are there.
    assert!(bench.has("Work/a.pdf") && bench.has("Work/a 2.pdf") && bench.has("Work/c.pdf"));
    let history = bench.ok(&["history"]);
    assert!(history[0]["batch"].is_string() && history[0]["batch"] == history[1]["batch"], "{history}");
    for record in history.as_array().unwrap() {
        bench.ok(&["undo", "--id", record["id"].as_str().unwrap(), "--yes"]);
    }
    assert!(bench.has("Inbox/a.pdf") && bench.has("Desk/a.pdf") && bench.has("Desk/c.pdf"));
}

#[test]
fn only_some_files_of_what_the_words_say_move() {
    let bench = Bench::new(&[("Inbox/a.pdf", "a"), ("Desk/c.pdf", "c"), ("Work/w.txt", "w")]);
    in_the_app(&bench, &["Inbox", "Desk", "Work"]);
    let preview = bench.ok(&["say", "pdfs", "to", "Work"]);
    let folders = preview["folders"].as_array().unwrap();
    let tokens: Vec<&str> = folders.iter().map(|folder| folder["token"].as_str().unwrap()).collect();
    let id = folders.iter().flat_map(|folder| folder["changes"].as_array().unwrap());
    let id = id.clone().find(|op| op["from"] == "c.pdf").unwrap()["id"].as_str().unwrap();
    bench.ok(&[&["apply"], &tokens[..], &["--only", id]].concat());
    assert!(bench.has("Inbox/a.pdf") && bench.has("Work/c.pdf"));
}

#[test]
fn words_that_are_not_clear_change_nothing() {
    let bench = Bench::new(&[("Inbox/a.pdf", "a"), ("Desk/c.pdf", "c")]);
    assert_eq!(bench.error(&["say", "pdfs to Work"]), (1, "no_folders".into()));
    in_the_app(&bench, &["Inbox", "Desk"]);
    let unclear = bench.ok(&["say", "pdfs in Nowhere to Work"]);
    assert_eq!(unclear["status"], "unclear");
    assert!(unclear["why"].as_str().unwrap().contains("Nowhere"), "{unclear}");
    assert_eq!(bench.error(&["say", "old pdfs to Work", "--yes"]), (1, "not_understood".into()));

    let found = bench.ok(&["say", "pdfs in Desk", "--yes"]);
    assert_eq!((&found["status"], &found["folders"][0]["files"][0]["path"]), (&"found".into(), &"c.pdf".into()));
    let one = bench.ok(&["say", "pdfs to Work", "--in", "Desk"]);
    assert_eq!(one["looked_in"].as_array().unwrap().len(), 1, "{one}");
    bench.ok(&["say", "pdfs in Desk to Work", "--yes"]);
    assert!(bench.has("Desk/Work/c.pdf") && bench.has("Inbox/a.pdf"));
}

#[test]
fn what_words_leave_out_keeps_the_folder_of_in() {
    let bench = Bench::new(&[("Inbox/a.pdf", "a"), ("Inbox/Old/o.pdf", "o"), ("Desk/b.pdf", "b")]);
    in_the_app(&bench, &["Inbox", "Desk"]);
    bench.ok(&["say", "pdfs except in Old to Docs", "--in", "Inbox", "--yes"]);
    assert!(bench.has("Inbox/Docs/a.pdf") && bench.has("Inbox/Old/o.pdf") && bench.has("Desk/b.pdf"));
}

#[test]
fn a_folder_that_words_leave_out_is_the_one_inside_where_they_look() {
    let bench = Bench::new(&[("Inbox/a.pdf", "a"), ("Inbox/Work/w.pdf", "w"), ("Work/top.pdf", "t")]);
    in_the_app(&bench, &["Inbox", "Work"]);
    bench.ok(&["say", "pdfs in Inbox except Work to Docs", "--yes"]);
    assert!(bench.has("Inbox/Docs/a.pdf") && bench.has("Inbox/Work/w.pdf") && bench.has("Work/top.pdf"));
}

#[test]
fn where_words_send_files_is_the_folder_that_is_there() {
    let files = [("Inbox/a.pdf", "a"), ("Inbox/Work/x.txt", "x"), ("Docs/Work/d.pdf", "d"), ("Work/top.txt", "t")];
    let bench = Bench::new(&files);
    in_the_app(&bench, &["Inbox", "Docs", "Work"]);
    // Not `Work,` with the comma.
    bench.ok(&["say", "pdfs in Inbox to Work, please", "--yes"]);
    assert!(bench.has("Inbox/Work/a.pdf"));
    bench.ok(&["say", "txt files in Inbox including subfolders to work/sub", "--yes"]);
    assert!(bench.has("Inbox/Work/sub/x.txt"));
    // Out of the `Work` in Docs, into the one of the sidebar.
    bench.ok(&["say", "pdfs in Docs/Work to Work", "--yes"]);
    assert!(bench.has("Work/d.pdf"));
}

#[test]
fn yes_with_a_dry_run_is_refused_wherever_they_are_written() {
    let bench = Bench::new(&[("a.pdf", "a")]);
    in_the_app(&bench, &["."]);
    for args in [["--yes", "say", "pdfs to Docs", "--dry-run"], ["--dry-run", "say", "pdfs to Docs", "--yes"]] {
        assert_eq!(bench.error(&args), (2, "usage".into()), "{args:?}");
        assert!(bench.has("a.pdf"), "{args:?} moved the file");
    }
}

#[test]
fn dry_runs_reject_commands_that_cannot_preview() {
    let b = Bench::new(&[("a.txt", "one")]);
    let preview = b.ok(&["do", ".", "--type", "txt", "--move", "Docs"]);
    let token = preview["token"].as_str().unwrap();
    for args in [
        vec!["apply", token, "--dry-run"],
        vec!["--dry-run", "apply", token, token],
        vec!["recover", "--dry-run"],
        vec!["recover", "--dismiss", "--dry-run"],
    ] {
        assert_eq!(b.error(&args).1, "usage");
    }
    assert!(b.dir.join("a.txt").exists(), "dry run moved the file");
    assert!(!b.dir.join("Docs/a.txt").exists());
}

#[test]
fn anyway_counts_for_words_too() {
    let bench = Bench::new(&[("proj/.git/HEAD", "x"), ("proj/a.pdf", "a")]);
    in_the_app(&bench, &["proj"]);
    assert_eq!(bench.error(&["say", "pdfs to Docs"]).1, "protected_folder");
    let preview = bench.ok(&["say", "pdfs to Docs", "--anyway"]);
    assert_eq!(preview["folders"][0]["changes"].as_array().unwrap().len(), 1, "{preview}");
}

#[test]
fn an_editor_is_not_opened_for_a_dry_run() {
    let bench = Bench::new(&[("a.txt", "a")]);
    assert_eq!(bench.error(&["rules", "open", "--dry-run"]).1, "usage");
    assert!(!bench.has(".sorta"), "the folder got rules of its own");
}

#[cfg(unix)]
#[test]
fn why_follows_links_to_the_folder() {
    let bench = Bench::new(&[("a.txt", "a")]);
    bench.rules(RULES);
    std::os::unix::fs::symlink(&bench.dir, bench.temp.path().join("link")).unwrap();
    let why = bench.ok(&["why", "../link/a.txt", "--in", "."]);
    assert_eq!((&why["path"], &why["taken_by"]), (&"a.txt".into(), &1.into()), "{why}");
    let why = bench.ok(&["why", "../my files/a.txt", "--in", "../link"]);
    assert_eq!(why["path"], "a.txt", "{why}");
}

#[cfg(unix)]
#[test]
fn an_argument_that_is_not_text_is_refused_and_nothing_panics() {
    use std::os::unix::ffi::OsStrExt;
    let bench = Bench::new(&[("a.txt", "a")]);
    let out = bench.command(&[]).arg(std::ffi::OsStr::from_bytes(b"\xff")).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", String::from_utf8_lossy(&out.stderr));
}

#[cfg(unix)]
#[test]
fn the_list_of_rules_says_which_ones_do_nothing_in_this_folder() {
    let bench = Bench::new(&[("a.pub", "a")]);
    bench.rules("rules:\n  - {folder: .ssh, keywords: [.pub]}\n");
    let out = bench.command(&["rules", "list"]).env("HOME", &bench.dir).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("(does nothing:"), "{text}");
}
