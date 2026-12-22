//! Turns a preview into the lines of a list.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use sorta_core::{Kind, Mode, Operation, Plan};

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupIcon {
    Folder,
    Copies,
    Rename,
    Trash,
    Stays,
}

impl Row {
    /// A name that stays the same while the list changes around it.
    pub fn key(&self, plan: &Plan) -> String {
        match self {
            Row::Group { key, .. } => key.clone(),
            Row::Change(i) => plan.operations[*i].id.clone(),
            Row::Copy(group, i) => format!("copy:{}", plan.duplicate_groups[*group].members[*i]),
            Row::Unmatched(i) => format!("unmatched:{}", plan.unmatched[*i]),
            Row::Skipped(i) => format!("skipped:{}", plan.skipped[*i].path),
        }
    }
}

/// The last part of a path, also of one with the backslashes that Windows uses.
pub fn file_name(path: &str) -> &str {
    path.rsplit(std::path::is_separator).next().unwrap_or(path)
}

pub fn files(count: usize) -> String {
    if count == 1 { "1 file".into() } else { format!("{count} files") }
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

fn hint<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.take(6).map(file_name).collect::<Vec<_>>().join(", ")
}

/// The lines to show. `toggled` holds the groups that were opened, or closed if they start open.
pub fn rows(plan: &Plan, toggled: &HashSet<String>) -> Vec<Row> {
    let mut rows = Vec::new();
    if plan.mode == Mode::Rename {
        rows.extend((0..plan.operations.len()).map(Row::Change));
    } else {
        let mut groups: BTreeMap<(u8, &str), Vec<usize>> = BTreeMap::new();
        for (i, op) in plan.operations.iter().enumerate() {
            let group = match op.kind {
                Kind::Move => (0, op.destination.rsplit_once('/').map_or("", |(folder, _)| folder)),
                Kind::Rename => (1, ""),
                Kind::Trash => (2, ""),
                Kind::Dedupe => continue,
            };
            groups.entry(group).or_default().push(i);
        }
        for ((kind, folder), operations) in groups {
            let (key, title, icon) = match (kind, folder) {
                (0, "") => ("top:".to_owned(), "This folder".to_owned(), GroupIcon::Folder),
                (0, folder) => (format!("to:{folder}"), folder.to_owned(), GroupIcon::Folder),
                (2, _) => ("trash:".to_owned(), "Trash".to_owned(), GroupIcon::Trash),
                _ => ("renamed:".to_owned(), "New names".to_owned(), GroupIcon::Rename),
            };
            let open = toggled.contains(&key);
            rows.push(Row::Group {
                key,
                title,
                icon,
                detail: files(operations.len()),
                hint: hint(operations.iter().map(|i| plan.operations[*i].source.as_str())),
                operations: operations.clone(),
            });
            if open {
                rows.extend(operations.into_iter().map(Row::Change));
            }
        }
    }

    let mut copies: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, op) in plan.operations.iter().enumerate().filter(|(_, op)| op.kind == Kind::Dedupe) {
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
    if !plan.unmatched.is_empty() {
        rows.push(stays("unmatched", "No rule yet", plan.unmatched.iter().map(String::as_str).collect()));
        if toggled.contains("unmatched") {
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
    if old == new { op.source.clone() } else { format!("{old} → {new}") }
}
