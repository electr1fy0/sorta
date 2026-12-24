//! Files that are the same in several folders.
//!
//! Each folder keeps its own plan and its own record. Here the folders are only compared with each other, and the
//! plans are cut down to the copies that may go. Paths of files are full ones, written with `/`, so that they say
//! which folder a file is in.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::duplicates::{self, Member};
use crate::sorta::{Job, Root};
use crate::{DuplicateGroup, Plan, Result, Rules, Sorta};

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
            let found = Root::open(path).and_then(|root| {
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
