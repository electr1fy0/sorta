//! Finding files with identical contents.

use crate::t;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use crate::across::{full_path, owner};
use crate::compile::Candidate;
use crate::hash::{HashCache, hash_unchanged};
use crate::ignore::Ignore;
use crate::platform::{Stat, stat};
use crate::scan::{FoundFile, scan};
use crate::sorta::Job;
use crate::{DuplicateGroup, Error, FolderCopy, Kind, Result, Skipped, names, paths, together};

/// Files whose first bytes differ can't be identical, so most are never read in full.
const PROBE_BYTES: u64 = 8 * 1024;

#[derive(Default)]
pub(crate) struct Found {
    pub candidates: Vec<Candidate>,
    pub groups: Vec<DuplicateGroup>,
    pub folders: Vec<FolderCopy>,
    /// The files that only go if someone picks them.
    pub optional: HashSet<String>,
    pub warnings: Vec<String>,
    pub skipped: Vec<Skipped>,
}

/// `keepers` maps a group's id to the member to keep. Other groups keep their [`original`].
pub(crate) fn find(
    root: &Path,
    files: &[FoundFile],
    keepers: &BTreeMap<String, String>,
    cache_dir: &Path,
    job: &Job,
) -> Result<Found> {
    let mut found = Found::default();
    let groups = group_by_content(files, cache_dir, &mut found, job)?;
    if let Some(id) = keepers.keys().find(|id| !groups.contains_key(*id)) {
        return Err(Error::new("invalid_keeper", format!("keeper group {id:?} is not present in this duplicate plan")));
    }
    let originals = Originals::new(files);
    let needed = together::needed(files.iter());
    let mut leaving = HashSet::new();
    let mut groups_of = HashMap::new();
    for (id, members) in groups {
        groups_of.extend(members.iter().map(|file| (file.rel.clone(), id.clone())));
        let keeper = match keepers.get(&id) {
            Some(keeper) if !members.iter().any(|file| file.rel == *keeper) => {
                let message = format!("keeper {keeper:?} is not a member of duplicate group {id}");
                return Err(Error::new("invalid_keeper", message));
            }
            Some(keeper) => keeper.clone(),
            None => original(&members).map(|file| file.rel.clone()).unwrap_or_default(),
        };
        let mut inodes = HashSet::new();
        if members.iter().any(|file| !inodes.insert(file.fingerprint.inode)) {
            found.warnings.push(format!(
                "Duplicate group {id} contains hard-linked files; moving one link may not free disk space"
            ));
        }
        found.groups.push(group_of(id.clone(), keeper.clone(), &members));
        let extras = extras(&members, &keeper, &originals);
        for file in members.into_iter().filter(|file| file.rel != keeper) {
            if extras.get(&file.rel) == Some(&true) || needed.contains(&file.rel) {
                found.optional.insert(file.rel.clone());
            } else {
                leaving.insert(file.rel.clone());
            }
            found.candidates.push(Candidate {
                rule: None,
                with: String::new(),
                destination: holding_path(root, &file.rel),
                file,
                kind: Kind::Dedupe,
                reason: t!("Same content as {file}", file = keeper),
                group_id: id.clone(),
                convert: None,
            });
        }
    }
    found.groups.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.keeper.cmp(&b.keeper)));
    found.folders = originals.folder_copies(files, &groups_of, &leaving);
    Ok(found)
}

/// One file of a set of the same ones in several folders.
#[derive(Debug, Clone)]
pub struct Member {
    /// Which folder it is in.
    pub root: usize,
    /// Its full path, written with `/`.
    pub path: String,
    pub fingerprint: crate::Fingerprint,
    /// It is the one of its folder that stays.
    pub stays: bool,
    /// It is clearly an extra copy of another one in its own folder.
    pub clear: bool,
    /// Another file needs it where it is.
    pub needed: bool,
}

