//! Files that another file in the folder points at by name: a saved web page and its pictures, a playlist and its
//! songs, a disc image's sheet, and a link and what it leads to. Moving or renaming one breaks the other.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path};
use std::sync::LazyLock;

use regex::Regex;

use crate::{paths, t};

/// What a page or a sheet writes a file name in.
static QUOTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:\b(?:src|href)\s*=\s*|^\s*FILE\s+)(?:"([^"\n]+)"|'([^'\n]+)')"#).expect("a valid regex")
});

/// Longer files aren't pages or playlists that someone would miss.
const READ_AT_MOST: u64 = 1 << 20;

/// Why each file that is held has to stay, by [`paths::collision_key`]. A page or a playlist can write a name with
/// other letter case or another form of an accented letter than the file has.
pub(crate) fn held<'a>(root: &Path, moving: impl Iterator<Item = &'a str>) -> HashMap<String, String> {
    let folders: HashSet<Option<&str>> =
        moving.flat_map(|rel| [paths::parent(rel), None].into_iter().chain(paths::ancestors(rel).map(Some))).collect();
    let mut held = HashMap::new();
    for folder in folders {
        let dir = folder.map_or_else(|| root.to_owned(), |folder| paths::on_disk(root, folder));
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            // Most files are neither, and there is nothing to look up for them.
            if !link && !names_others(&name) {
                continue;
            }
            let path = entry.path();
            let targets: Vec<String> = if link {
                let target = std::fs::read_link(&path).unwrap_or_default();
                led_to(root, &dir, &target).into_iter().collect()
            } else {
                // Only in a page or a sheet do `#` and `?` end the name of a file.
                let address = !names_a_list(&name);
                let written = named_in(&path, &name).into_iter();
                written
                    .filter_map(|target| inside(&target, address))
                    .map(|target| paths::join(folder, &target))
                    .collect()
            };
            for rel in targets {
                let own = paths::join(folder, &name);
                if paths::collision_key(&rel) == paths::collision_key(&own)
                    || paths::on_disk(root, &rel).symlink_metadata().is_err()
                {
                    continue;
                }
                held.insert(paths::collision_key(&rel), t!("{file} links to it", file = name));
                if !link {
                    held.entry(paths::collision_key(&own))
                        .or_insert_with(|| t!("it links to files next to it").to_owned());
                }
            }
        }
    }
    held
}

/// Where a link leads, as a path under `root`, if it stays in there.
fn led_to(root: &Path, dir: &Path, target: &Path) -> Option<String> {
    let mut full = dir.to_owned();
    for part in target.components() {
        match part {
            Component::ParentDir => _ = full.pop(),
            Component::CurDir => {}
            part => full.push(part),
        }
    }
    let rel = full.strip_prefix(root).ok()?.to_str()?.replace('\\', "/");
    (!rel.is_empty()).then_some(rel)
}

fn names_a_list(name: &str) -> bool {
    let name = name.to_lowercase();
    [".m3u", ".m3u8"].iter().any(|end| name.ends_with(end))
}

/// Whether this is a page, a playlist or a sheet, going by its name.
fn names_others(name: &str) -> bool {
    let ending = name.rfind('.').map_or("", |dot| &name[dot..]);
    [".m3u", ".m3u8", ".html", ".htm", ".cue"].iter().any(|end| ending.eq_ignore_ascii_case(end))
}

/// The files that a page, a playlist or a sheet names.
fn named_in(path: &Path, name: &str) -> Vec<String> {
    let name = name.to_lowercase();
    let playlist = names_a_list(&name);
    let quoted = [".html", ".htm", ".cue"].iter().any(|end| name.ends_with(end));
    let small = || path.metadata().is_ok_and(|meta| meta.is_file() && meta.len() <= READ_AT_MOST);
    if !(playlist || quoted) || !small() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()).into_owned();
    let lines = text.lines().map(|line| line.trim_start_matches('\u{feff}').trim());
    if playlist {
        return lines.filter(|line| !line.starts_with('#')).map(str::to_owned).collect();
    }
    let found = lines.flat_map(|line| QUOTED.captures_iter(line).filter_map(|found| found.get(1).or(found.get(2))));
    found.map(|found| found.as_str().replace("%20", " ")).collect()
}

/// A written name as a path under its folder, if it is one. Web addresses and full paths are not.
fn inside(written: &str, address: bool) -> Option<String> {
    let written = if address { written.split(['#', '?']).next()? } else { written };
    let written = written.replace('\\', "/");
    let written = written.trim_start_matches("./");
    let plain = !written.is_empty() && !written.contains(':') && !written.starts_with('/');
    (plain && written.split('/').all(|part| !part.is_empty() && part != "..")).then(|| written.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn a_song_is_held_however_the_list_writes_its_accents() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Cafe\u{301}.mp3"), "a").unwrap();
        std::fs::write(dir.path().join("list.m3u"), "caf\u{e9}.mp3\n").unwrap();
        let held = held(dir.path(), ["Cafe\u{301}.mp3"].into_iter());
        assert!(held.contains_key(&crate::paths::collision_key("Cafe\u{301}.mp3")), "{held:?}");
    }

    #[test]
    fn a_name_with_a_number_sign_is_held() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("Song #1.mp3"), "a").unwrap();
        std::fs::write(root.join("list.m3u"), "Song #1.mp3\n").unwrap();
        let held = held(&root, ["Song #1.mp3"].into_iter());
        assert!(held.contains_key("song #1.mp3"), "{held:?}");
    }

    #[cfg(unix)]
    #[test]
    fn what_a_link_leads_to_is_held_however_it_is_written() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::create_dir(root.join("sub")).unwrap();
        std::fs::write(root.join("sub/full.pdf"), "a").unwrap();
        std::fs::write(root.join("up.pdf"), "a").unwrap();
        std::fs::write(root.join("q?.pdf"), "a").unwrap();
        symlink(root.join("sub/full.pdf"), root.join("one")).unwrap();
        symlink("../up.pdf", root.join("sub/two")).unwrap();
        symlink("q?.pdf", root.join("three")).unwrap();
        let held = held(&root, ["sub/full.pdf", "up.pdf", "q?.pdf", "sub/two"].into_iter());
        for name in ["sub/full.pdf", "up.pdf", "q?.pdf"] {
            assert!(held.contains_key(name), "{name}: {held:?}");
        }
    }
}
