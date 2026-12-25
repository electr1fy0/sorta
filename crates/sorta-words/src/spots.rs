//! The folders that typed words can name, and what the words say with them.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use sorta_core::config::Rule;
use sorta_core::i18n::tr;
use sorta_core::{Error, Rules, Sorta, refused_folder, t};

use crate::sentence::{self, Part, Place, Reading, What};
use crate::{Ask, Split};

/// What the typed words say.
#[derive(Debug, Clone, Default)]
pub struct Understood {
    /// The words that mean something, which light up.
    pub known: Vec<Range<usize>>,
    /// Only once every word is understood and they say which files and what happens to them. Anything less could
    /// move files that nobody meant.
    pub rule: Option<Rule>,
    /// The words say which files and nothing about them yet, so `rule` only finds them.
    pub finds: bool,
    /// What is still in the way.
    pub why_not: Option<String>,
    /// The words that aren't understood.
    pub unknown: Vec<String>,
    /// Only the word at the end isn't understood, which may not be finished yet.
    pub typing: bool,
    /// The folders to look in, by their number among the spots. Without any, it is all of them.
    pub places: Vec<usize>,
    /// What each part of the words became.
    pub parts: Vec<Part>,
}

/// A folder that nobody has, so that no file counts as being there already.
const NOWHERE: &str = "Sorta \u{2063}found";

/// A folder that the words can name.
#[derive(Debug, Clone)]
pub struct Spot {
    pub path: PathBuf,
    /// The folder of the sidebar that it is in, if it isn't one itself.
    pub inside: Option<PathBuf>,
}

/// The folders that the words can name, and what each can be called.
#[derive(Debug, Clone, Default)]
pub struct Spots {
    pub all: Vec<Spot>,
    places: Vec<Place>,
}

impl Spots {
    /// The folders of the sidebar, and those right inside them.
    pub fn of(roots: &[PathBuf]) -> Self {
        let mut spots = Spots::default();
        for path in roots {
            let names = vec![name_of(path), longer_name(path), written(path), path.to_string_lossy().into_owned()];
            spots.all.push(Spot { path: path.clone(), inside: None });
            spots.places.push(Place { names, saved: true });
        }
        let saved: Vec<String> = roots.iter().map(|path| name_of(path).to_lowercase()).collect();
        for root in roots {
            for name in folders_of(root, std::iter::empty()) {
                let path = root.join(&name);
                if roots.contains(&path) {
                    continue;
                }
                let mut names = vec![longer_name(&path), written(&path), path.to_string_lossy().into_owned()];
                // A folder of the sidebar is meant by its name first.
                if !saved.contains(&name.to_lowercase()) {
                    names.push(name);
                }
                spots.all.push(Spot { path, inside: Some(root.clone()) });
                spots.places.push(Place { names, saved: false });
            }
        }
        spots
    }

    /// The same, and every folder that a name in the words can mean, also those that only rules know.
    pub fn look(sorta: &Sorta, roots: &[PathBuf]) -> (Self, Vec<String>) {
        let used = |root: &PathBuf| {
            let document = sorta.config(Some(root), &Rules::Automatic).ok();
            let rules = document.into_iter().flat_map(|document| document.config.rules);
            folders_of(root, rules.map(|rule| rule.folder))
        };
        let mut folders: Vec<String> = roots.iter().flat_map(used).collect();
        folders.sort();
        folders.dedup();
        (Self::of(roots), folders)
    }

    /// What a part of a sentence says, as the quiet words before it and what was meant.
    pub fn says(&self, what: &What) -> (String, String) {
        let plain = |words: &str| (String::new(), words.to_owned());
        match what {
            What::Files(ask @ (Ask::ExtraCopy | Ask::Every | Ask::Empty), _) => plain(tr(ask.field())),
            What::Files(ask, value) => (format!("{} {}", tr(ask.field()), tr(ask.words())), value.clone()),
            What::Places(found, out) => {
                let mut names: Vec<String> =
                    found.iter().filter_map(|at| self.all.get(*at)).map(|spot| name_of(&spot.path)).collect();
                names.dedup();
                let words = if *out { t!("Not in") } else { t!("Look in") };
                (words.to_owned(), names.join(tr(", ")))
            }
            What::MoveTo(folder) => (t!("Move to").to_owned(), sorta_core::shown(folder)),
            What::CopyTo(folder) => (t!("Copy to").to_owned(), sorta_core::shown(folder)),
            What::Trash => plain(t!("Move to Trash")),
            What::TagWith(tags) => (t!("Tag").to_owned(), tags.clone()),
            What::RenameTo(pattern) => (t!("Rename").to_owned(), pattern.clone()),
            What::Replace(old, new) => (t!("Replace text").to_owned(), format!("{old} \u{2192} {new}")),
            What::Clean => plain(t!("Clean up")),
            What::Case(case) => (t!("Letter case").to_owned(), case.as_str().to_owned()),
            What::Split(split) => plain(tr(split.label())),
            What::Subfolders(true) => plain(t!("Include subfolders")),
            What::Subfolders(false) => plain(t!("Without subfolders")),
            What::Folders => plain(t!("Folders")),
        }
    }

