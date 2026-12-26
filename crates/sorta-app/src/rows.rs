//! Turns a preview into the lines of a list.

use sorta_core::i18n::{Lang, language};
use sorta_core::{t, tn};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use sorta_core::{FolderCopy, Kind, Mode, Operation, Past, Place, Plan, Record};
use unicode_segmentation::UnicodeSegmentation;

/// Such as "Downloads, Desktop and 2 more".
pub fn folders(paths: &[PathBuf]) -> String {
    let name = |path: &PathBuf| file_name(&path.to_string_lossy()).to_owned();
    match paths {
        [] => String::new(),
        [one] => name(one),
        [one, two] => t!("{first} and {second}", first = name(one), second = name(two)),
        [one, two, others @ ..] => {
            t!("{first}, {second} and {n} more", first = name(one), second = name(two), n = others.len())
        }
    }
}

/// One line. Indexes point into the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Group {
        key: String,
        title: String,
        detail: String,
        /// The changes in this group. Empty for files that stay.
        operations: Vec<usize>,
        /// A few names, shown while the group is closed.
        hint: String,
        icon: GroupIcon,
    },
    Change(usize),
    /// A file in a set of identical ones: the group's index and the file's.
    Copy(usize, usize),
    Unmatched(usize),
    Skipped(usize),
    /// A file that wasn't read yet, so there is no telling where it goes.
    Pending(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupIcon {
    Folder,
    Copies,
    /// A folder that is a copy of another.
    CopiedFolder,
    Rename,
    Trash,
    Stays,
}

impl Row {
    /// A name that stays the same while the list changes around it.
    pub fn key(&self, plan: &Plan) -> String {
        match self {
            Row::Group { key, .. } => key.clone(),
            Row::Change(i) => format!("file:{}", plan.operations[*i].source),
            Row::Copy(group, i) => format!("copy:{}", plan.duplicate_groups[*group].members[*i]),
            Row::Unmatched(i) => format!("unmatched:{}", plan.unmatched[*i]),
            Row::Skipped(i) => format!("skipped:{}", plan.skipped[*i].path),
            Row::Pending(i) => format!("pending:{}", plan.pending[*i]),
        }
    }

    /// The file it is about, if it is about one.
    pub fn file<'a>(&self, plan: &'a Plan) -> Option<&'a str> {
        match self {
            Row::Group { .. } => None,
            Row::Change(i) => Some(&plan.operations[*i].source),
            Row::Copy(group, i) => Some(&plan.duplicate_groups[*group].members[*i]),
            Row::Unmatched(i) => Some(&plan.unmatched[*i]),
            Row::Skipped(i) => Some(&plan.skipped[*i].path),
            Row::Pending(i) => Some(&plan.pending[*i]),
        }
    }
}

/// The last part of a path, also of one with the backslashes that Windows uses.
pub fn file_name(path: &str) -> &str {
    path.rsplit(std::path::is_separator).next().unwrap_or(path)
}

pub fn files(count: usize) -> String {
    sorta_core::count_files(count)
}

pub use sorta_core::count_items;

/// How many files and folders these changes are about.
pub fn items<'a>(operations: impl Iterator<Item = &'a Operation>) -> String {
    let (folders, files): (Vec<_>, Vec<_>) = operations.partition(|op| op.folder);
    count_items(files.len(), folders.len())
}

/// A number with a point, as the language writes it.
fn decimal(number: String) -> String {
    match language() {
        Lang::Spanish | Lang::German | Lang::French | Lang::Portuguese => number.replace('.', ","),
        _ => number,
    }
}

pub fn size(bytes: u64) -> String {
    let units: [&str; 5] = [t!("bytes"), "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < units.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 || value >= 100.0 {
        format!("{value:.0} {}", units[unit])
    } else {
        format!("{} {}", decimal(format!("{value:.1}")), units[unit])
    }
}

/// The folder that a change moves its file to. Empty for the one that is on screen.
pub fn target(op: &Operation) -> Option<&str> {
    (op.kind == Kind::Move).then(|| op.destination.rsplit_once('/').map_or("", |(folder, _)| folder))
}

/// The folder that every file of a group goes to.
pub fn group_target<'a>(plan: &'a Plan, operations: &[usize]) -> Option<&'a str> {
    operations.first().and_then(|i| target(&plan.operations[*i]))
}

/// The key of the group with the files that go to a folder.
pub fn folder_key(folder: &str) -> String {
    if folder.is_empty() { "top:".to_owned() } else { format!("to:{folder}") }
}

pub fn copied_folder_title(copy: &FolderCopy) -> String {
    let (folder, original) = (sorta_core::shown(&copy.folder), sorta_core::shown(&copy.original));
    if copy.differ.is_empty() {
        t!("{folder} is the same as {original}", folder = folder, original = original)
    } else {
        t!("{folder} is a copy of {original}", folder = folder, original = original)
    }
}

