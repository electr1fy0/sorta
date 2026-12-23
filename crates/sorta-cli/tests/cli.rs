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

    fn has(&self, rel: &str) -> bool {
        Path::new(&self.dir).join(rel).exists()
    }
}

const RULES: &str = "Docs = .txt; Pics = .png, .jpg";

#[test]
fn preview_apply_undo() {
    let bench = Bench::new(&[("a.txt", "a"), ("b.png", "b"), ("c.zip", "c"), ("deep/d.txt", "d")]);
    let preview = bench.ok(&["sort", ".", "--inline", RULES]);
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
    let text = bench.text(&["sort", ".", "--inline", RULES]);
    assert!(text.contains("Docs (1)\n  a.txt\n") && text.contains("sorta apply "), "{text}");
    bench.text(&["sort", ".", "--inline", RULES, "--dry-run"]);
    assert!(bench.has("a.txt"));
    let text = bench.text(&["s", ".", "--inline", RULES, "-y"]);
    assert!(text.starts_with("Moved 1 file.\nTo put them back: sorta undo \""), "{text}");
    assert!(bench.has("Docs/a.txt"));
}

#[test]
fn a_project_needs_a_deliberate_yes() {
    let bench = Bench::new(&[(".git/HEAD", "x"), ("a.txt", "a"), ("inner/go.mod", "x"), ("inner/b.txt", "b")]);
    let sort = ["sort", ".", "-r", "--inline", RULES];
    assert_eq!(bench.error(&sort), (1, "protected_folder".into()));
    let out = bench.command(&sort).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("--anyway"));
    let preview = bench.ok(&[&sort[..], &["--anyway"]].concat());
    assert_eq!(preview["changes"].as_array().unwrap().len(), 1);
    assert_eq!(preview["skipped"][0]["path"], "inner");
    bench.ok(&["apply", preview["token"].as_str().unwrap()]);
    bench.ok(&["undo", ".", "--yes"]);
    assert!(bench.has("a.txt"));
    assert_eq!(bench.text(&["check-ignore", "inner/b.txt"]).trim(), "inner/b.txt is left alone: inner is a project");
}

#[test]
fn a_recursive_sort_looks_into_subfolders() {
    let bench = Bench::new(&[("one/a.txt", "a"), ("one/two/b.txt", "b")]);
    let count = |args: &[&str]| {
        let args = [&["sort", ".", "--inline", RULES], args].concat();
        bench.ok(&args)["changes"].as_array().unwrap().len()
    };
    assert_eq!((count(&[]), count(&["--recurse-level", "1"]), count(&["-r"])), (0, 1, 2));
}

#[test]
fn duplicates_are_set_aside_or_deleted() {
    let files = [("a.txt", "same"), ("b/c.txt", "same"), ("d.txt", "diff")];
    let bench = Bench::new(&files);
    let preview = bench.ok(&["duplicates", "."]);
    let group = &preview["duplicate_groups"][0];
    assert_eq!(group["keep"], "a.txt");
    let keep = format!("{}=b/c.txt", group["id"].as_str().unwrap());
    bench.ok(&["duplicates", ".", "--keep", &keep, "--yes"]);
    assert!(bench.has("b/c.txt") && bench.has(".sorta/duplicates/a.txt") && !bench.has("a.txt"));

    let bench = Bench::new(&files);
    assert_eq!(bench.error(&["duplicates", ".", "--nuke"]), (1, "confirmation_required".into()));
    let deleted = bench.ok(&["dupl", ".", "--nuke", "--yes"]);
    assert_eq!((&deleted["count"], &deleted["freed"]), (&1.into(), &4.into()));
    assert!(bench.has("a.txt") && !bench.has("b/c.txt") && !bench.has(".sorta"));
}

