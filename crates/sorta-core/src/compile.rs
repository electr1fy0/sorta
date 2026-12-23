//! Turning wishes ("this file should be there") into operations that can all succeed.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::hash::sha256;
use crate::platform::stat;
use crate::scan::FoundFile;
use crate::sorta::Job;
use crate::{Error, Kind, Operation, Result, Skipped, elsewhere, paths};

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
}

impl Candidate {
    fn set(&self) -> &str {
        if self.with.is_empty() { &self.file.rel } else { &self.with }
    }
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
    // Skipping a file means its name stays taken, which can block another file in the next round.
    loop {
        // Files go to the Trash last, so their names are still taken while others move.
        let moving = candidates.iter().filter(|item| item.kind != Kind::Trash);
        let sources: HashSet<String> = moving.map(|item| paths::collision_key(&item.file.rel)).collect();
        let mut destinations = HashSet::new();
        let before = candidates.len();
        let mut kept: Vec<Candidate> = Vec::with_capacity(before);
        let mut broken = HashSet::new();
        for item in candidates {
            job.check()?;
            // The Trash has room for any name.
            if item.kind == Kind::Trash {
                kept.push(item);
                continue;
            }
            let key = paths::collision_key(&item.destination);
            let taken = || !sources.contains(&key) && stat(&paths::on_disk(root, &item.destination)).is_ok();
            let reason = if destinations.contains(&key) {
                Some(format!("another file is also going to {}", item.destination))
            } else if let Some(blocked) = blocked_parent(root, &item.destination, &mut parents) {
                Some(format!("{blocked} is not a normal folder"))
            } else if taken() {
                Some(format!("{} already exists", item.destination))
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
        let reason = "a file that belongs with it can't move";
        skipped.extend(stay.into_iter().map(|item| Skipped { path: item.file.rel, reason: reason.into() }));
        candidates = kept;
        if candidates.len() == before {
            break;
        }
    }

    let operations = candidates.into_iter().map(|item| Operation {
        id: operation_id(plan_id, item.kind, &item.file.rel, &item.destination),
        kind: item.kind,
        source: item.file.rel,
        destination: item.destination,
        size: item.file.fingerprint.size,
        fingerprint: item.file.fingerprint,
        reason: item.reason,
        group_id: item.group_id,
        with: item.with,
        trashed: String::new(),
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
