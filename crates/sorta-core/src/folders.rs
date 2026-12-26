//! Rules for whole folders. Such a rule takes a folder directly inside the sorted one, and moves it as one piece
//! with all that is in it. A mistake here costs someone a whole folder, so anything doubtful keeps it where it is.

use crate::i18n::tr;
use crate::t;
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::compile::Candidate;
use crate::conditions::Look;
use crate::config::{Config, Rule, TRASH};
use crate::duplicates::Copies;
use crate::guard::{Names, is_housekeeping, is_package, is_system, whole};
use crate::hash::sha256;
use crate::ignore::{Ignore, OWN_RULES, UNFINISHED};
use crate::platform::{self, FileKind, stat, unsupported};
use crate::scan::FoundFile;
use crate::sorta::{Draft, Job, Request, Root, Sorta, rule_folder};
use crate::{Fingerprint, Kind, Operation, Plan, Result, Skipped, names, paths, trash};

/// More than this in one folder is too much to be sure about.
const LIMIT: usize = 100_000;

/// The names that systems and cloud disks give the folders in a home folder.
const AT_HOME: [&str; 17] = [
    "desktop",
    "downloads",
    "documents",
    "pictures",
    "music",
    "movies",
    "videos",
    "public",
    "library",
    "applications",
    "appdata",
    "templates",
    "onedrive",
    "dropbox",
    "google drive",
    "icloud drive",
    "iclouddrive",
];

/// What a folder holds.
#[derive(Debug, Default)]
pub(crate) struct Inside {
    /// The size of all files in it.
    pub size: u64,
    /// The last time that anything in it arrived or changed, in nanoseconds since the Unix epoch.
    pub changed: i64,
    /// The names of the files in it, in lower case, but not the hidden ones.
    pub names: Vec<String>,
    /// Whether there is any file in it, hidden ones too, other than what a system leaves everywhere.
    pub has_files: bool,
    /// Changes when anything in it is added, removed, renamed or written.
    pub digest: String,
    /// Why it has to stay where it is, if it does.
    pub stays: Option<String>,
}

/// What a system writes into folders by itself. It says nothing about the folder.
fn is_litter(name: &str) -> bool {
    let name = name.to_lowercase();
    name.starts_with("._") || [".ds_store", "thumbs.db", "desktop.ini", "ehthumbs.db", "icon\r"].contains(&&*name)
}

/// Looks at everything in a folder. It goes on past what keeps the folder where it is, so rules can still be asked
/// about it. `ignore` has what never to touch, with paths that start at `rel`. The paths in `except` count as not
/// there, such as files that leave before the folder moves.
pub(crate) fn survey(
    path: &Path,
    rel: &str,
    ignore: Option<&Ignore>,
    except: &HashSet<String>,
    job: &Job,
) -> Result<Inside> {
    let mut inside = Inside::default();
    let Ok(top) = stat(path) else {
        inside.stays = Some(t!("it can't be read").into());
        return Ok(inside);
    };
    inside.changed = platform::arrived(path, top.mod_time);
    let mut lines = Vec::new();
    let mut folders: Vec<(PathBuf, String)> = vec![(path.to_owned(), rel.to_owned())];
    let mut left = LIMIT;
    while let Some((folder, rel)) = folders.pop() {
        job.check()?;
        let entries = std::fs::read_dir(&folder).and_then(|entries| entries.collect::<std::io::Result<Vec<_>>>());
        let Ok(entries) = entries else {
            inside.stays.get_or_insert_with(|| t!("{path} can't be read", path = rel));
            continue;
        };
        let mut names = Names::default();
        entries.iter().for_each(|entry| names.add(&entry.file_name().to_string_lossy()));
        // Rules that can't be written into their folder are kept with Sorta, so nothing inside shows them.
        if ignore.is_some_and(|ignore| ignore.has_own_rules(&folder)) {
            inside.stays.get_or_insert_with(|| match folder == path {
                true => tr(OWN_RULES).into(),
                false => t!("{path} has its own rules", path = rel),
            });
        }
        if let Some(kind) = whole(&folder, &names, false) {
            // A project that was asked about can be huge, and no rule goes into one.
            if folder == path {
                inside.stays = Some(t!("it is {kind}", kind = kind));
                break;
            }
            inside.stays.get_or_insert_with(|| t!("{path} is {kind}", path = rel, kind = kind));
        }
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let child = format!("{rel}/{name}");
            let at = entry.path();
            if except.contains(&child) {
                continue;
            }
            let Some(left_now) = left.checked_sub(1) else {
                inside.stays.get_or_insert_with(|| t!("there is too much in it to check").into());
                folders.clear();
                break;
            };
            left = left_now;
            let Ok(found) = stat(&at) else {
                inside.stays.get_or_insert_with(|| t!("{path} can't be read", path = child));
                continue;
            };
            if is_litter(&name) {
                continue;
            }
            let is_dir = found.kind == FileKind::Dir;
            let lower = name.to_lowercase();
            let unfinished = UNFINISHED.iter().any(|end| *end != ".tmp" && lower.ends_with(end));
            let kept = || ignore.and_then(|ignore| ignore.explain(&child, is_dir)).filter(|by| by.source != "builtin");
            let why = if name == paths::RESERVED {
                Some(if folder == path {
                    t!("it has its own rules").into()
                } else {
                    t!("{path} has its own rules", path = rel)
                })
            } else if unfinished || names.unfinished(&name) {
                Some(t!("{path} is still downloading", path = child))
            } else if name.starts_with("~$") {
                Some(t!("a document in it is open").into())
            } else if is_dir && is_package(&name) {
                Some(t!("{path} is an app or a library", path = child))
            } else if is_dir && found.device != top.device {
                Some(t!("{path} is on another disk", path = child))
            } else if kept().is_some() {
                Some(t!("you told Sorta to never touch {path}", path = child))
            } else if !is_dir && matches!(unsupported(&at), Ok(Some("cloud placeholder"))) {
                Some(t!("some of its files are only in the cloud").into())
            } else {
                None
            };
            let elsewhere = is_dir && found.device != top.device;
            if let Some(why) = why {
                inside.stays.get_or_insert(why);
            }
            // Another disk can be slow, and nothing on it moves with the folder.
            if elsewhere {
                continue;
            }
            let changed = platform::arrived(&at, found.mod_time);
            inside.changed = inside.changed.max(changed);
            match found.kind {
                // A folder's size and time say what the entries in it already do.
                FileKind::Dir => {
                    lines.push(format!("{child}/"));
                    folders.push((at, child));
                }
                _ => {
                    inside.has_files = true;
                    lines.push(format!("{child}\0{}\0{}", found.size, found.mod_time));
                    if found.kind == FileKind::File {
                        inside.size = inside.size.saturating_add(found.size);
                        if !name.starts_with('.') && !found.hidden && !is_housekeeping(&name) {
                            inside.names.push(lower);
                        }
                    }
                }
            }
        }
    }
    lines.sort_unstable();
    inside.digest = sha256(lines.join("\n"));
    Ok(inside)
}

