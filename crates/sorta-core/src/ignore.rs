//! Which files to leave alone, from `.gitignore`, `.sortaignore`, the rules file and built-in
//! names, such as `node_modules` and those of unfinished downloads.

use std::borrow::Cow;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::sync::LazyLock;

use unicode_normalization::{UnicodeNormalization, is_nfc};

use crate::{Error, Result, n};

const BUILT_IN: [&str; 3] = ["node_modules", "__pycache__", "bower_components"];

/// Outside a project, these can be anyone's folders.
const IN_PROJECTS: [&str; 2] = ["vendor", "target"];

/// What browsers, download apps and sync clients call a file that isn't complete. A file next to one of
/// these, such as `film.iso` next to `film.iso.aria2`, isn't complete either.
pub(crate) const UNFINISHED: [&str; 19] = [
    ".part",
    ".partial",
    ".crdownload",
    ".opdownload",
    ".download",
    ".filepart",
    ".crswap",
    ".aria2",
    ".ytdl",
    ".!qb",
    ".!ut",
    ".bc!",
    ".fdmdownload",
    ".dctmp",
    ".xltd",
    ".bt.td",
    ".dtapart",
    ".icloud",
    ".tmp",
];

/// Other files that nobody means to move: the pieces of a video still downloading, backups and autosaves of
/// editors, and the locks of open documents.
const IN_USE: [&str; 8] = ["*.part-frag*", "*~", "#*#", "*.dwl", "*.dwl2", "*.idlk", "*.laccdb", "*.ldb"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreRule {
    pub pattern: String,
    /// The file it came from, `config` or `builtin`. For a folder that is one thing, what it is, such as
    /// `a project`.
    pub source: String,
}

#[derive(Debug, Clone)]
pub struct Ignore {
    rules: Vec<IgnoreRule>,
    /// Where Sorta keeps the rules that can't be in their folder.
    data_dir: PathBuf,
}

/// Why a folder inside the sorted one is left alone.
pub(crate) const OWN_RULES: &str = n!("it has its own rules");

static NEVER: LazyLock<Vec<IgnoreRule>> = LazyLock::new(|| {
    let patterns = UNFINISHED.iter().map(|end| format!("*{end}")).chain(IN_USE.map(str::to_owned));
    patterns.map(|pattern| IgnoreRule { pattern, source: "builtin".to_owned() }).collect()
});

/// The built-in pattern that keeps a file where it is, whatever the rules say. Case doesn't matter.
pub(crate) fn never_touch(name: &str) -> Option<&'static IgnoreRule> {
    let name = name.to_lowercase();
    NEVER.iter().find(|rule| glob(&rule.pattern, &name))
}

impl Ignore {
    /// `extra` holds the patterns from the rules file. `data_dir` is where global settings live.
    pub fn load(root: &Path, extra: &[String], data_dir: &Path, in_project: bool) -> Result<Self> {
        let rule = |pattern: &str, source: &str| IgnoreRule {
            pattern: composed(pattern.trim().strip_suffix('/').unwrap_or(pattern.trim())).into_owned(),
            source: source.to_owned(),
        };
        let more: &[&str] = if in_project { &IN_PROJECTS } else { &[] };
        let mut rules: Vec<_> = BUILT_IN.iter().chain(more).map(|pattern| rule(pattern, "builtin")).collect();
        rules.extend(extra.iter().map(|pattern| rule(pattern, "config")));
        let files = [
            root.join(".gitignore"),
            root.join(".sortaignore"),
            root.join(".sorta").join("ignore"),
            data_dir.join("ignore"),
        ];
        for path in files {
            // Reading a pipe or a device that is named like one of these would never end.
            if path.metadata().is_ok_and(|meta| !meta.is_file() && !meta.is_dir()) {
                continue;
            }
            let text = match std::fs::read(&path) {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                // It says nothing about files, only a file does.
                Err(_) if path.is_dir() => continue,
                Err(e) => return Err(Error::io(&path, &e)),
            };
            let source = path.display().to_string();
            let lines = text.lines().map(str::trim).filter(|line| !line.starts_with('#') && !line.starts_with("//"));
            rules.extend(lines.map(|line| rule(line, &source)));
        }
        rules.retain(|rule| !rule.pattern.is_empty());
        Ok(Ignore { rules, data_dir: data_dir.to_owned() })
    }

    /// Whether this folder has rules of its own. The folders around it leave it to them.
    pub(crate) fn has_own_rules(&self, folder: &Path) -> bool {
        crate::sorta::rules_paths(&self.data_dir, folder).iter().any(|path| path.is_file())
    }

    /// The first rule that ignores `rel`, a path inside the folder.
    pub fn explain(&self, rel: &str, is_dir: bool) -> Option<&IgnoreRule> {
        let rel = &*composed(rel);
        let never = (!is_dir).then(|| never_touch(crate::paths::name(rel))).flatten();
        never.or_else(|| self.rules.iter().find(|rule| matches(&rule.pattern, rel, is_dir)))
    }
}