/// How many of its files go, and how many stay as they are different.
pub fn copied_folder_detail(copy: &FolderCopy, going: usize) -> String {
    match copy.differ.len() {
        0 => files(going),
        differ => {
            tn!(differ, "{files}, 1 different file stays", "{files}, {n} different files stay", files = files(going))
        }
    }
}

fn hint<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.take(6).map(|path| shortened(file_name(path))).collect::<Vec<_>>().join(", ")
}

/// A long name loses its middle, so that one doesn't take the whole line: where it starts and how it ends stay.
fn shortened(name: &str) -> Cow<'_, str> {
    const LONGEST: usize = 36;
    const START: usize = 19;
    const END: usize = 12;
    // Characters as people see them: an accent on a Mac can be two, which stay together.
    let letters: Vec<usize> = name.grapheme_indices(true).map(|(at, _)| at).collect();
    if letters.len() <= LONGEST {
        return name.into();
    }
    let start = name[..letters[START]].trim_end();
    let end = name[letters[letters.len() - END]..].trim_start();
    format!("{start}…{end}").into()
}

/// The lines to show. `toggled` holds the groups that were opened, or closed if they start open.
pub fn rows(plan: &Plan, toggled: &HashSet<String>) -> Vec<Row> {
    let mut rows = Vec::new();
    // The extra copies in a copied folder are one line, as long as they are being removed.
    let in_folder: HashMap<&str, usize> = plan
        .folder_copies
        .iter()
        .enumerate()
        .flat_map(|(i, copy)| copy.files.iter().map(move |file| (file.as_str(), i)))
        .collect();
    let mut folded = vec![Vec::new(); plan.folder_copies.len()];
    for (i, op) in plan.operations.iter().enumerate() {
        if let Some(copy) = in_folder.get(op.source.as_str()).filter(|_| matches!(op.kind, Kind::Dedupe | Kind::Trash))
        {
            folded[*copy].push(i);
        }
    }
    let gone: HashSet<usize> = folded.iter().flatten().copied().collect();
    for (copy, operations) in plan.folder_copies.iter().zip(folded).filter(|(_, ops)| !ops.is_empty()) {
        let key = format!("folder-copy:{}", copy.folder);
        let open = toggled.contains(&key);
        rows.push(Row::Group {
            key,
            title: copied_folder_title(copy),
            icon: GroupIcon::CopiedFolder,
            detail: copied_folder_detail(copy, operations.len()),
            hint: String::new(),
            operations: operations.clone(),
        });
        if open {
            rows.extend(operations.into_iter().map(Row::Change));
        }
    }
    let is_copy = |op: &Operation| plan.mode == Mode::Duplicates && op.is_extra_copy();
    if plan.mode == Mode::Rename {
        rows.extend((0..plan.operations.len()).map(Row::Change));
    } else {
        let mut groups: BTreeMap<(u8, &str), Vec<usize>> = BTreeMap::new();
        for (i, op) in plan.operations.iter().enumerate() {
            let group = match op.kind {
                _ if is_copy(op) || gone.contains(&i) => continue,
                Kind::Move => (0, target(op).unwrap_or_default()),
                Kind::Rename => (1, ""),
                Kind::Trash => (2, op.zip.as_str()),
                Kind::Dedupe => continue,
                Kind::Tag => (3, ""),
            };
            groups.entry(group).or_default().push(i);
        }
        for ((kind, folder), operations) in groups {
            let (key, title, icon) = match (kind, folder) {
                (0, "") => (folder_key(folder), t!("This folder").to_owned(), GroupIcon::Folder),
                (0, folder) => (folder_key(folder), sorta_core::shown(folder), GroupIcon::Folder),
                (2, "") => ("trash:".to_owned(), t!("Trash").to_owned(), GroupIcon::Trash),
                (2, zip) => (format!("zip:{zip}"), sorta_core::shown(zip), GroupIcon::Folder),
                (3, _) => {
                    let mut tags: Vec<&str> = operations
                        .iter()
                        .flat_map(|i| plan.operations[*i].tags.iter().chain(&plan.operations[*i].untag))
                        .map(String::as_str)
                        .collect();
                    tags.sort_unstable();
                    tags.dedup();
                    ("tagged:".to_owned(), t!("Tag {tags}", tags = tags.join(", ")), GroupIcon::Rename)
                }
                _ => ("renamed:".to_owned(), t!("New names").to_owned(), GroupIcon::Rename),
            };
            let open = toggled.contains(&key);
            rows.push(Row::Group {
                key,
                title,
                icon,
                detail: items(operations.iter().map(|i| &plan.operations[*i])),
                hint: hint(operations.iter().map(|i| plan.operations[*i].source.as_str())),
                operations: operations.clone(),
            });
            if open {
                rows.extend(operations.into_iter().map(Row::Change));
            }
        }
    }

    let mut copies: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, op) in plan.operations.iter().enumerate().filter(|(i, op)| is_copy(op) && !gone.contains(i)) {
        copies.entry(&op.group_id).or_default().push(i);
    }
    for (g, group) in plan.duplicate_groups.iter().enumerate() {
        let Some(operations) = copies.remove(group.id.as_str()) else { continue };
        let key = format!("same:{}", group.id);
        let open = !toggled.contains(&key);
        rows.push(Row::Group {
            key,
            title: file_name(&group.keeper).to_owned(),
            detail: t!("{n} copies, {size} each", n = group.members.len(), size = size(group.size)),
            operations,
            hint: String::new(),
            icon: GroupIcon::Copies,
        });
        if open {
            rows.extend((0..group.members.len()).map(|i| Row::Copy(g, i)));
        }
    }

    let stays = |key: &str, title: &str, names: Vec<&str>| Row::Group {
        key: key.to_owned(),
        title: title.to_owned(),
        detail: files(names.len()),
        operations: Vec::new(),
        hint: hint(names.into_iter()),
        icon: GroupIcon::Stays,
    };
    if !plan.pending.is_empty() {
        rows.push(stays("pending", t!("Not read yet"), plan.pending.iter().map(String::as_str).collect()));
        if toggled.contains("pending") {
            rows.extend((0..plan.pending.len()).map(Row::Pending));
        }
    }
    if !plan.unmatched.is_empty() {
        let renaming = plan.mode == Mode::Rename;
        let (key, title) = if renaming { ("unchanged", t!("Won't change")) } else { ("unmatched", t!("No rule yet")) };
        rows.push(stays(key, title, plan.unmatched.iter().map(String::as_str).collect()));
        if toggled.contains(key) {
            rows.extend((0..plan.unmatched.len()).map(Row::Unmatched));
        }
    }
    if !plan.skipped.is_empty() {
        rows.push(stays("skipped", t!("Left alone"), plan.skipped.iter().map(|s| s.path.as_str()).collect()));
        if toggled.contains("skipped") {
            rows.extend((0..plan.skipped.len()).map(Row::Skipped));
        }
    }
    rows
}