/// Why a folder is one that nobody moves, whatever is in it.
pub(crate) fn special(path: &Path, home: Option<&Path>) -> Option<&'static str> {
    let name = path.file_name().map(|name| name.to_string_lossy().to_lowercase()).unwrap_or_default();
    if is_system(path, home) {
        return Some(t!("it belongs to the system"));
    }
    if is_package(&name) {
        return Some(t!("it is an app or a library"));
    }
    let home = home?;
    if home.starts_with(path) {
        return Some(t!("it holds your home folder"));
    }
    if path.parent() == home.parent() {
        return Some(t!("it is someone's home folder"));
    }
    let cloud = name.starts_with("onedrive - ") || name.starts_with("creative cloud");
    (path.parent() == Some(home) && (cloud || AT_HOME.contains(&name.as_str())))
        .then_some(t!("it is one of your home folder's own folders"))
}

/// The folders directly inside `root` that rules may look at. Hidden ones, links and ignored ones are not among them.
pub(crate) fn candidates_in(root: &Path, ignore: &Ignore, job: &Job) -> Result<Vec<(String, PathBuf, platform::Stat)>> {
    let entries = std::fs::read_dir(root).map_err(|e| crate::Error::io(root, &e))?;
    let mut found = Vec::new();
    for entry in entries.flatten() {
        job.check()?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        if name.starts_with('.') || is_housekeeping(&name) || paths::validate(&name).is_err() {
            continue;
        }
        let path = entry.path();
        let Ok(stat) = stat(&path) else { continue };
        if stat.is_dir() && !stat.hidden && ignore.explain(&name, true).is_none() {
            found.push((name, path, stat));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(found)
}

impl Sorta {
    /// Why rules leave a folder directly inside the sorted one where it is, apart from what is in it.
    pub(crate) fn folder_stays(&self, path: &Path, name: &str, root: &Path, config: &Config) -> Option<String> {
        let home = std::env::home_dir().and_then(|home| dunce::canonicalize(home).ok());
        if let Some(why) = special(path, home.as_deref()) {
            return Some(why.into());
        }
        if config.rules.iter().any(|rule| fills(rule, root, name)) {
            return Some(t!("rules fill it").into());
        }
        if self.has_own_rules(path) {
            return Some(t!("it has its own rules").into());
        }
        if self.is_watched(path) {
            return Some(t!("Sorta watches it").into());
        }
        let mut names = Names::default();
        for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
            names.add(&entry.file_name().to_string_lossy());
        }
        if let Some(page) = names.page_of(name) {
            return Some(t!("part of the saved page {page}", page = page));
        }
        let data = dunce::canonicalize(self.data_dir()).unwrap_or_else(|_| self.data_dir().to_owned());
        data.starts_with(path).then(|| t!("it holds Sorta's own data").into())
    }

    /// A folder as rules see it, with what is in it.
    pub(crate) fn folder_item(
        &self,
        name: &str,
        path: &Path,
        found: &platform::Stat,
        ignore: &Ignore,
        job: &Job,
    ) -> Result<FoundFile> {
        let inside = survey(path, name, Some(ignore), &HashSet::new(), job)?;
        let fingerprint =
            Fingerprint { size: inside.size, mod_time: inside.changed, sha256: inside.digest.clone(), ..found.into() };
        Ok(FoundFile { rel: name.to_owned(), path: path.to_owned(), fingerprint, folder: Some(Arc::new(inside)) })
    }
}

/// Whether a rule puts files into this folder directly inside `root`, or further inside it. Rules that are off
/// count too.
fn fills(rule: &Rule, root: &Path, name: &str) -> bool {
    let own = (!rule.trash && !rule.stay).then_some(rule.folder.as_str());
    own.into_iter().chain(rule.also.copy_to.as_deref()).filter(|folder| !folder.is_empty()).any(|folder| {
        // Written in full, it can still be in there.
        let written;
        let folder = if crate::is_elsewhere(folder) {
            let home = std::env::home_dir().and_then(|home| dunce::canonicalize(home).ok());
            let full = match (folder.strip_prefix('~'), home) {
                (Some(rest), Some(home)) => home.join(rest.trim_start_matches('/')),
                _ => PathBuf::from(folder),
            };
            let fixed: PathBuf =
                full.components().take_while(|part| !has_date(&part.as_os_str().to_string_lossy())).collect();
            let fixed = dunce::canonicalize(&fixed).unwrap_or(fixed);
            let Ok(inside) = fixed.strip_prefix(root) else { return false };
            written = inside.to_string_lossy().replace('\\', "/");
            // What is left of it can have dates too.
            let rest = folder.split('/').skip_while(|part| !has_date(part));
            let all = std::iter::once(written.as_str()).chain(rest).filter(|part| !part.is_empty());
            return all.collect::<Vec<_>>().join("/").split('/').next().is_some_and(|first| is_name(first, name));
        } else {
            paths::clean(folder)
        };
        folder.split('/').next().is_some_and(|first| is_name(first, name))
    })
}

/// Whether a path is the one that `template` means for some date.
pub(crate) fn is_dated_path(template: &str, path: &str) -> bool {
    let (mut wanted, mut parts) = (template.split('/'), path.split('/'));
    loop {
        match (wanted.next(), parts.next()) {
            (None, None) => return true,
            (Some(part), Some(name)) if is_name(part, name) => {}
            _ => return false,
        }
    }
}

fn has_date(part: &str) -> bool {
    part.contains('{')
}

/// Whether a part of a rule's folder means this folder, for some date.
fn is_name(part: &str, name: &str) -> bool {
    if !has_date(part) {
        return paths::collision_key(part) == paths::collision_key(name);
    }
    let source = regex::escape(part)
        .replace(r"\{date\}", r"\d{4}-\d\d-\d\d")
        .replace(r"\{year\}", r"\d{4}")
        .replace(r"\{month\}", r"\d\d")
        .replace(r"\{day\}", r"\d\d");
    regex::Regex::new(&format!("(?i)^{source}$")).is_ok_and(|regex| regex.is_match(name))
}

impl Draft {
    /// What the rules for folders do with the folders directly inside. A folder that goes takes its files with
    /// it, so those leave `candidates`.
    pub(crate) fn folder_candidates(
        &mut self,
        candidates: &mut Vec<Candidate>,
        request: &Request,
        sorta: &Sorta,
        job: &Job,
    ) -> Result<()> {
        if !self.config.rules.iter().any(|rule| rule.folders && !rule.off) {
            return Ok(());
        }
        let now = (sorta.clock)();
        let copies = Copies::default();
        let look = Look {
            cache: &sorta.details,
            now: &now,
            copies: &copies,
            opened: Default::default(),
            failed: Default::default(),
            unread: None,
        };
        let mut chosen: Vec<Candidate> = Vec::new();
        // Folders that a rule wants and that stay all the same, with the place of the rule.
        let mut held: Vec<(String, usize)> = Vec::new();
        let mut trashed = BTreeSet::new();
        // Folders that this plan puts something into, such as one that someone chose for a file.
        let into: HashSet<String> = candidates
            .iter()
            .filter(|item| item.kind == Kind::Move)
            .map(|item| item.destination.as_str())
            .chain(request.folders.values().map(String::as_str))
            .filter_map(|folder| folder.split('/').next())
            .map(paths::collision_key)
            .collect();
        for (name, path, found) in candidates_in(&self.root.path, &self.ignore, job)? {
            if self.config.fits_as(&name, true).next().is_none() {
                continue;
            }
            // The scan may have said something about it already, such as that it is an app.
            self.skipped.retain(|skipped| skipped.path != name);
            if let Some(reason) = sorta.folder_stays(&path, &name, &self.root.path, &self.config) {
                self.skipped.push(Skipped { path: name, reason });
                continue;
            }
            let item = sorta.folder_item(&name, &path, &found, &self.ignore, job)?;
            let Some(index) = self.config.folder_rule_for(&name, |rule| rule.holds(&item, &look)) else { continue };
            // A file rule above this one needs the text of a file in it, so it waits for that.
            if self.unread.iter().any(|(file, rule)| *rule < index && paths::inside(&name, file).is_some()) {
                held.push((name, index));
                continue;
            }
            // A folder that is left alone keeps what is in it from the rules below. So does a folder with a file
            // that a rule above leaves alone, because it can't move without it.
            if self.config.rules[index].leaves() {
                held.push((name.clone(), index));
                self.skipped.push(Skipped { path: name, reason: t!("a rule leaves it alone").into() });
                continue;
            }
            let left = self.left.iter().find(|(file, rule)| *rule < index && paths::inside(&name, file).is_some());
            if let Some((file, _)) = left {
                let reason = t!("{file} in it is left alone", file = paths::name(file));
                held.push((name.clone(), index));
                self.skipped.push(Skipped { path: name, reason });
                continue;
            }
            let reason = item.folder.as_ref().and_then(|inside| inside.stays.clone());
            let reason =
                reason.or_else(|| into.contains(&paths::collision_key(&name)).then(|| t!("files go into it").into()));
            if let Some(reason) = reason {
                held.push((name.clone(), index));
                self.skipped.push(Skipped { path: name, reason });
                continue;
            }
            let rule = &self.config.rules[index];
            let missing = || changes_tags(&item.path, &rule.also);
            let placed: std::result::Result<(String, Kind, String), String> = if rule.trash {
                Ok((
                    trash::plan_path(&name, &mut trashed),
                    Kind::Trash,
                    t!("Matches your {folder} rule", folder = tr(TRASH)),
                ))
            } else if rule.stay {
                let kind = if rule.names.changes_nothing() || rule.has_named(&name) { Kind::Tag } else { Kind::Rename };
                Ok((name.clone(), kind, t!("Matches a rule for folders").to_owned()))
            } else {
                let date = names::date_of_time(item.fingerprint.mod_time);
                let folder = if rule.has_dates() { rule.folder_on(date) } else { rule.folder.clone() };
                let folder = rule_folder(&folder)?;
                self.folder_for(sorta, &rule.folder, &folder).and_then(|place| {
                    let destination = match place.trim_end_matches('/') {
                        "" => name.clone(),
                        place => format!("{place}/{name}"),
                    };
                    if crate::is_elsewhere(&destination) && !same_disk(Path::new(&destination), found.device) {
                        return Err(t!("Sorta only moves whole folders within one disk").into());
                    }
                    Ok((destination, Kind::Move, t!("Matches your {folder} rule", folder = folder)))
                })
            };
            let (destination, mut kind, reason) = match placed {
                Ok(placed) => placed,
                Err(reason) => {
                    held.push((name.clone(), index));
                    self.skipped.push(Skipped { path: name, reason });
                    continue;
                }
            };
            if kind == Kind::Move && paths::collision_key(&destination) == paths::collision_key(&name) {
                kind = Kind::Tag;
            }
            if kind == Kind::Tag && !missing() {
                continue;
            }
            chosen.push(Candidate {
                file: item,
                destination,
                kind,
                reason,
                group_id: String::new(),
                rule: Some(index),
                with: String::new(),
                convert: None,
            });
        }

        // The higher rule wins. A file that a rule above the folder's wants, or that someone chose a folder for,
        // leaves first. The other files go with the folder, or stay with it if it can't move.
        let going = chosen.iter().filter(|item| item.kind != Kind::Tag);
        let taken: Vec<(&str, usize, bool)> = going
            .map(|item| (item.file.rel.as_str(), item.rule.unwrap_or_default(), true))
            .chain(held.iter().map(|(folder, rule)| (folder.as_str(), *rule, false)))
            .collect();
        let holder = |rel: &str| taken.iter().find(|(folder, ..)| paths::inside(folder, rel).is_some());
        let mut above = Vec::new();
        candidates.retain(|item| {
            let Some((folder, rule, moves)) = holder(&item.file.rel) else { return true };
            let first = request.folders.contains_key(&item.file.rel) || item.rule.is_some_and(|own| own < *rule);
            if first && *moves {
                above.push(((*folder).to_owned(), item.file.rel.clone()));
            }
            first
        });
        let kept: HashSet<&str> = candidates.iter().map(|item| item.file.rel.as_str()).collect();
        self.pending.retain(|rel| holder(rel).is_none());
        self.following.retain(|(file, leader)| holder(&file.rel).is_none() || kept.contains(leader.as_str()));
        above.extend(
            self.following.iter().filter_map(|(file, _)| {
                Some((holder(&file.rel).filter(|held| held.2)?.0.to_owned(), file.rel.clone()))
            }),
        );
        self.above = above;
        // And the copy to keep must not be in one that goes to the Trash.
        let thrown: Vec<&str> =
            chosen.iter().filter(|item| item.kind == Kind::Trash).map(|item| item.file.rel.as_str()).collect();
        for group in &self.groups {
            if !thrown.iter().any(|folder| paths::inside(folder, &group.keeper).is_some()) {
                continue;
            }
            let reason = t!("{file}, which has the same content, goes to the Trash", file = group.keeper);
            for item in candidates.extract_if(.., |item| item.group_id == group.id) {
                self.skipped.push(Skipped { path: item.file.rel, reason: reason.clone() });
            }
        }
        candidates.append(&mut chosen);
        Ok(())
    }
}

/// The files that leave a folder, or get a new name in it, before it moves: where they are and where they go.
pub(crate) fn leaving<'a>(operations: impl Iterator<Item = &'a Operation>, folder: &str) -> HashSet<String> {
    let inside = operations.filter(|op| !op.folder && paths::inside(folder, &op.source).is_some());
    inside.flat_map(|op| [op.source.clone(), op.destination.clone()]).collect()
}

