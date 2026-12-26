//! Turning wishes ("this file should be there") into operations that can all succeed.

use crate::t;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use crate::hash::sha256;
use crate::platform::stat;
use crate::scan::FoundFile;
use crate::sorta::Job;
use crate::together::ending_after;
use crate::{Error, Kind, Operation, Result, Skipped, elsewhere, linked, paths, places};

pub(crate) struct Candidate {
    pub file: FoundFile,
    pub destination: String,
    pub kind: Kind,
    pub reason: String,
    pub group_id: String,
    /// The rule that wants this, by index.
    pub rule: Option<usize>,
    /// The file it belongs to, by path. Neither moves without the other.
    pub with: String,
    /// The kind of picture to turn it into. The destination has its ending then.
    pub convert: Option<sorta_convert::Format>,
}

impl Candidate {
    fn set(&self) -> &str {
        if self.with.is_empty() { &self.file.rel } else { &self.with }
    }
}

/// What is on its way out of the paths that the files of a plan have now.
struct Leaving {
    names: HashSet<String>,
    objects: HashSet<(u64, u64)>,
}

impl Leaving {
    fn new<'a>(items: impl Iterator<Item = &'a Candidate>) -> Self {
        let moving = items.filter(|item| !item.kind.stays_put()).map(|item| &item.file);
        let (names, objects) = moving
            .map(|file| (paths::collision_key(&file.rel), (file.fingerprint.device, file.fingerprint.inode)))
            .unzip();
        Leaving { names, objects }
    }

    /// Whether nothing will have this path. Where `docs` and `Docs` are two files, one of them can stay.
    fn frees(&self, root: &Path, rel: &str, key: &str) -> bool {
        stat(&paths::on_disk(root, rel))
            .map_or(true, |found| self.names.contains(key) && self.objects.contains(&(found.device, found.inode)))
    }
}

/// Gives files whose place is taken the first free number, as in `report 2.pdf`. Files that belong together
/// get the same one. Whatever can't be helped this way is left to [`compile`].
pub(crate) fn number_taken(root: &Path, candidates: &mut [Candidate], job: &Job) -> Result<()> {
    let moving = |item: &&Candidate| !item.kind.stays_put();
    let leaving = Leaving::new(candidates.iter());
    let mut sets: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, item) in candidates.iter().enumerate().filter(|(_, item)| moving(item)) {
        // The file that leads the others comes first.
        let set = sets.entry(item.set().to_owned()).or_default();
        set.insert(if item.with.is_empty() { 0 } else { set.len() }, i);
    }
    let mut used = HashSet::new();
    // The last number given to a name, so that many files with one name don't each start over.
    let mut last: HashMap<String, usize> = HashMap::new();
    for set in sets.into_values() {
        job.check()?;
        let leader = candidates[set[0]].destination.clone();
        let folder = paths::parent(&leader);
        let is_folder = candidates[set[0]].file.folder.is_some();
        let name = paths::name(&leader);
        let (stem, own_ending) = if is_folder { (name, "") } else { paths::split_extension(name) };
        let endings: Vec<String> = set
            .iter()
            .map(|i| ending_after(&leader, &candidates[*i].destination).unwrap_or(own_ending).to_owned())
            .collect();
        let is_free = |used: &HashSet<String>, rel: &str| {
            let key = paths::collision_key(rel);
            !used.contains(&key) && leaving.frees(root, rel, &key)
        };
        // A folder or a link with that name is rare enough to leave to the person.
        let taken = |rel: &str| {
            !is_free(&used, rel)
                && (used.contains(&paths::collision_key(rel))
                    || stat(&paths::on_disk(root, rel)).is_ok_and(|found| found.is_file() || is_folder))
        };
        if set.iter().any(|i| taken(&candidates[*i].destination)) {
            let number = last.entry(paths::collision_key(&leader)).or_insert(1);
            let numbered = |n: usize| -> Vec<String> {
                // A long name gives up its end for the number, and all of a set the same.
                let longest = endings.iter().max_by_key(|end| end.len()).map_or("", String::as_str);
                let stem = crate::names::shortened(stem, &format!(" {n}{longest}"));
                endings.iter().map(|end| paths::join(folder, &format!("{stem} {n}{end}"))).collect()
            };
            // A folder can have only so many files with one name before something else is wrong.
            let found = (*number + 1..10_000).find(|n| numbered(*n).iter().all(|rel| is_free(&used, rel)));
            if let Some(n) = found {
                *number = n;
                for (i, destination) in set.iter().zip(numbered(n)) {
                    candidates[*i].destination = destination;
                }
            }
        }
        used.extend(set.iter().map(|i| paths::collision_key(&candidates[*i].destination)));
    }
    Ok(())
}