/// The files that are the same in these folders, which are given with what each leaves alone. A file that several
/// of them reach, as with folders inside each other, counts once.
pub(crate) fn across(
    names: &[String],
    folders: &[(usize, &Path, &Ignore)],
    deep: bool,
    cache_dir: &Path,
    job: &Job,
) -> Result<Vec<crate::across::Same>> {
    let mut all = Vec::new();
    let mut seen = HashSet::new();
    let mut needed = HashSet::new();
    let mut roots = HashMap::new();
    let depth = if deep { usize::MAX } else { 0 };
    for &(at, root, ignore) in folders {
        let mut files = scan(root, depth, false, ignore, job)?.files;
        files.retain(|file| owner(names, &full_path(&names[at], &file.rel)) == Some(at));
        for file in &mut files {
            file.rel = full_path(&names[at], &file.rel);
        }
        needed.extend(together::needed(files.iter()));
        // The same file under two names must not be taken for two, or the only one could go.
        files.retain(|file| seen.insert((file.fingerprint.device, file.fingerprint.inode)));
        roots.extend(files.iter().map(|file| (file.rel.clone(), at)));
        all.extend(files);
    }
    let originals = Originals::new(&all);
    let groups = group_by_content(&all, cache_dir, &mut Found::default(), job)?;
    let mut sets = Vec::new();
    for (id, members) in groups {
        let mut found = Vec::new();
        for &(at, ..) in folders {
            let near: Vec<FoundFile> = members.iter().filter(|file| roots[&file.rel] == at).cloned().collect();
            let Some(stays) = original(&near).map(|file| file.rel.clone()) else { continue };
            let extras = extras(&near, &stays, &originals);
            found.extend(near.into_iter().map(|file| Member {
                root: at,
                stays: file.rel == stays,
                clear: extras.get(&file.rel) == Some(&false),
                needed: needed.contains(&file.rel),
                path: file.rel,
                fingerprint: file.fingerprint,
            }));
        }
        let Some(original) = original(&members).map(|file| file.rel.clone()) else { continue };
        sets.push(crate::across::Same { id, size: members[0].fingerprint.size, original, members: found });
    }
    sets.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.original.cmp(&b.original)));
    Ok(sets)
}

/// The folders that are named like a copy of a folder next to them.
#[derive(Default)]
struct Originals(BTreeMap<String, String>);

impl Originals {
    fn new(files: &[FoundFile]) -> Self {
        let folders: BTreeSet<&str> =
            files.iter().filter_map(|file| paths::parent(&file.rel)).flat_map(paths::ancestors).collect();
        let mut originals = BTreeMap::new();
        for folder in &folders {
            let near = paths::parent(folder);
            let name = paths::name(folder);
            // `x - Copy - Copy` is a copy of `x`, or of `x - Copy` if there is no `x`.
            let shorter = std::iter::successors(names::without_copy_mark(name), |name| names::without_copy_mark(name));
            let original = shorter.map(|name| paths::join(near, name)).filter(|path| folders.contains(path.as_str()));
            if let Some(original) = original.last() {
                originals.insert((*folder).to_owned(), original);
            }
        }
        Originals(originals)
    }

    /// The outermost folder above a file that is a copy, the other folder, and where the file would be in that.
    fn counterpart(&self, rel: &str) -> Option<(&str, &str, String)> {
        let above = paths::ancestors(paths::parent(rel)?);
        let (folder, original) = above.into_iter().filter_map(|folder| self.0.get_key_value(folder)).min()?;
        Some((folder, original, format!("{original}{}", &rel[folder.len()..])))
    }

    /// `leaving` are the files that go unless someone says otherwise, and `groups` the group of each file that has
    /// the same content as another.
    fn folder_copies(
        &self,
        files: &[FoundFile],
        groups: &HashMap<String, String>,
        leaving: &HashSet<String>,
    ) -> Vec<FolderCopy> {
        let sizes: HashMap<&str, u64> = files.iter().map(|file| (file.rel.as_str(), file.fingerprint.size)).collect();
        let mut copies: BTreeMap<&str, FolderCopy> = BTreeMap::new();
        for file in files {
            let Some((folder, original, other)) = self.counterpart(&file.rel) else { continue };
            let copy = copies.entry(folder).or_insert_with(|| FolderCopy {
                folder: folder.to_owned(),
                original: original.to_owned(),
                files: Vec::new(),
                differ: Vec::new(),
            });
            let size = sizes.get(other.as_str());
            let same = groups.get(&file.rel).is_some_and(|group| groups.get(&other) == Some(group));
            if same && leaving.contains(&file.rel) {
                copy.files.push(file.rel.clone());
            } else if !same && !(file.fingerprint.size == 0 && size == Some(&0)) {
                copy.differ.push(file.rel.clone());
            }
        }
        copies.into_values().filter(|copy| !copy.files.is_empty()).collect()
    }
}

