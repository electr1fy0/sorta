//! Turns a preview into the lines of a list.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use sorta_core::{FolderCopy, Kind, Mode, Operation, Past, Place, Plan, Record};

/// Such as "Downloads, Desktop and 2 more".
pub fn folders(paths: &[PathBuf]) -> String {
    let name = |path: &PathBuf| file_name(&path.to_string_lossy()).to_owned();
    match paths {
        [] => String::new(),
        [one] => name(one),
        [one, two] => format!("{} and {}", name(one), name(two)),
        [one, two, others @ ..] => format!("{}, {} and {} more", name(one), name(two), others.len()),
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

pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 || value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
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
    let relation = if copy.differ.is_empty() { "is the same as" } else { "is a copy of" };
    format!("{} {relation} {}", sorta_core::shown(&copy.folder), sorta_core::shown(&copy.original))
}

/// How many of its files go, and how many stay as they are different.
pub fn copied_folder_detail(copy: &FolderCopy, going: usize) -> String {
    match copy.differ.len() {
        0 => files(going),
        1 => format!("{}, 1 different file stays", files(going)),
        differ => format!("{}, {differ} different files stay", files(going)),
    }
}

fn hint<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.take(6).map(file_name).collect::<Vec<_>>().join(", ")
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
                Kind::Trash => (2, ""),
                Kind::Dedupe => continue,
                Kind::Tag => (3, ""),
            };
            groups.entry(group).or_default().push(i);
        }
        for ((kind, folder), operations) in groups {
            let (key, title, icon) = match (kind, folder) {
                (0, "") => (folder_key(folder), "This folder".to_owned(), GroupIcon::Folder),
                (0, folder) => (folder_key(folder), sorta_core::shown(folder), GroupIcon::Folder),
                (2, _) => ("trash:".to_owned(), "Trash".to_owned(), GroupIcon::Trash),
                (3, _) => {
                    let mut tags: Vec<&str> = operations
                        .iter()
                        .flat_map(|i| plan.operations[*i].tags.iter().chain(&plan.operations[*i].untag))
                        .map(String::as_str)
                        .collect();
                    tags.sort_unstable();
                    tags.dedup();
                    ("tagged:".to_owned(), format!("Tag {}", tags.join(", ")), GroupIcon::Rename)
                }
                _ => ("renamed:".to_owned(), "New names".to_owned(), GroupIcon::Rename),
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
            detail: format!("{} copies, {} each", group.members.len(), size(group.size)),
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
        rows.push(stays("pending", "Not read yet", plan.pending.iter().map(String::as_str).collect()));
        if toggled.contains("pending") {
            rows.extend((0..plan.pending.len()).map(Row::Pending));
        }
    }
    if !plan.unmatched.is_empty() {
        let renaming = plan.mode == Mode::Rename;
        let (key, title) = if renaming { ("unchanged", "Won't change") } else { ("unmatched", "No rule yet") };
        rows.push(stays(key, title, plan.unmatched.iter().map(String::as_str).collect()));
        if toggled.contains(key) {
            rows.extend((0..plan.unmatched.len()).map(Row::Unmatched));
        }
    }
    if !plan.skipped.is_empty() {
        rows.push(stays("skipped", "Left alone", plan.skipped.iter().map(|s| s.path.as_str()).collect()));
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
        Place::MovedOn => (new, Some("Moved again later".to_owned())),
        Place::PutBack if now.is_old_news => (new, Some("Moved again later".to_owned())),
        Place::PutBack => (old, Some(format!("Put back in {}", now_in.unwrap_or_else(|| folder(&op.source))))),
        Place::Moved => match (found, now_in) {
            (Some((name, _)), Some(folder)) => (name, Some(format!("You moved this to {folder}"))),
            _ => (new, Some("You moved or deleted this".to_owned())),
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