    /// The folders to look in for these places: all of the sidebar if there are none.
    pub fn paths(&self, places: &[usize]) -> Vec<PathBuf> {
        let at: Vec<usize> = if places.is_empty() { self.saved().collect() } else { places.to_vec() };
        at.into_iter().map(|at| self.all[at].path.clone()).collect()
    }

    pub fn of_path(&self, path: &Path) -> Option<usize> {
        self.all.iter().position(|spot| spot.path == path)
    }

    pub fn saved(&self) -> impl Iterator<Item = usize> {
        self.all.iter().enumerate().filter(|(_, spot)| spot.inside.is_none()).map(|(at, _)| at)
    }

    /// The folder of the sidebar that these words name, such as `Work` or `work/2025`, and what comes after it.
    fn saved_called<'a>(&self, words: &'a str) -> Option<(&Path, &'a str)> {
        let words = words.trim_end_matches(['/', '\\']);
        let (name, rest) = words.split_once(['/', '\\']).unwrap_or((words, ""));
        let found = sentence::place_called(name, &self.places)?;
        let [at] = found.as_slice() else { return None };
        Some((&self.all[*at].path, rest))
    }

    /// Where files go that are sorted to `folder`, which was said with these folders to look in.
    fn destination(&self, folder: &str, places: &[usize], inside: &[usize]) -> String {
        if sorta_core::is_elsewhere(folder) {
            return folder.to_owned();
        }
        let full = |path: &Path, rest: &str| {
            let path = if rest.is_empty() { path.to_path_buf() } else { path.join(rest) };
            path.to_string_lossy().into_owned()
        };
        if let [at] = inside {
            return full(&self.all[*at].path, folder);
        }
        if let [at] = places {
            let spot = &self.all[*at];
            // What is there already is meant before a folder of the same name elsewhere.
            if spot.path.join(folder).is_dir() {
                return folder.to_owned();
            }
            if let Some(beside) = spot.inside.as_ref().map(|root| root.join(folder)).filter(|path| path.is_dir()) {
                return full(&beside, "");
            }
        }
        match self.saved_called(folder) {
            Some((path, rest)) => full(path, rest),
            None => folder.to_owned(),
        }
    }
}

pub fn name_of(path: &Path) -> String {
    let path = path.to_string_lossy();
    path.rsplit(['/', '\\']).next().unwrap_or(&path).to_owned()
}

/// Its name with that of the folder that it is in, which tells two of the same name apart.
pub fn longer_name(path: &Path) -> String {
    match path.parent().and_then(Path::file_name) {
        Some(parent) => format!("{}/{}", parent.to_string_lossy(), name_of(path)),
        None => name_of(path),
    }
}

/// As people write it, with `~`.
fn written(path: &Path) -> String {
    sorta_core::shown(&path.to_string_lossy())
}

/// What typed words say, in the bar and in the rule builder alike.
pub struct Meant {
    pub reading: Reading,
    /// The folders to look in, by their number among the spots. Without any, it is all of them.
    pub places: Vec<usize>,
}

