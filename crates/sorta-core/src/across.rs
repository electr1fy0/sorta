//! Files that are the same in several folders.
//!
//! Each folder keeps its own plan and its own record. Here the folders are only compared with each other, and the
//! plans are cut down to the copies that may go. Paths of files are full ones, written with `/`, so that they say
//! which folder a file is in.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::duplicates::{self, Member};
use crate::names::shortened;
use crate::platform::stat;
use crate::sorta::Job;
use crate::together::ending_after;
use crate::{DuplicateGroup, Kind, Plan, Result, Rules, Sorta, is_elsewhere, paths};

/// The full path of a file in a folder, as it is written here.
pub fn full_path(root: &str, rel: &str) -> String {
    let root = if cfg!(windows) { root.replace('\\', "/") } else { root.to_owned() };
    format!("{}/{rel}", root.trim_end_matches('/'))
}

/// Which of several folders a file belongs to: the one furthest down, for folders inside each other.
pub fn owner(roots: &[String], file: &str) -> Option<usize> {
    let holds = |root: &String| !root.is_empty() && file.starts_with(&full_path(root, ""));
    roots.iter().enumerate().filter(|(_, root)| holds(root)).max_by_key(|(_, root)| root.len()).map(|(i, _)| i)
}

/// Takes out of the plan of one of these folders what belongs to another one inside it, so that no file is in two
/// plans. A folder that holds one of the others stays where it is.
pub fn own(roots: &[String], at: usize, plan: &mut Plan) {
    let root = &roots[at];
    let inner: Vec<String> =
        roots.iter().filter(|other| *other != root && !other.is_empty()).map(|other| full_path(other, "")).collect();
    let mine = |rel: &str| {
        let file = full_path(root, rel);
        let below = full_path(&file, "");
        !inner.iter().any(|folder| {
            // Deeper ones only: a file of this folder is also below every folder above it.
            folder.len() > full_path(root, "").len() && (file.starts_with(folder) || folder.starts_with(&below))
        })
    };
    plan.operations.retain(|op| mine(&op.source));
    plan.unmatched.retain(|file| mine(file));
    plan.pending.retain(|file| mine(file));
    plan.skipped.retain(|skipped| mine(&skipped.path));
}

/// Gives files of several folders that would get the same path a number, as in `report 2.pdf`. Each plan only knows of
/// its own files, and the plans run in this order. Files that belong together get the same number.
pub fn apart(plans: &mut [Plan]) {
    let full = |root: &str, rel: &str| if is_elsewhere(rel) { rel.to_owned() } else { full_path(root, rel) };
    let mut used: HashSet<String> = HashSet::new();
    for plan in plans {
        let root = plan.root.clone();
        let key = |rel: &str| paths::collision_key(&full(&root, rel));
        let mut own: HashSet<String> = HashSet::new();
        let mut sets: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, op) in plan.operations.iter().enumerate().filter(|(_, op)| op.kind == Kind::Move) {
            own.insert(key(&op.destination));
            // The file that leads the others comes first.
            let set = sets.entry(if op.with.is_empty() { &op.source } else { &op.with }.clone()).or_default();
            set.insert(if op.with.is_empty() { 0 } else { set.len() }, i);
        }
        for set in sets.into_values() {
            if !set.iter().any(|i| used.contains(&key(&plan.operations[*i].destination))) {
                continue;
            }
            let leader = plan.operations[set[0]].destination.clone();
            let folder = paths::parent(&leader);
            let name = paths::name(&leader);
            let (stem, own_ending) =
                if plan.operations[set[0]].folder { (name, "") } else { paths::split_extension(name) };
            let endings: Vec<String> = set
                .iter()
                .map(|i| ending_after(&leader, &plan.operations[*i].destination).unwrap_or(own_ending).to_owned())
                .collect();
            let place = |name: &str| match folder {
                Some(folder) => format!("{}/{name}", folder.trim_end_matches('/')),
                None => name.to_owned(),
            };
            let is_free = |rel: &str| {
                let key = key(rel);
                !used.contains(&key) && !own.contains(&key) && stat(Path::new(&full(&root, rel))).is_err()
            };
            // One that was numbered for this plan gets the next number instead of a second one. A number that
            // the file had before, or a year, is part of its name.
            let before = paths::split_extension(paths::name(&plan.operations[set[0]].source)).0;
            let plain = stem.rsplit_once(' ').filter(|(plain, number)| {
                number.len() < 4
                    && number.parse::<usize>().is_ok()
                    && !before.ends_with(&format!(" {number}"))
                    && !is_free(&place(&format!("{plain}{own_ending}")))
            });
            let stem = plain.map_or(stem, |(plain, _)| plain);
            let longest = endings.iter().max_by_key(|end| end.len()).map_or("", String::as_str);
            let numbered = |n: usize| -> Vec<String> {
                let stem = shortened(stem, &format!(" {n}{longest}"));
                endings.iter().map(|end| place(&format!("{stem} {n}{end}"))).collect()
            };
            let found = (2..10_000).map(numbered).find(|names| names.iter().all(|rel| is_free(rel)));
            for (i, destination) in set.iter().zip(found.into_iter().flatten()) {
                own.insert(key(&destination));
                plan.operations[*i].destination = destination;
            }
        }
        used.extend(own);
    }
}