/// What a change does, without repeating what its group already says.
pub fn describe(op: &Operation) -> String {
    let (old, new) = (file_name(&op.source), file_name(&op.destination));
    if old == new { op.source.clone() } else { format!("{} → {new}", op.source) }
}

/// The same without the folder, which a line of the list shows apart.
pub fn names(op: &Operation) -> String {
    let (old, new) = (file_name(&op.source), file_name(&op.destination));
    if old == new { old.to_owned() } else { format!("{old} → {new}") }
}

/// The name of a file that Sorta moved, and what became of it if it isn't there any more. `folder` names the
/// folder of a path.
pub fn whereabouts(past: &Past, file: usize, folder: impl Fn(&str) -> String) -> (&str, Option<String>) {
    let (record, op, now) = (&past.record, &past.record.operations[file], &past.files[file]);
    let (old, new) = (file_name(&op.source), file_name(&op.destination));
    let found = now.path.as_ref().and_then(|path| Some((path.file_name()?.to_str()?, path)));
    let now_in = found.and_then(|(_, path)| {
        let rel = path.strip_prefix(Path::new(&record.root)).ok()?;
        Some(folder(&rel.to_string_lossy().replace('\\', "/")))
    });
    match now.place {
        Place::MovedOn => (new, Some(t!("Moved again later").to_owned())),
        Place::PutBack if now.is_old_news => (new, Some(t!("Moved again later").to_owned())),
        Place::PutBack => {
            (old, Some(t!("Put back in {folder}", folder = now_in.unwrap_or_else(|| folder(&op.source)))))
        }
        Place::Moved => match (found, now_in) {
            (Some((name, _)), Some(folder)) => (name, Some(t!("You moved this to {folder}", folder = folder))),
            _ => (new, Some(tn!(1, "You moved or deleted this", "You moved or deleted these"))),
        },
        Place::Here | Place::Unknown => (new, None),
    }
}

/// The folder of a file in a change, as people know it. Of a folder elsewhere, only the name.
pub fn folder_of(record: &Record, rel: &str) -> String {
    // A full path is never inside the folder of a change.
    let inside = record.inside(rel).filter(|rel| !sorta_core::is_elsewhere(rel));
    match (inside, rel.rsplit_once('/')) {
        (Some(rel), _) => rel.rsplit_once('/').map_or(file_name(&record.folder()), |(folder, _)| folder).to_owned(),
        (None, Some((folder, _))) => file_name(folder).to_owned(),
        (None, None) => file_name(&record.root).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_long_names_lose_their_middle() {
        let skiff = "1675989430402Skiff20desktop4fbf04ec3c1e4fc8a4e94c2f07c735bbpng.png";
        assert_eq!(hint([skiff, "in/a.zip"].into_iter()), "1675989430402Skiff2…735bbpng.png, a.zip");
        let kept = "Network And Information Security.zip";
        assert_eq!(shortened(kept), kept);
        // An accent written as its own character stays with its letter.
        let accents = "e\u{301}".repeat(40);
        assert_eq!(shortened(&accents), format!("{}…{}", "e\u{301}".repeat(19), "e\u{301}".repeat(12)));
    }
}
