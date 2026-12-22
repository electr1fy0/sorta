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
        command.env_remove("GROQ_API_KEY");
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
    assert_eq!(rules["rules"].as_array().unwrap().last().unwrap()["words"], serde_json::json!([".epub", "novel"]));
    assert_eq!(bench.ok(&["sort", "."])["changes"][0]["to"], "Books/a.epub");
    assert_eq!(bench.ok(&["check-ignore", "b.log"])["pattern"], "*.log");
    bench.ok(&["config", "remove", "Books"]);
    assert_eq!(bench.error(&["config", "remove", "Books"]), (1, "rule_not_found".into()));
    bench.ok(&["config", "init", "."]);
    assert!(bench.has(".sorta/config"));
}

#[test]
fn renaming_and_looking() {
    let bench = Bench::new(&[("My File.TXT", "12345"), ("b", "1")]);
    let preview = bench.ok(&["rename", ".", "--case", "kebab"]);
    assert_eq!(preview["changes"][0]["to"], "my-file.TXT");
    assert_eq!(bench.ok(&["large", ".", "-n", "1"]), serde_json::json!([{"path": "My File.TXT", "size": 5}]));
    assert_eq!(bench.error(&["rename", "."]), (1, "missing_api_key".into()));
    assert_eq!(bench.ok(&["recover"]), serde_json::json!([]));
    assert!(bench.text(&["guide"]).contains("sorta apply TOKEN"));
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
