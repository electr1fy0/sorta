//! Files that belong together: a Live Photo and its video, a RAW photo and its JPEG, a film and its
//! subtitles, and the notes that other programs keep next to a file. Other programs find them by their
//! name, so they stay in one folder and keep the same name.

use crate::t;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use crate::compile::Candidate;
use crate::platform::stat;
use crate::scan::FoundFile;
use crate::{Kind, paths, trash};

const PHOTOS: [&str; 4] = [".heic", ".heif", ".jpg", ".jpeg"];
const RAW: [&str; 12] =
    [".dng", ".cr2", ".cr3", ".nef", ".nrw", ".arw", ".raf", ".orf", ".rw2", ".pef", ".srw", ".3fr"];
const VIDEOS: [&str; 7] = [".mp4", ".mov", ".mkv", ".avi", ".webm", ".m4v", ".mts"];
const SUBTITLES: [&str; 6] = [".srt", ".ass", ".ssa", ".sub", ".idx", ".vtt"];
/// Edits of a photo, and what a camera or program notes about it.
const SIDECARS: [&str; 3] = [".aae", ".xmp", ".thm"];
/// How the pictures of a film are named after it.
const ART: [&str; 2] = ["-poster", "-fanart"];
/// The other files of a map layer. Its `.shp` is nothing without them.
const SHAPES: [&str; 8] = [".shx", ".dbf", ".prj", ".cpg", ".sbn", ".sbx", ".qix", ".qmd"];

/// Whether this is a further part of an archive in pieces, such as `.r00` or `.z01`, and the ending of the first.
fn first_part(ending: &str) -> Option<&'static str> {
    let (letter, number) = ending.strip_prefix('.')?.split_at_checked(1)?;
    let numbered = (2..=3).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit());
    match letter {
        "r" if numbered => Some(".rar"),
        "z" if numbered => Some(".zip"),
        _ => None,
    }
}

/// The files that another file can't do without, such as the parts of a map layer. Even if one is the same as
/// another file, it isn't an extra copy.
pub(crate) fn needed<'a>(files: impl Iterator<Item = &'a FoundFile> + Clone) -> HashSet<String> {
    let there: HashSet<String> = files.clone().map(|file| file.rel.to_lowercase()).collect();
    let is_needed = |file: &&FoundFile| {
        let name = file.rel.to_lowercase();
        let (stem, ending) = paths::split_extension(&name);
        let first = if SHAPES.contains(&ending) { Some(".shp") } else { first_part(ending) };
        first.is_some_and(|first| there.contains(&format!("{stem}{first}")))
    };
    files.filter(is_needed).map(|file| file.rel.clone()).collect()
}

fn is(name: &str, endings: &[&str]) -> bool {
    endings.contains(&paths::split_extension(name).1)
}

fn is_raw(name: &str) -> bool {
    is(&paths::name(name).to_lowercase(), &RAW)
}

/// Whether an iPhone gave it this name. Any film can have a poster called the same.
fn is_camera_name(stem: &str) -> bool {
    let number = stem.strip_prefix("img_").map(|rest| rest.strip_prefix('e').unwrap_or(rest));
    number.is_some_and(|number| number.len() >= 4 && number.bytes().all(|b| b.is_ascii_digit()))
}

/// Which file leads each file that belongs to another one, by path.
#[derive(Debug, Default)]
pub(crate) struct Together {
    leaders: HashMap<String, String>,
}

impl Together {
    /// Looks at files that are in the same folder as each other.
    pub fn add<'a>(&mut self, files: impl Iterator<Item = &'a FoundFile>) {
        let mut folders: HashMap<Option<&str>, HashMap<String, &str>> = HashMap::new();
        for file in files {
            let names = folders.entry(paths::parent(&file.rel)).or_default();
            names.insert(paths::name(&file.rel).to_lowercase(), &file.rel);
        }
        for names in folders.values() {
            for (name, rel) in names {
                let mut leader = None;
                // The notes of a RAW photo follow the JPEG that the RAW photo follows.
                while let Some(next) = leader_of(leader.unwrap_or(name), names) {
                    leader = Some(next);
                }
                let Some(leader) = leader.and_then(|leader| names.get(leader)) else { continue };
                if ending_after(leader, rel).is_some() {
                    self.leaders.insert((*rel).to_owned(), (*leader).to_owned());
                }
            }
        }
    }

    pub fn leader(&self, rel: &str) -> Option<&String> {
        self.leaders.get(rel)
    }
}