/// Every file of a group but the keeper, and whether it may be there on purpose. It clearly isn't if it is named
/// like a copy, itself or a folder of it. Otherwise it is one too if it is next to a file that is the same, unless
/// identical files are normal there: see [`Series`] and [`read_by_name`].
fn extras(members: &[FoundFile], keeper: &str, originals: &Originals) -> HashMap<String, bool> {
    let same: HashSet<&str> = members.iter().map(|file| file.rel.as_str()).collect();
    let mut ranked: Vec<&FoundFile> = members.iter().collect();
    ranked.sort_by_key(|file| (file.rel != keeper, rank(members, file)));
    // What the files before this one are called with `#` for each number, by folder.
    let mut folders: HashMap<Option<&str>, Series> = HashMap::new();
    let mut extras = HashMap::new();
    for file in ranked {
        let mut marks = copy_marks(&file.rel);
        // A folder named like a copy of another says nothing about a file that the other one doesn't have.
        if let Some((folder, _, other)) = originals.counterpart(&file.rel)
            && !same.contains(other.as_str())
        {
            marks -= names::copy_marks(paths::name(folder));
        }
        let marked = marks > copy_marks(keeper);
        let near = folders.entry(paths::parent(&file.rel));
        let next_to_one = matches!(near, Entry::Occupied(_));
        let in_series = !near.or_default().insert(paths::name(&file.rel));
        if file.rel == keeper {
            continue;
        }
        let named_as_copy = names::copy_marks(paths::split_extension(paths::name(&file.rel)).0) > 0;
        let clear = marked || next_to_one && (named_as_copy || !in_series && !read_by_name(&file.rel));
        extras.insert(file.rel.clone(), !clear);
    }
    extras
}

/// Names that only differ in a number, such as the frames of an animation or the slices of a scan. They are there
/// on purpose, also when two look the same.
#[derive(Default)]
struct Series(HashSet<String>);

impl Series {
    /// Adds a name, and says whether it is the first of its series. A name without a number is in none.
    fn insert(&mut self, name: &str) -> bool {
        let (mut stem, ending) = paths::split_extension(name);
        // `scan (2)` and `scan (3)` are copies of `scan`, whether or not that is there.
        while let Some(shorter) = names::without_copy_mark(stem) {
            stem = shorter;
        }
        let mut shape = String::new();
        for c in stem.chars() {
            match c.is_ascii_digit() {
                true if shape.ends_with('#') => {}
                true => shape.push('#'),
                false => shape.extend(c.to_lowercase()),
            }
        }
        !shape.contains('#') || self.0.insert(shape + &ending.to_lowercase())
    }
}

/// Whether a program finds this file by its name, such as code, settings, labels or data. One can't stand in for
/// another, even while both hold the same.
fn read_by_name(rel: &str) -> bool {
    const ENDINGS: [&str; 62] = [
        "c",
        "cc",
        "cpp",
        "h",
        "hpp",
        "cs",
        "css",
        "go",
        "html",
        "htm",
        "java",
        "js",
        "jsx",
        "mjs",
        "cjs",
        "ts",
        "tsx",
        "vue",
        "svelte",
        "py",
        "rb",
        "rs",
        "php",
        "swift",
        "kt",
        "m",
        "lua",
        "dart",
        "scala",
        "sh",
        "bat",
        "ps1",
        "sql",
        "json",
        "yaml",
        "yml",
        "toml",
        "ini",
        "cfg",
        "conf",
        "config",
        "env",
        "properties",
        "plist",
        "xml",
        "lock",
        "meta",
        "csv",
        "tsv",
        "dat",
        "prj",
        "dll",
        "so",
        "dylib",
        "po",
        "strings",
        "resx",
        "arb",
        "tex",
        "bib",
        "cube",
        "mat",
    ];
    let name = paths::name(rel);
    let ending = paths::split_extension(name).1.trim_start_matches('.').to_ascii_lowercase();
    let icons = paths::parent(rel).is_some_and(|folder| {
        let folder = folder.to_ascii_lowercase();
        folder.ends_with(".iconset") || folder.ends_with(".appiconset")
    });
    // Without an ending, such as `LICENSE` or `Makefile`.
    ending.is_empty() || ENDINGS.contains(&ending.as_str()) || icons
}

/// Files that are the same as another one that stays, for rules that ask for them.
#[derive(Default)]
pub(crate) struct Copies {
    /// With the files in subfolders, and without them.
    deep: Extras,
    flat: Extras,
    pub folders: Vec<FolderCopy>,
}

