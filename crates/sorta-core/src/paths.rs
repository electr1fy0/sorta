//! Paths inside a chosen folder. They are relative, use `/` and never contain `.` or `..`.

use std::path::{Path, PathBuf};

use caseless::default_case_fold_str;
use unicode_normalization::UnicodeNormalization;

use crate::{Error, Result};

/// Sorta's own folder. Nothing in it is ever organized.
pub(crate) const RESERVED: &str = ".sorta";

/// Where duplicates go. They can be put back until someone empties it.
pub(crate) const HOLDING: &str = ".sorta/duplicates";

fn invalid(message: String) -> Error {
    Error::new("invalid_path", message)
}

/// Rejects anything that isn't a clean relative path.
pub fn validate(rel: &str) -> Result<()> {
    if rel.is_empty() {
        return Err(invalid("path cannot be empty".into()));
    }
    if rel.contains('\0') {
        return Err(invalid("path contains a NUL byte".into()));
    }
    if rel.contains('\\') {
        return Err(invalid(format!("path {rel:?} must use slash separators")));
    }
    if rel.starts_with('/') {
        return Err(invalid(format!("path {rel:?} must be relative")));
    }
    for part in rel.split('/') {
        match part {
            ".." => return Err(invalid(format!("path {rel:?} escapes the selected root"))),
            "" | "." => return Err(invalid(format!("path {rel:?} is not canonical"))),
            _ if cfg!(windows) && !valid_windows_name(part) => {
                return Err(invalid(format!("path {rel:?} contains a name Windows doesn't allow")));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Whether Windows can store a file under this name without changing its meaning.
fn valid_windows_name(name: &str) -> bool {
    if name.ends_with(['.', ' ']) || name.contains(|c: char| c < ' ' || "<>:\"|?*".contains(c)) {
        return false;
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end().to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9'))
    };
    !(matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT"))
}

/// Cleans a folder name from a rule: drops `.` and empty parts and resolves `..`.
pub(crate) fn clean(rel: &str) -> String {
    let rel = if cfg!(windows) { rel.replace('\\', "/") } else { rel.to_owned() };
    let mut parts: Vec<&str> = Vec::new();
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    let joined = if parts.is_empty() { ".".to_owned() } else { parts.join("/") };
    if rel.starts_with('/') { format!("/{joined}") } else { joined }
}

/// Paths with the same key are the same file on a case-insensitive disk.
pub(crate) fn collision_key(rel: &str) -> String {
    // Most names are plain ASCII, where the two steps below come to the same as this.
    if rel.is_ascii() {
        return rel.to_ascii_lowercase();
    }
    default_case_fold_str(rel).nfd().collect()
}

pub(crate) fn is_reserved(rel: &str) -> bool {
    collision_key(rel.split('/').next().unwrap_or(rel)) == RESERVED
}

pub(crate) fn on_disk(root: &Path, rel: &str) -> PathBuf {
    root.join(rel)
}

pub(crate) fn parent(rel: &str) -> Option<&str> {
    rel.rsplit_once('/').map(|(parent, _)| parent)
}

pub(crate) fn name(rel: &str) -> &str {
    rel.rsplit_once('/').map_or(rel, |(_, name)| name)
}

pub(crate) fn join(parent: Option<&str>, name: &str) -> String {
    match parent {
        Some(parent) => format!("{parent}/{name}"),
        None => name.to_owned(),
    }
}

/// A path as seen from `folder`, unless it is outside of that. An empty folder is the root.
pub(crate) fn inside<'a>(folder: &str, rel: &'a str) -> Option<&'a str> {
    if folder.is_empty() { Some(rel) } else { rel.strip_prefix(folder)?.strip_prefix('/') }
}

/// `a/b/c` gives `a`, `a/b`, `a/b/c`.
pub(crate) fn ancestors(rel: &str) -> impl Iterator<Item = &str> {
    rel.match_indices('/').map(|(i, _)| &rel[..i]).chain(std::iter::once(rel))
}

/// Splits `photo.tar.gz` into `photo.tar` and `.gz`.
pub(crate) fn split_extension(name: &str) -> (&str, &str) {
    name.split_at(name.rfind('.').unwrap_or(name.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_clean_relative_paths_are_valid() {
        for good in ["a", "a/b.txt", "..a/b", "a b/ü"] {
            assert!(validate(good).is_ok(), "{good}");
        }
        for bad in ["", "/a", "a//b", "a/", "./a", "a/./b", "..", "a/../b", "a\\b", "a\0b"] {
            assert!(validate(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn windows_names_are_recognised() {
        for bad in ["a.", "a ", "a:b", "what?", "NUL", "con.txt", "Com1", "lpt9.log"] {
            assert!(!valid_windows_name(bad), "{bad:?}");
        }
        for good in ["a.txt", "console", "com10", "com", "nul_"] {
            assert!(valid_windows_name(good), "{good:?}");
        }
    }

    #[test]
    fn cleaning_never_hides_an_escape() {
        assert_eq!(clean("a//b/./c/"), "a/b/c");
        assert_eq!(clean("a/../b"), "b");
        assert_eq!(clean("../b"), "../b");
        assert_eq!(clean("a/../../b"), "../b");
        assert_eq!(clean("/etc"), "/etc");
        assert_eq!(clean(""), ".");
    }

    #[test]
    fn names_that_collide_on_a_mac_share_a_key() {
        assert_eq!(collision_key("Docs/CAFÉ"), collision_key("docs/cafe\u{301}"));
        assert_eq!(collision_key("STRASSE"), collision_key("straße"));
        assert_ne!(collision_key("a"), collision_key("b"));
        for byte in 0..128u8 {
            let one = char::from(byte).to_string();
            assert_eq!(collision_key(&one), default_case_fold_str(&one).nfd().collect::<String>(), "{byte}");
        }
        assert!(is_reserved(".Sorta/config"));
        assert!(!is_reserved(".sortaignore"));
    }

    #[test]
    fn extensions_split_at_the_last_dot() {
        assert_eq!(split_extension("a.tar.gz"), ("a.tar", ".gz"));
        assert_eq!(split_extension("README"), ("README", ""));
        assert_eq!(split_extension("a."), ("a", "."));
    }
}
