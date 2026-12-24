//! Files that another file in the folder points at by name: a saved web page and its pictures, a playlist and its
//! songs, a disc image's sheet, and a link and what it leads to. Moving or renaming one breaks the other.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use crate::{paths, t};

/// What a page or a sheet writes a file name in.
static QUOTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:\b(?:src|href)\s*=\s*|^\s*FILE\s+)(?:"([^"\n]+)"|'([^'\n]+)')"#).expect("a valid regex")
});

/// Longer files aren't pages or playlists that someone would miss.
const READ_AT_MOST: u64 = 1 << 20;

/// Why each file that is held has to stay, by path in lower case.
pub(crate) fn held<'a>(root: &Path, moving: impl Iterator<Item = &'a str>) -> HashMap<String, String> {
    let folders: HashSet<Option<&str>> =
        moving.flat_map(|rel| [paths::parent(rel), None].into_iter().chain(paths::ancestors(rel).map(Some))).collect();
    let mut held = HashMap::new();
    for folder in folders {
        let dir = folder.map_or_else(|| root.to_owned(), |folder| paths::on_disk(root, folder));
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            // Most files are neither, and there is nothing to look up for them.
            if !link && !names_others(&name) {
                continue;
            }
            let path = entry.path();
            let targets = if link {
                let target = std::fs::read_link(&path).unwrap_or_default();
                let target = target.strip_prefix(path.parent().unwrap_or(root)).unwrap_or(&target);
                vec![target.to_string_lossy().replace('\\', "/")]
            } else {
                named_in(&path, &name)
            };
            for target in targets {
                let Some(target) = inside(&target) else { continue };
                let rel = paths::join(folder, &target);
                let own = paths::join(folder, &name);
                if rel.eq_ignore_ascii_case(&own) || paths::on_disk(root, &rel).symlink_metadata().is_err() {
                    continue;
                }
                held.insert(rel.to_lowercase(), t!("{file} links to it", file = name));
                if !link {
                    held.entry(own.to_lowercase()).or_insert_with(|| t!("it links to files next to it").to_owned());
                }
            }
        }
    }
    held
}

/// Whether this is a page, a playlist or a sheet, going by its name.
fn names_others(name: &str) -> bool {
    let ending = name.rfind('.').map_or("", |dot| &name[dot..]);
    [".m3u", ".m3u8", ".html", ".htm", ".cue"].iter().any(|end| ending.eq_ignore_ascii_case(end))
}

/// The files that a page, a playlist or a sheet names.
fn named_in(path: &Path, name: &str) -> Vec<String> {
    let name = name.to_lowercase();
    let playlist = [".m3u", ".m3u8"].iter().any(|end| name.ends_with(end));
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
fn inside(written: &str) -> Option<String> {
    let written = written.split(['#', '?']).next()?.replace('\\', "/");
    let written = written.trim_start_matches("./");
    let plain = !written.is_empty() && !written.contains(':') && !written.starts_with('/');
    (plain && written.split('/').all(|part| !part.is_empty() && part != "..")).then(|| written.to_owned())
}