/// A Mac and some zip files write `ë` as two characters, which look the same as the one that people type.
fn composed(text: &str) -> Cow<'_, str> {
    if text.is_ascii() || is_nfc(text) { Cow::Borrowed(text) } else { Cow::Owned(text.nfc().collect()) }
}

fn matches(pattern: &str, rel: &str, is_dir: bool) -> bool {
    // As in git: `**/x` is `x` at any depth, and `x/**` is all that is in `x`.
    let (deep, pattern) = pattern.strip_prefix("**/").map_or((false, pattern), |rest| (true, rest));
    // With `**/`, a path can start at any folder on the way.
    let fits = |pattern: &str, path: &str| {
        let mut starts = path.match_indices('/').map(|(i, _)| &path[i + 1..]);
        glob(pattern, path) || deep && starts.any(|rest| glob(pattern, rest))
    };
    if let Some(folder) = pattern.strip_suffix("/**") {
        let folder = folder.strip_prefix('/').unwrap_or(folder);
        return crate::paths::ancestors(rel).any(|above| above != rel && fits(folder, above));
    }
    let path = pattern.strip_prefix('/').unwrap_or(pattern);
    if path.contains('/') || pattern.starts_with('/') {
        return fits(path, rel) || is_dir && crate::paths::ancestors(rel).any(|above| fits(path, above));
    }
    glob(path, crate::paths::name(rel))
}

/// Matches `*`, `?` and `[a-z]` within one path segment. `\` escapes the next character. A
/// malformed pattern matches nothing. It runs for every file and pattern, so it allocates nothing.
fn glob(pattern: &str, text: &str) -> bool {
    // Most patterns are an ending, such as `*.part`.
    if let Some(end) = pattern.strip_prefix('*')
        && !end.contains(['*', '?', '[', '\\'])
    {
        let mut rest = text.chars();
        return end.chars().rev().all(|wanted| rest.next_back().is_some_and(|c| same(wanted, c)))
            && !rest.as_str().contains('/');
    }
    // Places in the pattern and in the text, in bytes.
    let (mut p, mut t) = (0, 0);
    // Where to resume if the text after the last `*` stops matching.
    let mut star: Option<(usize, usize)> = None;
    loop {
        if pattern[p..].starts_with('*') {
            star = Some((p + 1, t));
            p += 1;
            continue;
        }
        let Some(c) = text[t..].chars().next() else {
            return p == pattern.len();
        };
        if let Some(next) = step(pattern, p, c) {
            (p, t) = (next, t + c.len_utf8());
            continue;
        }
        match star.and_then(|(after, from)| Some((after, from, text[from..].chars().next()?))) {
            Some((after, from, skipped)) if skipped != '/' => {
                let from = from + skipped.len_utf8();
                star = Some((after, from));
                (p, t) = (after, from);
            }
            _ => return false,
        }
    }
}

fn at(pattern: &str, p: usize) -> Option<char> {
    pattern[p..].chars().next()
}

/// Matches one character and returns where the pattern continues.
fn step(pattern: &str, p: usize, c: char) -> Option<usize> {
    match at(pattern, p)? {
        '?' => (c != '/').then_some(p + 1),
        '\\' => {
            let literal = at(pattern, p + 1)?;
            same(literal, c).then_some(p + 1 + literal.len_utf8())
        }
        '[' => {
            let mut p = p + 1;
            let negate = pattern[p..].starts_with('^');
            p += usize::from(negate);
            let first = p;
            let mut hit = false;
            while p == first || at(pattern, p)? != ']' {
                let (low, next) = class_char(pattern, p)?;
                let (high, next) = match at(pattern, next) {
                    Some('-') => class_char(pattern, next + 1)?,
                    _ => (low, next),
                };
                let either = [c, c.to_ascii_lowercase(), c.to_ascii_uppercase()];
                hit |= either.into_iter().any(|one| same(one, c) && (low..=high).contains(&one));
                p = next;
            }
            (hit != negate && c != '/').then_some(p + 1)
        }
        literal => same(literal, c).then_some(p + literal.len_utf8()),
    }
}

/// Most disks on a Mac and on Windows take `Taxes.pdf` and `taxes.pdf` for one name.
fn same(a: char, b: char) -> bool {
    a == b || cfg!(any(windows, target_os = "macos")) && a.to_lowercase().eq(b.to_lowercase())
}