#[derive(Default)]
struct Extras {
    groups: Vec<DuplicateGroup>,
    /// The group of each file that isn't the one to keep, and whether it may be there on purpose.
    of: HashMap<String, (usize, bool)>,
}

impl Copies {
    /// Compares files with each other, all of them if `deep` is set and only those next to each other if `flat` is.
    /// Every file that isn't as large as one of the `asked` is left out, because nobody wants to know. Only with
    /// `also` do files count that may be there on purpose.
    pub fn find(
        files: &[FoundFile],
        asked: &[FoundFile],
        (deep, flat): (bool, bool),
        also: bool,
        keepers: &BTreeMap<String, String>,
        cache_dir: &Path,
        job: &Job,
    ) -> Result<Self> {
        let sizes: HashSet<u64> = asked.iter().map(|file| file.fingerprint.size).collect();
        let folders: HashSet<_> = asked.iter().map(|file| paths::parent(&file.rel)).collect();
        let originals = Originals::new(files);
        let needed = together::needed(files.iter());
        let all = files;
        let files = files.iter().filter(|file| sizes.contains(&file.fingerprint.size));
        let mut groups_of = HashMap::new();
        let mut leaving = HashSet::new();
        let mut look = |files: Vec<FoundFile>, mark: &str| -> Result<Extras> {
            let mut extras = Extras::default();
            for (id, members) in group_by_content(&files, cache_dir, &mut Found::default(), job)? {
                let id = format!("{id}{mark}");
                let chosen = keepers.get(&id).filter(|keeper| members.iter().any(|file| file.rel == **keeper));
                let keeper = chosen.cloned().or_else(|| original(&members).map(|file| file.rel.clone()));
                let group = group_of(id, keeper.unwrap_or_default(), &members);
                for (rel, optional) in self::extras(&members, &group.keeper, &originals) {
                    let optional = optional || needed.contains(&rel);
                    // Only the look into subfolders can tell whether a folder is a copy.
                    if mark.is_empty() {
                        groups_of.insert(rel.clone(), group.id.clone());
                        if !optional {
                            leaving.insert(rel.clone());
                        }
                    }
                    if also || !optional {
                        extras.of.insert(rel, (extras.groups.len(), optional));
                    }
                }
                if mark.is_empty() {
                    groups_of.insert(group.keeper.clone(), group.id.clone());
                }
                extras.groups.push(group);
            }
            Ok(extras)
        };
        let mut copies = Copies::default();
        if deep {
            copies.deep = look(files.clone().cloned().collect(), "")?;
        }
        if flat {
            for folder in folders {
                let near: Vec<_> = files.clone().filter(|file| paths::parent(&file.rel) == folder).cloned().collect();
                let start = copies.flat.groups.len();
                // The same content can be in two folders, and each keeps one.
                let found = look(near, &format!("_{}", folder.unwrap_or_default()))?;
                copies.flat.of.extend(found.of.into_iter().map(|(rel, (group, also))| (rel, (start + group, also))));
                copies.flat.groups.extend(found.groups);
            }
        }
        // A file whose size nobody asked about wasn't read, so nothing can be said about it.
        let known: Vec<FoundFile> = all
            .iter()
            .filter(|file| {
                let other = originals.counterpart(&file.rel).map(|(_, _, other)| other);
                sizes.contains(&file.fingerprint.size)
                    || other.is_some_and(|other| {
                        all.iter().all(|one| one.rel != other || one.fingerprint.size != file.fingerprint.size)
                    })
            })
            .cloned()
            .collect();
        if deep {
            copies.folders = originals.folder_copies(&known, &groups_of, &leaving);
        }
        Ok(copies)
    }

    pub fn is_extra(&self, rel: &str, deep: bool) -> bool {
        self.group(rel, deep).is_some()
    }

    /// The files that are the same as this one, if it isn't the one to keep.
    pub fn group(&self, rel: &str, deep: bool) -> Option<&DuplicateGroup> {
        let extras = if deep { &self.deep } else { &self.flat };
        extras.of.get(rel).map(|(group, _)| &extras.groups[*group])
    }

    /// Whether this one may be there on purpose.
    pub fn is_optional(&self, rel: &str, deep: bool) -> bool {
        let extras = if deep { &self.deep } else { &self.flat };
        extras.of.get(rel).is_some_and(|(_, optional)| *optional)
    }
}

fn group_of(id: String, keeper: String, members: &[FoundFile]) -> DuplicateGroup {
    DuplicateGroup {
        id,
        keeper,
        members: members.iter().map(|file| file.rel.clone()).collect(),
        fingerprints: members.iter().map(|file| (file.rel.clone(), file.fingerprint.clone())).collect(),
        size: members[0].fingerprint.size,
    }
}