/// The tags of these that a file or folder has.
pub(crate) fn present_tags(path: &Path, tags: &[String]) -> Vec<String> {
    if !platform::HAS_TAGS || tags.is_empty() {
        return Vec::new();
    }
    let has: Vec<String> = platform::tags(path).iter().map(|tag| platform::tag_key(tag)).collect();
    tags.iter().filter(|tag| has.contains(&platform::tag_key(tag))).cloned().collect()
}

/// Whether a rule would add or take off a tag.
pub(crate) fn changes_tags(path: &Path, also: &crate::actions::Extras) -> bool {
    !missing_tags(path, &also.tags).is_empty() || !present_tags(path, &also.untags).is_empty()
}

/// The tags that a file or folder doesn't have yet.
pub(crate) fn missing_tags(path: &Path, tags: &[String]) -> Vec<String> {
    if !platform::HAS_TAGS || tags.is_empty() {
        return Vec::new();
    }
    let has: Vec<String> = platform::tags(path).iter().map(|tag| platform::tag_key(tag)).collect();
    tags.iter().filter(|tag| !has.contains(&platform::tag_key(tag))).cloned().collect()
}

fn same_disk(destination: &Path, device: u64) -> bool {
    destination.ancestors().find_map(|folder| stat(folder).ok()).is_some_and(|found| found.device == device)
}