/// The same files in the folders.
#[derive(Debug, Clone, Default)]
pub struct Across {
    pub groups: Vec<Same>,
    /// Folders that couldn't be looked into, and why.
    pub left_out: Vec<(PathBuf, String)>,
}

/// Files with the same content.
#[derive(Debug, Clone)]
pub struct Same {
    pub id: String,
    pub size: u64,
    /// The one that is kept if nobody says which folder's to keep.
    pub original: String,
    pub members: Vec<Member>,
}

impl Sorta {
    /// Compares the files of several folders. With `deep`, also those in their subfolders.
    pub fn copies_across(&self, roots: &[PathBuf], deep: bool, job: &Job) -> Result<Across> {
        let mut across = Across::default();
        let mut open = Vec::new();
        for (at, path) in roots.iter().enumerate() {
            let found = self.open_root(path).and_then(|root| {
                let guarded = self.may_change(&root, false)?;
                let config = self.config(Some(&root.path), &Rules::Automatic)?.config;
                Ok((self.ignore(&root, &config, guarded)?, root))
            });
            match found {
                Ok((ignore, root)) => open.push((at, root, ignore)),
                Err(e) => across.left_out.push((path.clone(), e.to_string())),
            }
        }
        // By the place of each folder in the list, so that the ones that are left out don't shift the others.
        let mut names = vec![String::new(); roots.len()];
        for (at, root, _) in &open {
            names[*at].clone_from(&root.text);
        }
        let folders: Vec<(usize, &Path, &crate::ignore::Ignore)> =
            open.iter().map(|(at, root, ignore)| (*at, root.path.as_path(), ignore)).collect();
        across.groups = duplicates::across(&names, &folders, deep, &self.data_dir.join("cache"), job)?;
        Ok(across)
    }
}

impl Across {
    /// The copy that stays of one set, if `keep` is the folder whose files are kept.
    fn keeper<'a>(&self, same: &'a Same, keep: Option<usize>) -> &'a str {
        let kept = keep.and_then(|keep| same.members.iter().find(|one| one.root == keep && one.stays));
        kept.map_or(&same.original, |one| &one.path)
    }

    /// Cuts the plan of the folder `at` down to the copies, and says for each whether it is picked without
    /// asking. A copy in another folder may be there on purpose, so it only is once `keep` names the folder
    /// whose files are kept. `chosen` has files that someone picked to keep, by the id of their set.
    pub fn pick(&self, at: usize, plan: &mut Plan, keep: Option<usize>, chosen: &BTreeMap<String, String>) {
        let mut found: HashMap<&str, (&Same, &Member)> = HashMap::new();
        for same in &self.groups {
            for one in same.members.iter().filter(|one| one.root == at) {
                found.insert(&one.path, (same, one));
            }
        }
        let mut groups = BTreeMap::new();
        let root = plan.root.clone();
        plan.operations.retain_mut(|op| {
            if op.folder {
                return false;
            }
            let Some(&(same, one)) = found.get(full_path(&root, &op.source).as_str()) else { return false };
            let mine = chosen.get(&same.id).filter(|path| same.members.iter().any(|one| one.path == **path));
            let keeper = mine.map_or_else(|| self.keeper(same, keep), String::as_str);
            if one.path == keeper {
                return false;
            }
            // The folder whose files are kept says that the ones elsewhere can go.
            let decided = mine.is_some()
                || keep.is_some_and(|keep| keep != at && same.members.iter().any(|one| one.root == keep));
            op.optional = one.needed || !decided && !one.clear;
            op.group_id.clone_from(&same.id);
            let Some(kept) = same.members.iter().find(|one| one.path == keeper) else { return false };
            op.fingerprint.sha256.clone_from(&kept.fingerprint.sha256);
            groups.entry(same.id.clone()).or_insert_with(|| DuplicateGroup {
                id: same.id.clone(),
                keeper: keeper.to_owned(),
                members: same.members.iter().map(|one| one.path.clone()).collect(),
                fingerprints: same.members.iter().map(|one| (one.path.clone(), one.fingerprint.clone())).collect(),
                size: same.size,
            });
            true
        });
        plan.duplicate_groups = groups.into_values().collect();
        plan.folder_copies.clear();
        // A file that a rule skips is no copy to speak of.
        let paths: HashSet<&str> = found.keys().copied().collect();
        plan.skipped.retain(|skipped| paths.contains(full_path(&root, &skipped.path).as_str()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Job, Request};

    #[test]
    fn a_year_at_the_end_of_a_name_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(dir.path()).unwrap();
        let shared = base.join("shared");
        let sorta = Sorta::new(base.join("data"));
        std::fs::create_dir(&shared).unwrap();
        let rules =
            format!("rules:\n  - {{folder: {}, keywords: [.pdf]}}", serde_json::json!(shared.to_str().unwrap()));
        sorta.save_config(&sorta.global_config_path(), &rules).unwrap();
        let mut plans: Vec<Plan> = ["a", "b"]
            .into_iter()
            .map(|name| {
                let root = base.join(name);
                std::fs::create_dir(&root).unwrap();
                std::fs::write(root.join("report 2024.pdf"), name).unwrap();
                sorta.plan_sort(&Request { root, ..Request::default() }, &Job::default()).unwrap()
            })
            .collect();
        apart(&mut plans);
        let to = &plans[1].operations[0].destination;
        assert!(to.ends_with("/report 2024 2.pdf"), "{to}");
    }
}