/// The file of these, all in one folder, that the one called `name` goes with.
pub(crate) fn leader_among(names: &[String], name: &str) -> Option<String> {
    let lower: HashMap<String, &str> = names.iter().map(|name| (name.to_lowercase(), name.as_str())).collect();
    let name = name.to_lowercase();
    let mut leader = None;
    while let Some(next) = leader_of(leader.unwrap_or(&name), &lower) {
        leader = Some(next);
    }
    let leader = lower.get(leader?)?;
    let own = lower.get(&name)?;
    ending_after(leader, own).map(|_| (*leader).to_owned())
}

/// The name that a file goes with. All names are in lower case.
fn leader_of<'a>(name: &str, names: &'a HashMap<String, &str>) -> Option<&'a str> {
    let (stem, ending) = paths::split_extension(name);
    let find = |stem: &str, endings: &[&str]| {
        endings.iter().find_map(|end| names.get_key_value(&format!("{stem}{end}"))).map(|(name, _)| name.as_str())
    };
    if RAW.contains(&ending) {
        return find(stem, &PHOTOS);
    }
    if SHAPES.contains(&ending) {
        return find(stem, &[".shp"]);
    }
    if let Some(first) = first_part(ending) {
        return find(stem, &[first]);
    }
    if ending == ".mov" {
        return find(stem, &PHOTOS[..2]).or_else(|| is_camera_name(stem).then(|| find(stem, &PHOTOS[2..]))?);
    }
    // What media players keep next to a film.
    if ending == ".nfo" {
        return find(stem, &VIDEOS);
    }
    let art = ART.iter().find_map(|art| stem.strip_suffix(art));
    if let Some(film) = art.filter(|_| PHOTOS.contains(&ending) || ending == ".png") {
        return find(film, &VIDEOS);
    }
    if SIDECARS.contains(&ending) {
        // Some programs write `IMG_1.CR2.xmp`.
        let whole = names.get_key_value(stem).map(|(name, _)| name.as_str());
        let whole = whole.filter(|name| is(name, &PHOTOS) || is(name, &RAW) || is(name, &VIDEOS));
        return whole.or_else(|| [&RAW[..], &PHOTOS, &VIDEOS].iter().find_map(|endings| find(stem, endings)));
    }
    if SUBTITLES.contains(&ending) {
        // The language can come first, as in `Film.en.forced.srt`.
        fn shorter<'a>(stem: &&'a str) -> Option<&'a str> {
            Some(paths::split_extension(stem).0)
        }
        return std::iter::successors(Some(stem), shorter).take(3).find_map(|stem| find(stem, &VIDEOS));
    }
    None
}

/// What follows the leader's name in the name of a file that goes with it, such as `.en.srt`.
pub(crate) fn ending_after<'a>(leader: &str, rel: &'a str) -> Option<&'a str> {
    let stem = paths::split_extension(paths::name(leader)).0;
    let (start, end) = paths::name(rel).split_at_checked(stem.len())?;
    let lower = end.to_lowercase();
    let follows =
        end.starts_with('.') || ART.iter().any(|art| lower.strip_prefix(art).is_some_and(|r| r.starts_with('.')));
    (start.to_lowercase() == stem.to_lowercase() && follows).then_some(end)
}