impl Draft {
    /// Makes the folders that files leave first ready for that. One stays if such a file turns out not to move.
    pub(crate) fn settle_folders(&mut self, operations: &mut Vec<Operation>, job: &Job) -> Result<()> {
        for (folder, file) in std::mem::take(&mut self.above) {
            if operations.iter().any(|op| op.source == file) {
                continue;
            }
            let Some(reason) = self.skipped.iter().find(|skipped| skipped.path == file).map(|s| s.reason.clone())
            else {
                continue;
            };
            let before = operations.len();
            operations.retain(|op| !(op.folder && op.source == folder));
            if operations.len() < before {
                self.skipped.push(Skipped { path: folder, reason: format!("{file}: {reason}") });
            }
        }
        // The check before the move compares the folder without them.
        for i in 0..operations.len() {
            let op = &operations[i];
            if !op.folder {
                continue;
            }
            let except = leaving(operations.iter(), &op.source);
            if except.is_empty() {
                continue;
            }
            let path = paths::on_disk(&self.root.path, &op.source);
            let inside = survey(&path, &op.source, None, &except, job)?;
            operations[i].fingerprint.sha256 = inside.digest;
        }
        Ok(())
    }
}

impl Sorta {
    /// The folders of a plan that a rule for folders further up takes first, with the place of that rule.
    pub(crate) fn folders_taken(
        &self,
        root: &Root,
        plan: &Plan,
        config: &Config,
        above: usize,
        ignore: &Ignore,
        job: &Job,
    ) -> Result<Vec<(String, usize)>> {
        let rules = config.rules.iter().take(above).cloned().collect();
        let before = Config { rules, ignore: config.ignore.clone(), warnings: Vec::new() };
        let now = (self.clock)();
        let copies = Copies::default();
        let look = Look {
            cache: &self.details,
            now: &now,
            copies: &copies,
            opened: Default::default(),
            failed: Default::default(),
            unread: None,
        };
        let mut taken = Vec::new();
        for op in plan.operations.iter().filter(|op| op.folder) {
            let path = paths::on_disk(&root.path, &op.source);
            let Ok(found) = stat(&path) else { continue };
            let item = self.folder_item(&op.source, &path, &found, ignore, job)?;
            if let Some(rule) = before.folder_rule_for(&op.source, |rule| rule.holds(&item, &look)) {
                taken.push((op.source.clone(), rule));
            }
        }
        Ok(taken)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::{Plan, Rules};

    const OLD: &str = "top_rule_wins: true\nrules:\n  - folder: Archive\n    fit: folders\n    older_than: 60 days\n";

    struct Bench {
        _temp: tempfile::TempDir,
        root: PathBuf,
        sorta: Sorta,
    }

    fn later() -> jiff::Zoned {
        jiff::Zoned::now().checked_add(jiff::Span::new().days(90)).unwrap()
    }

    impl Bench {
        /// A name that ends with `/` is an empty folder. Ninety days have passed since everything was made.
        fn new(files: &[&str]) -> Self {
            let temp = tempfile::tempdir().unwrap();
            let base = dunce::canonicalize(temp.path()).unwrap();
            let root = base.join("root");
            std::fs::create_dir(&root).unwrap();
            for file in files {
                let path = root.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                match file.ends_with('/') {
                    true => std::fs::create_dir_all(path).unwrap(),
                    false => std::fs::write(path, file).unwrap(),
                }
            }
            let mut sorta = Sorta::new(base.join("data"));
            sorta.clock = later;
            Bench { _temp: temp, root, sorta }
        }

        fn plan(&self, rules: &str) -> Plan {
            let request = Request { root: self.root.clone(), rules: Rules::Text(rules.into()), ..Request::default() };
            self.sorta.plan_sort(&request, &Job::default()).unwrap()
        }

        fn moves(&self, plan: &Plan) -> Vec<String> {
            plan.operations.iter().map(|op| format!("{} > {}", op.source, op.destination)).collect()
        }

        fn files(&self) -> BTreeSet<String> {
            fn walk(root: &Path, folder: &Path, found: &mut BTreeSet<String>) {
                for entry in std::fs::read_dir(folder).unwrap().flatten() {
                    let rel = entry.path().strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                    if entry.file_type().unwrap().is_dir() {
                        found.insert(rel + "/");
                        walk(root, &entry.path(), found);
                    } else {
                        found.insert(rel);
                    }
                }
            }
            let mut found = BTreeSet::new();
            walk(&self.root, &self.root, &mut found);
            found
        }

        fn skipped<'a>(&self, plan: &'a Plan, path: &str) -> &'a str {
            let skipped = plan.skipped.iter().find(|skipped| skipped.path == path);
            &skipped.unwrap_or_else(|| panic!("{path} isn't skipped: {:?}", plan.skipped)).reason
        }
    }

    #[test]
    fn a_folder_moves_as_one_piece_and_comes_back() {
        let t = Bench::new(&["Trip/a.jpg", "Trip/deep/b.jpg", "Trip/.hidden", "Trip/empty/", "loose.txt", "v1.2/x"]);
        let before = t.files();
        let plan = t.plan(OLD);
        assert_eq!(t.moves(&plan), ["Trip > Archive/Trip", "v1.2 > Archive/v1.2"]);
        assert!(plan.operations.iter().all(|op| op.folder));
        assert_eq!(plan.summary, "Move 2 folders");
        let record = t.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert_eq!(record.summary(), "Moved 2 folders");
        assert!(t.root.join("Archive/Trip/deep/b.jpg").is_file() && t.root.join("Archive/Trip/empty").is_dir());
        assert!(t.root.join("loose.txt").is_file() && !t.root.join("Trip").exists());
        // What rules fill stays where it is, however old.
        let again = t.plan(OLD);
        assert!(again.operations.is_empty(), "{:?}", t.moves(&again));
        assert_eq!(t.skipped(&again, "Archive"), "rules fill it");
        let undo = t.sorta.undo_plan(&record.id).unwrap();
        t.sorta.apply(&undo, None, &Job::default()).unwrap();
        assert_eq!(t.files(), before);
    }

    #[test]
    fn a_folder_goes_to_the_trash_and_comes_back() {
        let t = Bench::new(&["Old/a.txt", "Old/b/c.txt"]);
        let before = t.files();
        let plan = t.plan("rules:\n  - trash: true\n    fit: folders\n    older_than: 60 days\n");
        let record = t.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert!(!t.root.join("Old").exists());
        let undo = t.sorta.undo_plan(&record.id).unwrap();
        assert!(undo.skipped.is_empty(), "{:?}", undo.skipped);
        t.sorta.apply(&undo, None, &Job::default()).unwrap();
        assert_eq!(t.files(), before);
    }

    #[test]
    fn what_must_stay_stays() {
        let t = Bench::new(&[
            "repo/.git/HEAD",
            "holds/inner/repo/.git/HEAD",
            "site/package.json",
            "program/tool.exe",
            "program/a.dll",
            "bundle/My.app/Contents/x",
            "Photos.photoslibrary/x",
            "downloading/film.mkv.crdownload",
            "aria/film.iso",
            "aria/film.iso.aria2",
            "open/~$report.docx",
            "kept/disk.iso",
            "kept/note.txt",
            "rules/.sorta/config",
            "page_files/x.png",
            "page.html",
            "node_modules/x",
            ".secret/x",
            "Sorted/x",
            "Bills/2026/x",
            "plain/x.txt",
        ]);
        let rules = format!(
            "{OLD}  - folder: Sorted\n    keywords: [.png]\n  - folder: Bills/{{year}}\n    keywords: [invoice]\nignore:\n  - '*.iso'\n"
        );
        let plan = t.plan(&rules);
        let folders: Vec<_> = plan.operations.iter().filter(|op| op.folder).map(|op| op.source.as_str()).collect();
        assert_eq!(folders, ["plain"], "{:?}", plan.skipped);
        for (folder, reason) in [
            ("repo", "it is a project"),
            ("holds", "holds/inner/repo is a project"),
            ("site", "it is a project"),
            ("program", "it is a program's own folder"),
            ("bundle", "bundle/My.app is an app or a library"),
            ("Photos.photoslibrary", "it is an app or a library"),
            ("downloading", "downloading/film.mkv.crdownload is still downloading"),
            ("open", "a document in it is open"),
            ("kept", "you told Sorta to never touch kept/disk.iso"),
            ("rules", "it has its own rules"),
            ("page_files", "part of the saved page page.html"),
            ("Sorted", "rules fill it"),
            ("Bills", "rules fill it"),
        ] {
            assert_eq!(t.skipped(&plan, folder), reason);
        }
        // Either of the two can be the reason.
        assert!(t.skipped(&plan, "aria").ends_with("is still downloading"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_folder_is_not_followed() {
        let t = Bench::new(&["real/x", "outside/keep.txt"]);
        std::os::unix::fs::symlink(t.root.join("outside"), t.root.join("link")).unwrap();
        std::os::unix::fs::symlink(t.root.join("outside"), t.root.join("real/inner")).unwrap();
        let plan = t.plan("rules:\n  - trash: true\n    fit: folders\n    keywords: [link, real]\n");
        assert_eq!(t.moves(&plan), ["real > Trash/real"]);
        t.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert!(t.root.join("outside/keep.txt").is_file());
    }

    #[test]
    fn a_folder_that_changed_after_the_preview_stays() {
        for change in ["Old/new.txt", "Old/deep/new.txt", "Old/.git/HEAD"] {
            let t = Bench::new(&["Old/deep/a.txt"]);
            let plan = t.plan(OLD);
            assert_eq!(plan.operations.len(), 1);
            let path = t.root.join(change);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "new").unwrap();
            let record = t.sorta.apply(&plan, None, &Job::default()).unwrap();
            assert!(record.operations.is_empty() && t.root.join("Old/deep/a.txt").is_file(), "{change}");
            assert_eq!(record.skipped[0].reason, "something in it changed after the preview");
        }
    }

    #[test]
    fn something_recent_inside_keeps_a_folder() {
        let t = Bench::new(&["Old/a.txt", "Busy/deep/a.txt"]);
        let file = std::fs::File::options().write(true).open(t.root.join("Busy/deep/a.txt")).unwrap();
        // As if it was written a moment before the clock of the test.
        let soon = std::time::SystemTime::now() + std::time::Duration::from_secs(89 * 24 * 3600);
        file.set_modified(soon).unwrap();
        assert_eq!(t.moves(&t.plan(OLD)), ["Old > Archive/Old"]);
    }

    #[test]
    fn a_folder_takes_its_files_along_and_never_merges() {
        let t = Bench::new(&["Old/invoice.pdf", "Old/x", "invoice.pdf", "Archive/Old/y"]);
        let rules = format!("{OLD}  - folder: Bills\n    keywords: [invoice]\n    subfolders: true\n");
        let plan = t.plan(&rules);
        assert_eq!(t.moves(&plan), ["Old > Archive/Old 2", "invoice.pdf > Bills/invoice.pdf"]);
    }

    #[test]
    fn the_copy_to_keep_is_not_thrown_away_with_its_folder() {
        let t = Bench::new(&["Old/a.txt", "b.txt"]);
        std::fs::write(t.root.join("b.txt"), "Old/a.txt").unwrap();
        let rules = "rules:\n  - trash: true\n    fit: folders\n    keywords: [Old]\n  - trash: true\n    extra_copy: true\n    subfolders: true\n";
        let plan = t.plan(rules);
        let thrown: Vec<_> = plan.operations.iter().map(|op| op.source.as_str()).collect();
        assert_eq!(thrown, ["Old"], "{:?}", plan.skipped);
    }

    #[test]
    fn what_a_folder_holds_and_how_big_it_is() {
        let t = Bench::new(&["photos/a.jpg", "photos/b/c.heic", "photos/d.txt", "mixed/a.jpg", "mixed/b.txt", "none/"]);
        let plan = t.plan("rules:\n  - folder: Albums\n    fit: folders\n    mostly: [images]\n");
        assert_eq!(t.moves(&plan), ["photos > Albums/photos"]);
        let plan = t.plan("rules:\n  - folder: Big\n    fit: folders\n    larger_than: 30 bytes\n");
        assert_eq!(t.moves(&plan), ["photos > Big/photos"]);
    }

    #[test]
    fn folders_get_new_names() {
        let t = Bench::new(&["old notes v1.2/x", "other/x"]);
        let plan = t.plan("rules:\n  - stay: true\n    fit: folders\n    keywords: [notes]\n    case: snake\n");
        assert_eq!(plan.operations.len(), 1, "{:?}", t.moves(&plan));
        assert!(plan.operations[0].destination.starts_with("old_notes"), "{:?}", t.moves(&plan));
        t.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert!(
            t.plan("rules:\n  - stay: true\n    fit: folders\n    keywords: [notes]\n    case: snake\n")
                .operations
                .is_empty()
        );
    }

    #[test]
    fn file_rules_never_move_folders() {
        let t = Bench::new(&["Old/x", "a.txt"]);
        let plan = t.plan("rules:\n  - folder: All\n    catch_all: true\n");
        assert_eq!(t.moves(&plan), ["a.txt > All/a.txt"]);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn tags_are_added_and_taken_off() {
        use crate::platform::{change_tags, tags};
        let t = Bench::new(&["a.txt", "b.txt", "Old/x"]);
        if change_tags(&t.root.join("b.txt"), &["Keep".into(), "Work".into()], true).is_err() {
            return;
        }
        let rules = "rules:\n  - stay: true\n    keywords: [.txt]\n    add_tag: [Work, Red]\n  - folder: Archive\n    fit: folders\n    keywords: [Old]\n    add_tag: [Done]\n";
        let plan = t.plan(rules);
        assert_eq!(t.moves(&plan), ["Old > Archive/Old", "a.txt > a.txt", "b.txt > b.txt"]);
        let record = t.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert_eq!(tags(&t.root.join("a.txt")), ["Work", "Red"]);
        assert_eq!(tags(&t.root.join("b.txt")), ["Keep", "Work", "Red"]);
        assert_eq!(tags(&t.root.join("Archive/Old")), ["Done"]);
        assert!(t.plan(rules).operations.is_empty());
        let undo = t.sorta.undo_plan(&record.id).unwrap();
        assert!(undo.skipped.is_empty(), "{:?}", undo.skipped);
        t.sorta.apply(&undo, None, &Job::default()).unwrap();
        assert!(tags(&t.root.join("a.txt")).is_empty() && tags(&t.root.join("Old")).is_empty());
        // Tags that were there before stay.
        assert_eq!(tags(&t.root.join("b.txt")), ["Keep", "Work"]);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn rules_ask_about_tags() {
        use crate::platform::change_tags;
        let t = Bench::new(&["a.txt", "b.txt"]);
        if change_tags(&t.root.join("b.txt"), &["Keep".into()], true).is_err() {
            return;
        }
        let has = t.plan("rules:\n  - folder: Kept\n    fit: tags\n    tag: [keep]\n");
        assert_eq!(t.moves(&has), ["b.txt > Kept/b.txt"]);
        let lacks = t.plan("rules:\n  - folder: Rest\n    fit: tags\n    tag: [not(Keep)]\n");
        assert_eq!(t.moves(&lacks), ["a.txt > Rest/a.txt"]);
    }

    #[test]
    fn rules_are_written_so_that_older_versions_skip_them() {
        let text = "top_rule_wins: true\n\nrules:\n  - folder: Archive\n    catch_all: true\n    fit: folders tags\n    mostly: [images]\n    tag: [Keep, not(Red)]\n    add_tag: [Done]\n";
        let config = Config::parse(text).unwrap();
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
        assert!(config.rules[0].folders && config.rules[0].also.tags == ["Done"]);
        assert_eq!(Config::parse(&config.to_yaml()).unwrap().to_yaml(), config.to_yaml());
        assert!(config.to_yaml().contains("fit: folders tags\n") && config.to_yaml().contains("mostly: [images]\n"));
        // A rule that asks folders what only files can answer is left out.
        let wrong = Config::parse("rules:\n  - trash: true\n    fit: folders\n    text: [x]\n").unwrap();
        assert!(wrong.rules.is_empty() && !wrong.warnings.is_empty());
    }

    #[test]
    fn folders_are_picked_by_what_is_in_them() {
        let t = Bench::new(&[
            "design/art/poster.psd",
            "design/notes.txt",
            "bills/Invoice March.pdf",
            "hidden/.keep",
            "empty/inner/",
            "empty/.DS_Store",
        ]);
        let moved = |condition: &str| {
            let plan = t.plan(&format!("rules:\n  - folder: Out\n    fit: folders\n    {condition}\n"));
            t.moves(&plan)
        };
        assert_eq!(moved("has_type: [.psd]"), ["design > Out/design"]);
        // Not design, which has notes beside the poster, and not the folders without a file to show.
        assert_eq!(moved("only_has: [.pdf]"), ["bills > Out/bills"]);
        assert_eq!(moved("only_has: [.psd]"), Vec::<String>::new());
        assert_eq!(moved("has_name: [invoice]"), ["bills > Out/bills"]);
        let without = moved("has_no_type: [.psd, .pdf]");
        assert_eq!(without, ["empty > Out/empty", "hidden > Out/hidden"]);
        // A folder with only a hidden file isn't empty: trashing it would lose that file.
        assert_eq!(moved("empty: true"), ["empty > Out/empty"]);
    }

    /// A file rule above a folder rule, one below it, and the folder rule between them.
    const ORDER: &str = "top_rule_wins: true\nrules:\n  - {folder: Papers, keywords: [.pdf], subfolders: true}\n  \
                         - {folder: Archive, keywords: [Trip], fit: folders}\n  \
                         - {folder: Images, keywords: [.jpg], subfolders: true}\n";

    #[test]
    fn the_higher_rule_wins_between_folders_and_files() {
        let t = Bench::new(&["Trip/ticket.pdf", "Trip/beach.jpg", "Trip/deep/map.pdf"]);
        let before = t.files();
        let plan = t.plan(ORDER);
        let mut moves = t.moves(&plan);
        moves.sort();
        assert_eq!(
            moves,
            ["Trip > Archive/Trip", "Trip/deep/map.pdf > Papers/map.pdf", "Trip/ticket.pdf > Papers/ticket.pdf"]
        );
        let record = t.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert_eq!(record.operations.len(), 3, "{:?}", record.skipped);
        assert!(t.root.join("Papers/ticket.pdf").is_file() && t.root.join("Archive/Trip/beach.jpg").is_file());
        assert!(!t.root.join("Trip").exists() && !t.root.join("Archive/Trip/ticket.pdf").exists());
        let undo = t.sorta.undo_plan(&record.id).unwrap();
        assert_eq!(undo.operations.len(), 3, "{:?}", undo.skipped);
        t.sorta.apply(&undo, None, &Job::default()).unwrap();
        assert_eq!(t.files(), before);
    }

    #[test]
    fn a_folder_that_cant_move_keeps_lower_rules_off_its_files() {
        let t = Bench::new(&["Trip/ticket.pdf", "Trip/beach.jpg", "Trip/film.mkv.part", "loose.jpg"]);
        let plan = t.plan(ORDER);
        let mut moves = t.moves(&plan);
        moves.sort();
        assert_eq!(moves, ["Trip/ticket.pdf > Papers/ticket.pdf", "loose.jpg > Images/loose.jpg"]);
        assert_eq!(t.skipped(&plan, "Trip"), "Trip/film.mkv.part is still downloading");
    }

    #[test]
    fn a_folder_stays_if_a_file_above_it_does_not_leave() {
        let t = Bench::new(&["Trip/ticket.pdf", "Trip/beach.jpg"]);
        let plan = t.plan(ORDER);
        std::fs::write(t.root.join("Trip/ticket.pdf"), "changed since").unwrap();
        let record = t.sorta.apply(&plan, None, &Job::default()).unwrap_or_else(|e| panic!("{e}"));
        assert!(record.operations.is_empty(), "{:?}", record.operations);
        assert!(t.root.join("Trip/beach.jpg").is_file() && t.root.join("Trip/ticket.pdf").is_file());
        // A file that someone unticked stays too, and the folder with it.
        let plan = t.plan(ORDER);
        let folder = plan.operations.iter().filter(|op| op.folder).map(|op| op.id.clone()).collect();
        let record = t.sorta.apply(&plan, Some(&folder), &Job::default()).unwrap();
        assert!(record.operations.is_empty() && t.root.join("Trip/ticket.pdf").is_file());
    }

    #[test]
    fn a_folder_stays_if_the_rule_above_it_cannot_run_at_all() {
        // A file is where the higher rule's folder should be.
        let t = Bench::new(&["Trip/ticket.pdf", "Trip/beach.jpg", "Papers"]);
        let plan = t.plan(ORDER);
        assert_eq!(t.moves(&plan), Vec::<String>::new());
        assert!(t.skipped(&plan, "Trip").starts_with("Trip/ticket.pdf: "));
    }

    #[test]
    fn a_folder_rule_that_is_off_holds_nothing_back() {
        let t = Bench::new(&["Trip/beach.jpg"]);
        let off = ORDER.replace("fit: folders}", "fit: folders, priority: -1}");
        assert_eq!(t.moves(&t.plan(&off)), ["Trip/beach.jpg > Images/beach.jpg"]);
    }

    #[test]
    fn a_folder_goes_to_the_trash_after_a_file_left_it() {
        let t = Bench::new(&["Trip/ticket.pdf", "Trip/beach.jpg"]);
        let before = t.files();
        let plan = t.plan(&ORDER.replace("folder: Archive", "trash: true"));
        assert_eq!(plan.operations.len(), 2, "{:?}", plan.skipped);
        let record = t.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert!(record.skipped.is_empty(), "{:?}", record.skipped);
        assert!(!t.root.join("Trip").exists() && t.root.join("Papers/ticket.pdf").is_file());
        let undo = t.sorta.undo_plan(&record.id).unwrap();
        t.sorta.apply(&undo, None, &Job::default()).unwrap();
        assert_eq!(t.files(), before);
    }

    #[test]
    fn files_renamed_or_trashed_first_come_back_with_their_folder() {
        let rules = "top_rule_wins: true\nrules:\n  - {trash: true, keywords: [junk], subfolders: true}\n  \
                     - {stay: true, keywords: [notes], case: snake, subfolders: true}\n  \
                     - {folder: Archive, keywords: [Old], fit: folders}\n";
        let t = Bench::new(&["Old/junk.tmp2", "Old/My Notes.txt", "Old/kept.txt"]);
        let before = t.files();
        let plan = t.plan(rules);
        let record = t.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert_eq!(record.operations.len(), 3, "{:?} {:?}", record.operations, record.skipped);
        assert!(t.root.join("Archive/Old/my_notes.txt").is_file() && !t.root.join("Archive/Old/junk.tmp2").exists());
        let undo = t.sorta.undo_plan(&record.id).unwrap();
        t.sorta.apply(&undo, None, &Job::default()).unwrap();
        assert_eq!(t.files(), before);
    }

    #[test]
    fn a_file_renamed_in_a_folder_that_went_to_the_trash_gets_its_name_back() {
        let t = Bench::new(&["Old/My Notes.txt", "Old/kept.txt"]);
        let before = t.files();
        let plan = t.plan(
            "top_rule_wins: true\nrules:\n  - {stay: true, keywords: [notes], case: snake, subfolders: true}\n  \
             - {trash: true, keywords: [Old], fit: folders}\n",
        );
        let record = t.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert_eq!(record.operations.len(), 2, "{:?}", record.skipped);
        let undo = t.sorta.undo_plan(&record.id).unwrap();
        assert!(undo.skipped.is_empty(), "{:?}", undo.skipped);
        t.sorta.apply(&undo, None, &Job::default()).unwrap();
        assert_eq!(t.files(), before);
    }
}