/// Leaves out files that have nowhere to go and says why, so one conflict never blocks the rest.
pub(crate) fn compile(
    root: &Path,
    plan_id: &str,
    mut candidates: Vec<Candidate>,
    job: &Job,
) -> Result<(Vec<Operation>, Vec<Skipped>)> {
    for item in &candidates {
        job.check()?;
        paths::validate(&item.file.rel)?;
        if !crate::is_elsewhere(&item.destination) {
            paths::validate(&item.destination)?;
        }
        if paths::is_reserved(&item.destination) && item.kind != Kind::Dedupe {
            return Err(Error::new("reserved_path", format!("{:?} is Sorta's own folder", item.destination)));
        }
    }
    candidates.sort_by(|a, b| a.file.rel.cmp(&b.file.rel));

    let mut skipped = Vec::new();
    let mut parents = HashMap::new();
    let mut trusted = places::Trusted::new();
    let files = candidates.iter().filter(|item| !item.kind.stays_put() && item.file.folder.is_none());
    let held = linked::held(root, files.map(|item| item.file.rel.as_str()));
    // Skipping a file means its name stays taken, which can block another file in the next round.
    loop {
        // Files go to the Trash last, so their names are still taken while others move.
        let leaving = Leaving::new(candidates.iter());
        let mut destinations = HashSet::new();
        let before = candidates.len();
        let mut kept: Vec<Candidate> = Vec::with_capacity(before);
        let mut broken = HashSet::new();
        for item in candidates {
            job.check()?;
            // The Trash has room for any name, and a file that only gets a tag keeps its own.
            if item.kind.stays_put() {
                kept.push(item);
                continue;
            }
            let key = paths::collision_key(&item.destination);
            let taken = || !leaving.frees(root, &item.destination, &key);
            // A file that only gets a new name stays where it is.
            let moves = paths::parent(&item.destination) != paths::parent(&item.file.rel);
            let to = || paths::on_disk(root, &item.destination);
            let linked = (!held.is_empty()).then(|| held.get(&paths::collision_key(&item.file.rel))).flatten();
            let reason = if let Some(why) = linked {
                Some(why.clone())
            } else if moves && item.kind != Kind::Dedupe && trusted.holds(&to()) {
                let folder = paths::parent(&item.destination).unwrap_or(&item.destination);
                Some(places::reason(&crate::shown(folder)))
            } else if destinations.contains(&key) {
                Some(t!("another file is also going to {path}", path = item.destination))
            } else if let Some(blocked) = blocked_parent(root, &item.destination, &mut parents) {
                Some(t!("{folder} is not a normal folder", folder = blocked))
            } else if taken() {
                Some(t!("{path} already exists", path = item.destination))
            } else {
                None
            };
            match reason {
                Some(reason) => {
                    broken.insert(item.set().to_owned());
                    skipped.push(Skipped { path: item.file.rel, reason });
                }
                None => {
                    destinations.insert(key);
                    kept.push(item);
                }
            }
        }
        let (stay, kept): (Vec<_>, Vec<_>) = kept.into_iter().partition(|item| broken.contains(item.set()));
        let reason = t!("a file that belongs with it can't move");
        skipped.extend(stay.into_iter().map(|item| Skipped { path: item.file.rel, reason: reason.into() }));
        candidates = kept;
        if candidates.len() == before {
            break;
        }
    }

    let operations = candidates.into_iter().map(|item| Operation {
        id: operation_id(plan_id, item.kind, &item.file.rel, &item.destination),
        kind: item.kind,
        convert: item.convert.map_or_else(String::new, |format| format.ending().to_owned()),
        converted: None,
        original: None,
        zip: String::new(),
        created_zip: false,
        entry: String::new(),
        folder: item.file.folder.is_some(),
        tags: Vec::new(),
        untag: Vec::new(),
        source: item.file.rel,
        destination: item.destination,
        size: item.file.fingerprint.size,
        fingerprint: item.file.fingerprint,
        reason: item.reason,
        group_id: item.group_id,
        with: item.with,
        trashed: String::new(),
        run: String::new(),
        copy: String::new(),
        copied: None,
        optional: false,
        rule: item.rule,
    });
    Ok((operations.collect(), skipped))
}

pub(crate) fn operation_id(plan_id: &str, kind: Kind, source: &str, destination: &str) -> String {
    let id = sha256([plan_id, kind.as_str(), source, destination].join("\0"));
    format!("op_{}", &id[..16])
}

/// The first parent of `rel` that exists but isn't a real folder on the same disk.
pub(crate) fn blocked_parent(root: &Path, rel: &str, known: &mut HashMap<String, bool>) -> Option<String> {
    if crate::is_elsewhere(rel) {
        return elsewhere::blocked_parent(rel);
    }
    let parent = paths::parent(rel)?;
    // The top of a Mac's disk is on another one, in secret.
    let top = paths::ancestors(parent).next().filter(|_| root.parent().is_none());
    let device = stat(&top.map_or_else(|| root.to_owned(), |top| paths::on_disk(root, top))).ok()?.device;
    for ancestor in paths::ancestors(parent) {
        let good = *known.entry(ancestor.to_owned()).or_insert_with(|| {
            stat(&paths::on_disk(root, ancestor)).map_or_else(
                |e| e.kind() == std::io::ErrorKind::NotFound,
                |stat| stat.is_dir() && stat.device == device,
            )
        });
        if !good {
            return Some(ancestor.to_owned());
        }
    }
    None
}