/// Reads what was typed. With `names`, words that mean nothing else are looked for in the names of files.
/// `here` is the folder that is meant when the words name none.
pub fn meant(
    text: &str,
    spots: &Spots,
    folders: &[String],
    here: Option<usize>,
    names: impl Fn(&Reading) -> bool,
) -> Meant {
    let mut reading = sentence::read_with(text, &spots.places);
    if names(&reading) {
        reading.look_in_names(text);
    }
    reading.spell(folders);
    let mut places = reading.places.clone();
    if !reading.not_places.is_empty() {
        if places.is_empty() {
            places = spots.saved().collect();
        }
        places.retain(|at| !reading.not_places.contains(at));
    }
    places.sort_unstable();
    places.dedup();
    let near: Vec<usize> = here.filter(|_| reading.places.is_empty()).into_iter().collect();
    let near = if near.is_empty() { &reading.places } else { &near };
    for target in [&mut reading.said.folder, &mut reading.said.copy_to].into_iter().flatten() {
        *target = spots.destination(target, near, &reading.inside);
    }
    Meant { reading, places }
}

/// What the words would do, once. Nothing is guessed.
pub fn understand(text: &str, spots: &Spots, folders: &[String]) -> Understood {
    understand_in(text, spots, folders, None)
}

/// The same, with the folder to look in if the words name none.
pub fn understand_in(text: &str, spots: &Spots, folders: &[String], here: Option<usize>) -> Understood {
    let Meant { reading, mut places } = meant(text, spots, folders, here, |_| true);
    if reading.places.is_empty() && reading.not_places.is_empty() {
        places.extend(here);
    }
    // The word that is still being typed isn't a mistake yet.
    let lost = reading.unknown.iter().find(|range| range.end < text.len()).or_else(|| reading.unknown.first());
    let says_nothing = !reading.asks() && !reading.said.acts();
    let typing = lost.map_or(says_nothing, |range| range.end == text.len());
    let why_not = match &reading.no_place {
        Some(name) => Some(t!("There is no folder \u{201c}{name}\u{201d} to look in", name = name)),
        None => lost.map(|range| {
            let words = text.get(range.clone()).unwrap_or_default();
            t!("Sorta doesn't understand \u{201c}{words}\u{201d}", words = words)
        }),
    };
    let known = reading.lit.clone();
    let parts = reading.parts.clone();
    let unknown = reading.unknown.iter().filter_map(|range| text.get(range.clone())).map(str::to_owned).collect();
    let mut read = Understood { known, unknown, why_not, typing, places, parts, ..Understood::default() };
    if !reading.unknown.is_empty() {
        return read;
    }
    if read.places.is_empty() && !reading.not_places.is_empty() {
        read.why_not = Some(t!("no folder is left to look in").to_owned());
        return read;
    }
    let mut said = reading.said.clone();
    read.finds = reading.asks() && !said.acts();
    if read.finds {
        // A rule has to say where files go. Nothing goes there: Return and the button stay off.
        said.folder = Some(NOWHERE.to_owned());
    }
    let first = read.places.first().copied().unwrap_or_default();
    let root = spots.all.get(first).map(|spot| spot.path.clone()).unwrap_or_default();
    let refused = said.targets().find_map(|folder| refused_folder(Some(&root), folder));
    let rule = match refused {
        Some(why) => Err(why),
        None if !reading.asks() => Err(t!("say which files it is for").to_owned()),
        None if !said.acts() => Err(t!("add what happens to these files").to_owned()),
        None => said.rule().map_err(|e| as_sentence(&e)),
    };
    match rule {
        Ok(rule) => read.rule = Some(rule),
        Err(why) => read.why_not = Some(why),
    }
    read
}

/// The folders that a sentence could mean: those inside, and those that rules already move files to.
pub fn folders_of(root: &Path, used: impl Iterator<Item = String>) -> Vec<String> {
    let mut folders = BTreeSet::new();
    let inside = std::fs::read_dir(root).into_iter().flatten().flatten();
    for entry in inside.take(2000) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with('.') && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            folders.insert(name);
        }
    }
    for folder in used {
        let (folder, _) = Split::of(&folder);
        if !folder.is_empty() && !folder.contains('{') {
            folders.insert(folder.to_owned());
        }
    }
    let mut folders: Vec<String> = folders.into_iter().collect();
    folders.sort_by_key(|folder| folder.to_lowercase());
    folders
}

/// An error as something to read.
pub fn as_sentence(error: &Error) -> String {
    let text = error.to_string();
    let mut chars = text.chars();
    let mut text: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
    if !text.ends_with(['.', '!', '?', '。', '！', '？', '।']) {
        text.push_str(t!("."));
    }
    text
}