/// The file that the others were most likely copied from: the one with the fewest marks of a copy in
/// its name and its folders' names, and then the oldest.
fn original(members: &[FoundFile]) -> Option<&FoundFile> {
    // Some disks don't note when a file was created. Then only the changes can be compared.
    let all_say_created = members.iter().all(|file| file.fingerprint.created > 0);
    members.iter().min_by_key(|file| rank_of(file, all_say_created))
}

fn rank<'a>(members: &[FoundFile], file: &'a FoundFile) -> (usize, i64, i64, usize, &'a String) {
    rank_of(file, members.iter().all(|file| file.fingerprint.created > 0))
}

fn rank_of(file: &FoundFile, all_say_created: bool) -> (usize, i64, i64, usize, &String) {
    let created = if all_say_created { file.fingerprint.created } else { 0 };
    // A copy can keep both dates. The shorter name is the better guess then.
    let length = paths::name(&file.rel).chars().count();
    (copy_marks(&file.rel), created, file.fingerprint.mod_time, length, &file.rel)
}

fn copy_marks(rel: &str) -> usize {
    let folders = paths::parent(rel).into_iter().flat_map(|parent| parent.split('/'));
    let (stem, _) = paths::split_extension(paths::name(rel));
    folders.chain([stem]).map(names::copy_marks).sum()
}

/// Where a duplicate waits until someone deletes it: its own path inside the holding folder.
fn holding_path(root: &Path, rel: &str) -> String {
    let (stem, extension) = paths::split_extension(paths::name(rel));
    let folder = paths::parent(rel).map_or(paths::HOLDING.to_owned(), |parent| format!("{}/{parent}", paths::HOLDING));
    (1..)
        .map(
            |n| {
                if n == 1 { format!("{folder}/{stem}{extension}") } else { format!("{folder}/{stem} ({n}){extension}") }
            },
        )
        .find(|path| stat(&paths::on_disk(root, path)).is_err())
        .unwrap_or_default()
}

impl Found {
    /// One file that can't be read, or that changes meanwhile, doesn't stop the search.
    fn readable(&mut self, file: &FoundFile, hash: Result<String>) -> Result<Option<String>> {
        match hash {
            Ok(hash) => Ok(Some(hash)),
            Err(e) if e.code == "cancelled" => Err(e),
            Err(e) => {
                let changed = e.code == "file_changed";
                let reason = if changed { t!("it changed while it was being read") } else { t!("it can't be opened") };
                self.skipped.push(Skipped { path: file.rel.clone(), reason: reason.into() });
                Ok(None)
            }
        }
    }
}

/// The hash of a whole file, and what to remember it by if it wasn't known.
fn full_hash(file: &FoundFile, cache: &HashCache, job: &Job) -> Result<(String, Option<Stat>)> {
    let failed = |e| Error::io(&file.path, &e);
    let before = stat(&file.path).map_err(failed)?;
    if !file.fingerprint.same_metadata(&(&before).into()) {
        return Err(Error::file_changed(&file.rel));
    }
    if let Some(hash) = cache.get(&file.path, &before) {
        return Ok((hash.to_owned(), None));
    }
    let hash = hash_unchanged(&file.path, &file.rel, &file.fingerprint, u64::MAX, job)?;
    if stat(&file.path).map_err(failed)? != before {
        return Err(Error::file_changed(&file.rel));
    }
    Ok((hash, Some(before)))
}