#[test]
fn rules_can_be_changed_from_the_command_line() {
    let bench = Bench::new(&[("a.epub", "a"), ("b.log", "b")]);
    assert_eq!(bench.ok(&["config", "path"])["exists"], false);
    bench.ok(&["config", "add", "Books = .epub, novel"]);
    bench.ok(&["config", "add", "!*.log"]);
    let rules = bench.ok(&["config", "list"]);
    assert_eq!(rules["rules"][0]["words"], serde_json::json!([".epub", "novel"]));
    assert_eq!(bench.ok(&["sort", "."])["changes"][0]["to"], "Books/a.epub");
    assert_eq!(bench.ok(&["check-ignore", "b.log"])["pattern"], "*.log");
    bench.ok(&["config", "remove", "Books"]);
    bench.ok(&["config", "add", "Sagas = .epub, .pdf", "--and", "a, z", "--and", "!draft"]);
    let rules = bench.ok(&["config", "list"]);
    assert_eq!(rules["rules"][0]["all_of"], serde_json::json!([[".epub", ".pdf"], ["a", "z"], ["!draft"]]));
    assert_eq!(bench.ok(&["sort", "."])["changes"][0]["to"], "Sagas/a.epub");
    bench.ok(&["config", "off", "Sagas"]);
    assert_eq!(bench.ok(&["config", "list"])["rules"][0]["off"], true);
    assert_ne!(bench.ok(&["sort", "."])["changes"][0]["to"], "Sagas/a.epub");
    bench.ok(&["config", "on", "Sagas"]);
    assert_eq!(bench.ok(&["sort", "."])["changes"][0]["to"], "Sagas/a.epub");
    assert_eq!(bench.error(&["config", "off", "Books"]), (1, "rule_not_found".into()));
    bench.ok(&["config", "add", "Later = .mobi", "--name", "Sagas"]);
    bench.ok(&["config", "remove", "Sagas"]);
    let rules = bench.ok(&["config", "list"]);
    assert_eq!((&rules["rules"][0]["folder"], &rules["rules"][0]["name"]), (&"Sagas".into(), &().into()));
    bench.ok(&["config", "remove", "Sagas"]);
    assert_eq!(bench.error(&["config", "remove", "Books"]), (1, "rule_not_found".into()));
    assert!(bench.has(".sorta/config"), "they are for this folder");
    assert_eq!(bench.error(&["config", "init", "."]), (1, "already_exists".into()));
    std::fs::create_dir(bench.dir.join("other")).unwrap();
    bench.ok(&["config", "add", "Films = .mkv", "--in", "other"]);
    assert_eq!(bench.ok(&["config", "--in", "other", "list"])["rules"][0]["folder"], "Films");
    assert_ne!(bench.ok(&["config", "list"])["rules"][0]["folder"], "Films");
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
    bench.ok(&["config", "add", "Notes = .md, .pdf"]);
    let after = places();
    assert!(after.contains(&"Notes/tax.pdf".to_owned()), "the new rule is on top: {after:?}");
    bench.ok(&["config", "remove", "Notes"]);
    assert_eq!(places(), before);
}

#[test]
fn renaming_and_looking() {
    let bench = Bench::new(&[("My File.TXT", "12345"), ("b", "1")]);
    let preview = bench.ok(&["rename", ".", "--case", "kebab"]);
    assert_eq!(preview["changes"][0]["to"], "my-file.TXT");
    assert_eq!(bench.ok(&["large", ".", "-n", "1"]), serde_json::json!([{"path": "My File.TXT", "size": 5}]));
    assert_eq!(bench.error(&["rename", "."]), (2, "usage".into()));
    assert_eq!(bench.ok(&["recover"]), serde_json::json!([]));
    assert!(bench.text(&["guide"]).contains("sorta apply TOKEN"));
}