/// Lets files go where the file they belong to goes, under the same name. If that one stays, so do they.
pub(crate) fn follow(root: &Path, candidates: &mut Vec<Candidate>, following: Vec<(FoundFile, String)>) {
    let mut sets: HashMap<String, Vec<FoundFile>> = HashMap::new();
    for (file, leader) in following {
        sets.entry(leader).or_default().push(file);
    }
    let mut used: HashSet<String> = candidates.iter().map(|item| paths::collision_key(&item.destination)).collect();
    let mut trashed: BTreeSet<String> = candidates.iter().map(|item| item.destination.clone()).collect();
    for i in 0..candidates.len() {
        let Some(files) = sets.remove(&candidates[i].file.rel) else { continue };
        let leader = &candidates[i];
        // Someone who throws away the JPEGs wants to keep the originals, and their notes.
        if leader.kind == Kind::Trash && files.iter().any(|file| is_raw(&file.rel)) {
            continue;
        }
        let from = leader.file.rel.clone();
        let (kind, folder) = (leader.kind, paths::parent(&leader.destination).map(str::to_owned));
        let mut name = paths::name(&leader.destination).to_owned();
        let endings: Vec<&str> = files.iter().filter_map(|file| ending_after(&from, &file.rel)).collect();
        if kind != Kind::Trash && name != paths::name(&from) {
            // A new name has to be free for all of them.
            let (stem, ending) = paths::split_extension(&name);
            let (stem, ending) = (stem.to_owned(), ending.to_owned());
            let is_free = |name: &str| {
                let rel = paths::join(folder.as_deref(), name);
                let ours = files.iter().any(|file| paths::collision_key(&file.rel) == paths::collision_key(&rel));
                !used.contains(&paths::collision_key(&rel)) && (ours || stat(&paths::on_disk(root, &rel)).is_err())
            };
            let fits = |stem: &str| endings.iter().all(|end| is_free(&format!("{stem}{end}")));
            if !fits(&stem) {
                let mut others = (2..1000).map(|n| format!("{stem} {n}"));
                if let Some(other) = others.find(|stem| fits(stem) && is_free(&format!("{stem}{ending}"))) {
                    name = other + &ending;
                }
            }
            candidates[i].destination = paths::join(folder.as_deref(), &name);
            used.insert(paths::collision_key(&candidates[i].destination));
        }
        let stem = paths::split_extension(&name).0;
        for file in files {
            let Some(ending) = ending_after(&from, &file.rel) else { continue };
            let destination = match kind {
                Kind::Trash => trash::plan_path(&file.rel, &mut trashed),
                // Without a new name, each keeps its own capitals.
                _ if name == paths::name(&from) => paths::join(folder.as_deref(), paths::name(&file.rel)),
                _ => paths::join(folder.as_deref(), &format!("{stem}{ending}")),
            };
            if destination == file.rel {
                continue;
            }
            used.insert(paths::collision_key(&destination));
            candidates.push(Candidate {
                destination,
                kind,
                reason: t!("Goes with {file}", file = paths::name(&from)),
                group_id: String::new(),
                rule: None,
                with: from.clone(),
                file,
                convert: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leader(names: &[&str], name: &str) -> Option<String> {
        let files: Vec<_> = names
            .iter()
            .map(|rel| FoundFile {
                rel: (*rel).into(),
                path: rel.into(),
                fingerprint: Default::default(),
                folder: None,
            })
            .collect();
        let mut together = Together::default();
        together.add(files.iter());
        together.leader(name).cloned()
    }

    #[test]
    fn each_file_finds_the_one_it_belongs_to() {
        for (file, main) in [
            ("IMG_2041.MOV", "IMG_2041.HEIC"),
            ("a/IMG_2041.mov", "a/IMG_2041.JPG"),
            ("DSC1.NEF", "DSC1.jpg"),
            ("IMG_2041.AAE", "IMG_2041.HEIC"),
            ("DSC1.NEF.xmp", "DSC1.NEF"),
            ("DSC1.xmp", "DSC1.arw"),
            ("Film.srt", "Film.mkv"),
            ("roads.prj", "roads.shp"),
            ("film.r00", "film.rar"),
            ("data.z01", "data.zip"),
            ("The.Film.2024.en.forced.srt", "The.Film.2024.mkv"),
        ] {
            assert_eq!(leader(&[file, main], file).as_deref(), Some(main), "{file}");
            assert_eq!(leader(&[file, main], main), None);
        }
        let set = ["DSC1.jpg", "DSC1.NEF", "DSC1.NEF.xmp"];
        assert_eq!(leader(&set, "DSC1.NEF.xmp").as_deref(), Some("DSC1.jpg"));
    }

    #[test]
    fn other_files_with_one_name_have_nothing_to_do_with_each_other() {
        for (file, other) in [
            ("Demo day.mov", "Demo day.jpg"),
            ("report.pdf", "report.docx"),
            ("b/IMG_2041.MOV", "a/IMG_2041.HEIC"),
            ("Film 2.srt", "Film.mkv"),
            ("notes.xmp", "notes.pdf"),
        ] {
            assert_eq!(leader(&[file, other], file), None, "{file}");
        }
    }
}
