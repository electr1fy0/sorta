//! Finding files with identical contents.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use crate::compile::Candidate;
use crate::hash::{HashCache, hash_unchanged};
use crate::platform::stat;
use crate::scan::FoundFile;
use crate::sorta::Job;
use crate::{DuplicateGroup, Error, Kind, Progress, Result, Skipped, names, paths};

/// Files whose first bytes differ can't be identical, so most are never read in full.
const PROBE_BYTES: u64 = 8 * 1024;

#[derive(Default)]
pub(crate) struct Found {
    pub candidates: Vec<Candidate>,
    pub groups: Vec<DuplicateGroup>,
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
    for (id, members) in groups {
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
        for file in members.into_iter().filter(|file| file.rel != keeper) {
            found.candidates.push(Candidate {
                rule: None,
                with: String::new(),
                destination: holding_path(root, &file.rel),
                file,
                kind: Kind::Dedupe,
                reason: format!("Same content as {keeper}"),
                group_id: id.clone(),
            });
        }
    }
    found.groups.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.keeper.cmp(&b.keeper)));
    Ok(found)
}

/// Files that are the same as another one that stays, for rules that ask for them.
#[derive(Default)]
pub(crate) struct Copies {
    /// With the files in subfolders, and without them.
    deep: Extras,
    flat: Extras,
}

#[derive(Default)]
struct Extras {
    groups: Vec<DuplicateGroup>,
    /// The group of each file that isn't the one to keep.
    of: HashMap<String, usize>,
}

impl Copies {
    /// Compares files with each other, all of them if `deep` is set and only those next to each other if `flat` is.
    /// Every file that isn't as large as one of the `asked` is left out, because nobody wants to know.
    pub fn find(
        files: &[FoundFile],
        asked: &[FoundFile],
        (deep, flat): (bool, bool),
        keepers: &BTreeMap<String, String>,
        cache_dir: &Path,
        job: &Job,
    ) -> Result<Self> {
        let sizes: HashSet<u64> = asked.iter().map(|file| file.fingerprint.size).collect();
        let folders: HashSet<_> = asked.iter().map(|file| paths::parent(&file.rel)).collect();
        let files = files.iter().filter(|file| sizes.contains(&file.fingerprint.size));
        let look = |files: Vec<FoundFile>, mark: &str| -> Result<Extras> {
            let mut extras = Extras::default();
            for (id, members) in group_by_content(&files, cache_dir, &mut Found::default(), job)? {
                let id = format!("{id}{mark}");
                let chosen = keepers.get(&id).filter(|keeper| members.iter().any(|file| file.rel == **keeper));
                let keeper = chosen.cloned().or_else(|| original(&members).map(|file| file.rel.clone()));
                let group = group_of(id, keeper.unwrap_or_default(), &members);
                let others = group.members.iter().filter(|rel| **rel != group.keeper);
                extras.of.extend(others.map(|rel| (rel.clone(), extras.groups.len())));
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
                copies.flat.of.extend(found.of.into_iter().map(|(rel, group)| (rel, start + group)));
                copies.flat.groups.extend(found.groups);
            }
        }
        Ok(copies)
    }

    pub fn is_extra(&self, rel: &str, deep: bool) -> bool {
        self.group(rel, deep).is_some()
    }

    /// The files that are the same as this one, if it isn't the one to keep.
    pub fn group(&self, rel: &str, deep: bool) -> Option<&DuplicateGroup> {
        let extras = if deep { &self.deep } else { &self.flat };
        extras.of.get(rel).map(|group| &extras.groups[*group])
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
    members.iter().min_by_key(|file| {
        let created = if all_say_created { file.fingerprint.created } else { 0 };
        // A copy can keep both dates. The shorter name is the better guess then.
        let length = paths::name(&file.rel).chars().count();
        (copy_marks(&file.rel), created, file.fingerprint.mod_time, length, &file.rel)
    })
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
                let reason = if changed { "it changed while it was being read" } else { "it can't be opened" };
                self.skipped.push(Skipped { path: file.rel.clone(), reason: reason.into() });
                Ok(None)
            }
        }
    }
}

fn full_hash(file: &FoundFile, cache: &mut HashCache, job: &Job) -> Result<String> {
    let failed = |e| Error::io(&file.path, &e);
    let before = stat(&file.path).map_err(failed)?;
    if !file.fingerprint.same_metadata(&(&before).into()) {
        return Err(Error::file_changed(&file.rel));
    }
    if let Some(hash) = cache.get(&file.path, &before) {
        return Ok(hash.to_owned());
    }
    let hash = hash_unchanged(&file.path, &file.rel, &file.fingerprint, u64::MAX, job)?;
    if stat(&file.path).map_err(failed)? != before {
        return Err(Error::file_changed(&file.rel));
    }
    cache.put(&file.path, &before, &hash);
    Ok(hash)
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
    let mut by_probe: BTreeMap<(u64, String), Vec<&FoundFile>> = BTreeMap::new();
    for file in by_size.into_values().filter(|group| group.len() > 1).flatten() {
        let probe = hash_unchanged(&file.path, &file.rel, &file.fingerprint, PROBE_BYTES, job);
        let Some(probe) = found.readable(file, probe)? else { continue };
        by_probe.entry((file.fingerprint.size, probe)).or_default().push(file);
    }

    let candidates: Vec<_> = by_probe.into_values().filter(|group| group.len() > 1).flatten().collect();
    let total = candidates.len();
    let mut cache = HashCache::load(cache_dir);
    let mut by_hash: BTreeMap<String, Vec<FoundFile>> = BTreeMap::new();
    for (i, file) in candidates.into_iter().enumerate() {
        job.check()?;
        let hash = full_hash(file, &mut cache, job);
        let Some(hash) = found.readable(file, hash)? else { continue };
        let mut file = file.clone();
        file.fingerprint.sha256 = hash.clone();
        by_hash.entry(hash).or_default().push(file);
        job.report(Progress { stage: "hashing", completed: i + 1, total });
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
                FoundFile { rel: (*name).into(), fingerprint: (&stat(&path).unwrap()).into(), path }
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
