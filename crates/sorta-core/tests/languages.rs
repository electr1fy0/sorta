//! Every line that the code says has to be in every language, with the same values in it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::Value;

/// A string literal, as written in the source.
const TEXT: &str = r#""((?:[^"\\]|\\.)*)""#;

fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            sources(&path, found);
        } else if name.ends_with(".rs") && !["i18n.rs", "tests.rs", "scenes.rs"].contains(&name.as_str()) {
            found.push(path);
        }
    }
}

/// The text that a literal stands for.
fn unescaped(literal: &str) -> String {
    let joined = Regex::new(r"\\\n\s*").unwrap().replace_all(literal, "");
    let escape = Regex::new(r"\\u\{([0-9a-fA-F]+)\}|\\(.)").unwrap();
    let meant = |found: &regex::Captures| match (found.get(1), &found.get(2).map(|c| c.as_str())) {
        (Some(code), _) => char::from_u32(u32::from_str_radix(code.as_str(), 16).unwrap()).unwrap().to_string(),
        (None, Some("n")) => "\n".into(),
        (None, Some("t")) => "\t".into(),
        (None, other) => other.unwrap_or_default().into(),
    };
    escape.replace_all(&joined, meant).into_owned()
}

/// The keys that the code asks for, and whether each is about a count.
fn keys() -> BTreeMap<String, bool> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    sources(&crates.join("sorta-core/src"), &mut files);
    sources(&crates.join("sorta-app/src"), &mut files);
    sources(&crates.join("sorta-words/src"), &mut files);
    let line = Regex::new(&format!(r"(?:^|[^\w.])[tn]!\(\s*{TEXT}")).unwrap();
    let count = Regex::new(&format!(r#"(?:\btn!|\bsay_count)\([^"]*?{TEXT},\s*(?:n!\(\s*)?{TEXT}"#)).unwrap();
    let comment = Regex::new(r"(?m)^\s*//.*$").unwrap();
    let mut keys = BTreeMap::new();
    let mut counts = Vec::new();
    for file in files {
        let text = fs::read_to_string(file).unwrap().replace("\r\n", "\n");
        let text = text.split("#[cfg(test)]\nmod ").next().unwrap();
        let text = comment.replace_all(text, "");
        keys.extend(line.captures_iter(&text).map(|found| (unescaped(&found[1]), false)));
        counts.extend(count.captures_iter(&text).map(|found| unescaped(&found[2])));
    }
    keys.extend(counts.into_iter().map(|many| (many, true)));
    keys
}

fn values(line: &str) -> BTreeSet<String> {
    let value = Regex::new(r"\{[a-z_]+\}").unwrap();
    value.find_iter(line).map(|found| found.as_str().to_owned()).collect()
}

#[test]
fn every_language_has_every_line() {
    let keys = keys();
    assert!(keys.len() > 500, "the sources were not read: {} lines", keys.len());
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("lang");
    let mut wrong = Vec::new();
    for code in ["es", "de", "fr", "pt", "hi", "ja", "zh"] {
        let text = fs::read_to_string(folder.join(format!("{code}.json"))).unwrap();
        let lines: BTreeMap<String, Value> = serde_json::from_str(&text).unwrap();
        wrong.extend(lines.keys().filter(|key| !keys.contains_key(*key)).map(|key| format!("{code}: unused {key:?}")));
        for (key, &counted) in &keys {
            let forms: Vec<&str> = match lines.get(key) {
                Some(Value::String(one)) if !counted => vec![one],
                Some(Value::Array(forms)) if counted && forms.len() == 2 => {
                    forms.iter().filter_map(Value::as_str).collect()
                }
                _ => {
                    wrong.push(format!("{code}: missing {key:?}"));
                    continue;
                }
            };
            for form in forms {
                let (mut want, mut have) = (values(key), values(form));
                // A count may be left out of the words, and so may the comma that only English needs.
                if counted {
                    want.remove("{n}");
                    have.remove("{n}");
                }
                want.remove("{comma}");
                have.remove("{comma}");
                if want != have || form.is_empty() || form.contains("##") {
                    wrong.push(format!("{code}: {key:?} became {form:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