/// Groups of two or more identical files, by group id. Members are in path order.
fn group_by_content(
    files: &[FoundFile],
    cache_dir: &Path,
    found: &mut Found,
    job: &Job,
) -> Result<BTreeMap<String, Vec<FoundFile>>> {
    let mut by_size: BTreeMap<u64, Vec<&FoundFile>> = BTreeMap::new();
    // Empty files are all the same and take up no room.
    for file in files.iter().filter(|file| file.fingerprint.size > 0) {
        by_size.entry(file.fingerprint.size).or_default().push(file);
    }
    let same_size: Vec<_> = by_size.into_values().filter(|group| group.len() > 1).flatten().collect();
    // Files are read on several threads. Only the second, longer round shows progress.
    let quiet = Job { cancelled: job.cancelled, progress: None };
    let probes = quiet.each("hashing", &same_size, |file| {
        hash_unchanged(&file.path, &file.rel, &file.fingerprint, PROBE_BYTES, job)
    })?;
    let mut by_probe: BTreeMap<(u64, String), Vec<&FoundFile>> = BTreeMap::new();
    for (file, probe) in same_size.into_iter().zip(probes) {
        let Some(probe) = found.readable(file, probe)? else { continue };
        by_probe.entry((file.fingerprint.size, probe)).or_default().push(file);
    }

    let candidates: Vec<_> = by_probe.into_values().filter(|group| group.len() > 1).flatten().collect();
    let mut cache = HashCache::load(cache_dir);
    let hashes = job.each("hashing", &candidates, |file| full_hash(file, &cache, job))?;
    let mut by_hash: BTreeMap<String, Vec<FoundFile>> = BTreeMap::new();
    for (file, hashed) in candidates.into_iter().zip(hashes) {
        let remember = hashed.as_ref().ok().and_then(|(_, stat)| stat.clone());
        let Some(hash) = found.readable(file, hashed.map(|(hash, _)| hash))? else { continue };
        if let Some(stat) = remember {
            cache.put(&file.path, &stat, &hash);
        }
        let mut file = file.clone();
        file.fingerprint.sha256 = hash.clone();
        by_hash.entry(hash).or_default().push(file);
    }
    if cache.save().is_err() {
        found.warnings.push("The duplicate hash cache could not be saved; this does not affect the preview".into());
    }
    by_hash.retain(|_, group| group.len() > 1);
    Ok(by_hash
        .into_iter()
        .map(|(hash, mut group)| {
            group.sort_by(|a, b| a.rel.cmp(&b.rel));
            (format!("g_{}", &hash[..16]), group)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Fingerprint;

    #[test]
    fn the_original_is_kept() {
        // Path, created, changed. The first of each is the one to keep.
        for files in [
            // A copy loses, even if its date says that it is older.
            &[("beach day.jpg", 9, 9), ("beach day copy.jpg", 1, 1), ("beach day (1).jpg", 2, 2)][..],
            &[("dist/x.jpg", 9, 9), ("dist copy/x.jpg", 1, 1)],
            &[("dist/a/x.jpg", 9, 9), ("dist (1)/a/x.jpg", 1, 1)],
            &[("Hard copy.pdf", 9, 9), ("Hard copy (1).pdf", 1, 1)],
            // Then the oldest wins, whatever its name.
            &[("a long name.jpg", 1, 9), ("b.jpg", 2, 1)],
            &[("x copy 2.jpg", 1, 1), ("x copy.jpg", 2, 2)],
            // Unless one of them doesn't say when it was created.
            &[("a long name.jpg", 5, 1), ("b.jpg", 0, 2)],
            // Then the shortest name.
            &[("z.jpg", 1, 1), ("a long name.jpg", 1, 1)],
            &[("a.jpg", 1, 1), ("b.jpg", 1, 1)],
        ] {
            let mut members: Vec<_> = files
                .iter()
                .map(|&(rel, created, mod_time)| FoundFile {
                    folder: None,
                    rel: rel.into(),
                    path: rel.into(),
                    fingerprint: Fingerprint { created, mod_time, ..Fingerprint::default() },
                })
                .collect();
            assert_eq!(original(&members).unwrap().rel, files[0].0);
            members.reverse();
            assert_eq!(original(&members).unwrap().rel, files[0].0);
        }
    }

    #[test]
    fn one_unreadable_file_does_not_stop_the_search() {
        let dir = tempfile::tempdir().unwrap();
        let mut files: Vec<_> = ["a.txt", "b.txt", "c.txt", "d.txt"]
            .iter()
            .map(|name| {
                let path = dir.path().join(name);
                std::fs::write(&path, "same").unwrap();
                FoundFile { rel: (*name).into(), fingerprint: (&stat(&path).unwrap()).into(), path, folder: None }
            })
            .collect();
        std::fs::remove_file(&files[1].path).unwrap();
        files[2].fingerprint.mod_time -= 1;
        let found = find(dir.path(), &files, &BTreeMap::new(), dir.path(), &Job::default()).unwrap();
        assert_eq!(found.groups[0].members, ["a.txt", "d.txt"]);
        let skipped: Vec<_> = found.skipped.iter().map(|s| (s.path.as_str(), s.reason.as_str())).collect();
        assert_eq!(skipped, [("b.txt", "it can't be opened"), ("c.txt", "it changed while it was being read")]);
    }
}