fn class_char(pattern: &str, p: usize) -> Option<(char, usize)> {
    match at(pattern, p)? {
        '-' | ']' => None,
        '\\' => {
            let c = at(pattern, p + 1)?;
            Some((c, p + 1 + c.len_utf8()))
        }
        c => Some((c, p + c.len_utf8())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_left_alone_however_its_accents_are_written() {
        let dir = tempfile::tempdir().unwrap();
        let (one, two) = ("r\u{e9}sum\u{e9}", "re\u{301}sume\u{301}");
        for (pattern, name) in [(one, two), (two, one)] {
            let patterns = [format!("{pattern}*")];
            let ignore = Ignore::load(dir.path(), &patterns, &dir.path().join("data"), false).unwrap();
            assert!(ignore.explain(&format!("{name}.txt"), false).is_some(), "{pattern:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_named_like_an_ignore_file_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let pipe = dir.path().join(".gitignore");
        assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        assert!(Ignore::load(dir.path(), &[], &dir.path().join("data"), false).is_ok());
    }

    #[test]
    fn globs() {
        for (pattern, text) in [
            ("*.tmp", "a.tmp"),
            ("a*b*c", "aXbYbZc"),
            ("*", ""),
            ("*.log", ".log"),
            ("?at", "cat"),
            ("[a-c]x", "bx"),
            ("[^a]x", "bx"),
            ("\\*", "*"),
            ("docs/*", "docs/a"),
            ("é*?[à-ü]\\ö", "éxñçö"),
        ] {
            assert!(glob(pattern, text), "{pattern} should match {text}");
        }
        for (pattern, text) in [
            ("*.tmp", "a.tmp.txt"),
            ("*.tmp", "a/b.tmp"),
            ("docs/*", "docs/a/b"),
            ("?", "/"),
            ("[a-c]x", "dx"),
            ("[a", "a"),
            ("[]a]", "]"),
            ("", "a"),
            ("a\\", "a"),
        ] {
            assert!(!glob(pattern, text), "{pattern} should not match {text}");
        }
    }

    #[test]
    fn some_files_are_always_left_alone() {
        let data = tempfile::tempdir().unwrap();
        let ignore = Ignore::load(data.path(), &[], data.path(), false).unwrap();
        for name in [
            "film.mp4.crdownload",
            "Unconfirmed 4812.CRDOWNLOAD",
            "game.iso.!qB",
            "film.mp4.part-Frag12",
            "a/setup.exe.opdownload",
            "notes.txt~",
            "#notes.txt#",
            "plan.dwl2",
            "shop.laccdb",
        ] {
            assert_eq!(ignore.explain(name, false).map(|rule| &*rule.source), Some("builtin"), "{name}");
        }
        for name in ["film.part1.rar", "parts.pdf", "C# notes.md", "#1.jpg", "template.dwt"] {
            assert_eq!(ignore.explain(name, false), None, "{name}");
        }
        assert_eq!(ignore.explain("Old.tmp", true), None, "only files");
    }

    #[test]
    fn patterns_with_a_slash_start_at_the_root() {
        assert!(matches("/build", "build", true));
        assert!(!matches("/build", "a/build", true));
        assert!(matches("a/build", "a/build", true));
        assert!(matches("build", "a/build", true));
        assert!(!matches("build", "a/build.txt", false));
        assert!(!matches("build", "build plans", true));
    }

    #[test]
    fn two_stars_work_as_in_git() {
        assert!(matches("**/priv.pdf", "priv.pdf", false));
        assert!(matches("**/priv.pdf", "a/b/priv.pdf", false));
        assert!(matches("logs/**", "logs/a/b.txt", false));
        assert!(!matches("logs/**", "logs", true));
        assert_eq!(matches("Taxes.PDF", "taxes.pdf", false), cfg!(any(windows, target_os = "macos")));
    }

    #[test]
    fn the_first_rule_explains_the_match() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(".sortaignore"), "# note\n\nsecret/\r\n*.log\n").unwrap();
        std::fs::write(data.path().join("ignore"), "*.iso\n").unwrap();
        let ignore = Ignore::load(root.path(), &["*.log".into(), " ".into()], data.path(), false).unwrap();
        let source = |rel, is_dir| ignore.explain(rel, is_dir).map(|rule| rule.source.clone());
        assert_eq!(source("a.log", false).unwrap(), "config");
        assert_eq!(source("node_modules", true).unwrap(), "builtin");
        assert!(source("secret", true).unwrap().ends_with(".sortaignore"));
        assert!(source("a.iso", false).unwrap().ends_with("ignore"));
        assert_eq!(source("a.txt", false), None);
    }

    #[test]
    fn two_stars_reach_any_depth() {
        assert!(matches("**/node_modules/**", "node_modules/a.js", false));
        assert!(matches("**/node_modules/**", "app/node_modules/a.js", false));
        assert!(matches("**/build/out", "app/build/out", false));
        assert!(!matches("**/build/out", "app/rebuild/out", false));
        assert!(!matches("build/out", "app/build/out", false));
    }
}