#[test]
fn names_can_be_built_cleaned_and_replaced() {
    let bench = Bench::new(&[("Beach 2026-05-04 at 09.14 (1).txt", "1"), ("Lamp_final_v2.png", "2")]);
    let to = |args: &[&str]| {
        let preview = bench.ok(&[&["rename", "."], args].concat());
        let changes = preview["changes"].as_array().unwrap().clone();
        changes.iter().map(|change| change["to"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(to(&["--clean"]), ["Beach 2026-05-04 09.14.txt", "Lamp.png"]);
    assert_eq!(to(&["--clean", "--pattern", "{folder} {number:2}"]), ["my files 01.txt", "my files 02.png"]);
    assert_eq!(to(&["--find", "LAMP", "--replace", "Light"]), ["Light_final_v2.png"]);
    assert_eq!(to(&["--find", r"_v(\d)", "--replace", " ${1}", "--regex"]), ["Lamp_final 2.png"]);
    assert_eq!(to(&["--preset", "documents", "--clean", "--case", "kebab"]), ["2026-05-04-beach-09.14.txt"]);
    let skipped = bench.ok(&["rename", ".", "--pattern", "{artist}"]);
    assert_eq!(skipped["skipped"].as_array().unwrap().len(), 2);
    assert_eq!(bench.error(&["rename", ".", "--find", "(", "--regex"]), (1, "invalid_regex".into()));
    for bad in [&["--pattern", "{nam}"][..], &["--type", "photos"], &["--regex"], &["--replace", "x"]] {
        assert_eq!(bench.error(&[&["rename", "."], bad].concat()).1, "usage", "{bad:?}");
    }
}

#[test]
fn a_rule_can_also_name_files() {
    let bench = Bench::new(&[("Acme invoice 2026-03-01 (1).pdf", "a")]);
    bench.ok(&["config", "add", "Bills = invoice", "--rename", "{date} {name}", "--clean"]);
    let rules = bench.ok(&["config", "list"]);
    assert_eq!(rules["rules"][0]["rename"], "{date} {name}");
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
    bench.ok(&["config", "add", "Archive/{year}-{month} =", "--smaller-than", "1MB", "--text", " "]);
    bench.ok(&["config", "add", ".dmg", "--trash", "--larger-than", "2 KB"]);
    assert_eq!(bench.error(&["config", "add", "Archive ="]), (1, "invalid_config".into()));
    assert_eq!(bench.error(&["config", "add", "A = .x", "--trash"]), (1, "usage".into()));
    assert_eq!(bench.json(&["config", "add", "A = .x", "--older-than", "soon"]).0, 2);
    let rules = bench.ok(&["config", "list"]);
    let rules = rules["rules"].as_array().unwrap();
    let trash = &rules[0];
    assert_eq!((&trash["trash"], &trash["only_if"]), (&true.into(), &serde_json::json!(["larger than 2 KB"])));
    assert!(bench.text(&["config", "list"]).contains(".dmg, larger than 2 KB"));

    let preview = bench.ok(&["sort", "."]);
    let to: Vec<_> = preview["changes"].as_array().unwrap().iter().map(|op| op["to"].as_str().unwrap()).collect();
    assert_eq!((to[0], to[2]), ("Archive/2025-03/2025-03-04 note.xyz", "Trash/sorta-test.dmg"));
    assert!(to[1].starts_with("Archive/20") && to[1].ends_with("/small.dmg"), "it is from today: {}", to[1]);
    bench.ok(&["sort", ".", "--yes"]);
    assert!(!bench.has("sorta-test.dmg") && !bench.has("Trash"));
    bench.ok(&["undo", ".", "--yes"]);
    assert!(bench.has("sorta-test.dmg") && bench.has("small.dmg"));
    bench.ok(&["config", "remove", "Trash"]);
}

/// So does this one.
#[test]
fn extra_copies_can_go_to_the_trash() {
    let bench = Bench::new(&[("sorta-a.txt", "same"), ("b/sorta-copy.txt", "same")]);
    assert_eq!(bench.json(&["duplicates", ".", "--trash", "--nuke"]).0, 2);
    let preview = bench.ok(&["duplicates", ".", "--trash"]);
    assert_eq!(
        (&preview["changes"][0]["kind"], &preview["changes"][0]["from"]),
        (&"trash".into(), &"b/sorta-copy.txt".into())
    );
    bench.ok(&["apply", preview["token"].as_str().unwrap()]);
    assert!(bench.has("sorta-a.txt") && !bench.has("b/sorta-copy.txt") && !bench.has(".sorta"));
    bench.ok(&["undo", ".", "--yes"]);
    assert!(bench.has("b/sorta-copy.txt"));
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
    let mut command = bench.command(&["mv", ".", "--yes"]);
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
    assert_eq!(bench.error(&["sort", ".", "--config-path", "nope"]), (1, "config_not_found".into()));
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
