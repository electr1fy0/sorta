//! Turns past changes into a list that is short enough to look through, and finds files in it.
//!
//! An undo is no line of its own: it changes the line of what it undid. Files that watching sorted one by one
//! are one line for each folder and day.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::Zoned;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use sorta_core::{Kind, Mode, Operation, Past, Place, Record, Status};

use crate::rows::{file_name, files, folder_of, whereabouts};

/// Files to list at most for what someone looks for.
pub const MOST_FOUND: usize = 200;

/// A file of a change: which change, and which of its files.
pub type At = (usize, usize);

/// One line that can be opened and undone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Stays the same while files are added.
    pub key: String,
    /// Indexes into the past changes, newest first.
    pub changes: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Day(Date),
    /// An index into the entries.
    Entry(usize),
    /// A folder that files of an opened entry went to, and how many.
    Folder(usize, String, usize),
    File(At),
    Found(At),
    /// How many more were found.
    More(usize),
}

pub fn day(record: &Record) -> Date {
    record.created_at.to_zoned(TimeZone::system()).date()
}

/// Whether the change is still worth a line.
fn is_shown(past: &Past) -> bool {
    let record = &past.record;
    let undo = record.mode == Mode::Undo || record.undo_of.is_some();
    // It was stopped, and everything is where it was. With warnings, some files may not be.
    let stopped = record.status == Status::RolledBack && record.warnings.is_empty();
    // Later changes have all of its files.
    let replaced = past.files.iter().all(|file| file.is_old_news);
    !undo && !stopped && !record.operations.is_empty() && !replaced
}

pub fn entries(past: &[Past]) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut arrivals: HashMap<(Cow<str>, Date), usize> = HashMap::new();
    for (i, past) in past.iter().enumerate().filter(|(_, past)| is_shown(past)) {
        let record = &past.record;
        if !record.arrivals || record.status != Status::Done {
            entries.push(Entry { key: record.id.clone(), changes: vec![i] });
            continue;
        }
        let day = day(record);
        if let Some(entry) = arrivals.get(&(record.folder(), day)) {
            entries[*entry].changes.push(i);
        } else {
            arrivals.insert((record.folder(), day), entries.len());
            entries.push(Entry { key: format!("new:{day}:{}", record.folder()), changes: vec![i] });
        }
    }
    entries
}

impl Entry {
    pub fn files<'a>(&'a self, past: &'a [Past]) -> impl Iterator<Item = At> + 'a {
        self.changes.iter().flat_map(|c| (0..past[*c].files.len()).map(|file| (*c, file)))
    }

    /// The file, if there is only one.
    pub fn only(&self, past: &[Past]) -> Option<At> {
        let mut files = self.files(past);
        files.next().filter(|_| files.next().is_none())
    }

    pub fn ids(&self, past: &[Past]) -> Vec<String> {
        self.changes.iter().map(|c| past[*c].record.id.clone()).collect()
    }

    /// The files of an interrupted change can be anywhere.
    pub fn is_done(&self, past: &[Past]) -> bool {
        self.changes.iter().all(|c| past[*c].record.status == Status::Done)
    }

    pub fn can_undo(&self, past: &[Past]) -> bool {
        self.changes.iter().any(|c| past[*c].can_undo())
    }

    pub fn can_sort(&self, past: &[Past]) -> bool {
        self.changes.iter().any(|c| past[*c].can_sort())
    }

    /// Such as "Moved 16 files to Images, Documents and 3 more".
    pub fn title(&self, past: &[Past]) -> String {
        let record = &past[self.changes[0]].record;
        let ops = || self.changes.iter().flat_map(|c| &past[*c].record.operations);
        let count = ops().count();
        let one = ops().next().filter(|_| count == 1);
        let what = |several: String| one.map_or(several, |op| file_name(&op.destination).to_owned());
        if ops().all(|op| op.kind == Kind::Rename) {
            return match one {
                Some(op) => format!("Renamed {} to {}", file_name(&op.source), file_name(&op.destination)),
                None => format!("Renamed {}", files(count)),
            };
        }
        if ops().all(|op| op.kind == Kind::Tag) {
            return format!("Tagged {}", what(crate::rows::items(ops())));
        }
        if ops().all(|op| op.kind == Kind::Dedupe) {
            return format!("Set aside {}", what(format!("{count} extra copies")));
        }
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for op in ops().filter(|op| !matches!(op.kind, Kind::Rename | Kind::Tag)) {
            *counts.entry(place(record, op)).or_default() += 1;
        }
        let mut places: Vec<_> = counts.into_iter().collect();
        places.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let places: Vec<_> = places.into_iter().map(|(name, _)| name).collect();
        let places = match places.as_slice() {
            [one] => one.clone(),
            [one, two] => format!("{one} and {two}"),
            [one, two, others @ ..] => format!("{one}, {two} and {} more", others.len()),
            [] => String::new(),
        };
        if record.arrivals {
            format!("Sorted {} into {places}", what(format!("{count} new files")))
        } else if record.dropped {
            format!("Sorted {} into {places}", what(format!("{count} dropped files")))
        } else {
            format!("Moved {} to {places}", what(crate::rows::items(ops())))
        }
    }

    /// What became of it, if that is more than what the title says.
    pub fn state(&self, past: &[Past]) -> Option<String> {
        let all = || self.changes.iter().map(|c| &past[*c]);
        if !self.is_done(past) {
            return Some("Interrupted".into());
        }
        let count: usize = all().map(|past| past.files.len()).sum();
        let put_back = all().map(|Past { record, .. }| match record.undone_by {
            Some(_) => record.operations.len(),
            None => record.put_back.len(),
        });
        let put_back: usize = put_back.sum();
        if put_back == count {
            return Some("Undone".into());
        }
        if self.can_undo(past) {
            return (put_back > 0).then(|| format!("{put_back} put back"));
        }
        let places = || all().flat_map(|past| &past.files);
        let these = if count == 1 { "this" } else { "these" };
        if places().any(|file| file.place == Place::MovedOn) {
            Some("Moved again later".into())
        } else if !places().any(|file| file.place == Place::Moved) {
            None
        } else if places().any(|file| file.place == Place::Moved && file.path.is_some()) {
            // Sorta only looks for files that it can sort again.
            Some(format!("You moved {these}"))
        } else {
            Some(format!("You moved or deleted {these}"))
        }
    }

    pub fn is_undone(&self, past: &[Past]) -> bool {
        self.changes.iter().all(|c| past[*c].record.undone_by.is_some())
    }

    /// Its files, folder by folder.
    fn lines(&self, index: usize, past: &[Past]) -> Vec<Line> {
        let folder = |(c, file): At| {
            let record = &past[c].record;
            let op = &record.operations[file];
            matches!(op.kind, Kind::Move | Kind::Trash).then(|| place(record, op)).unwrap_or_default()
        };
        let mut all: Vec<_> = self.files(past).map(|at| (folder(at), at)).collect();
        all.sort_by_cached_key(|(folder, (c, file))| {
            let op = &past[*c].record.operations[*file];
            (folder.to_lowercase(), file_name(&op.destination).to_lowercase(), op.destination.clone())
        });
        let mut lines = Vec::with_capacity(all.len() + 8);
        // The title says it if it is only one.
        let several = all.first().map(|(folder, _)| folder) != all.last().map(|(folder, _)| folder);
        for group in all.chunk_by(|(a, _), (b, _)| a == b) {
            let name = &group[0].0;
            if several && !name.is_empty() {
                lines.push(Line::Folder(index, name.clone(), group.len()));
            }
            lines.extend(group.iter().map(|(_, at)| Line::File(*at)));
        }
        lines
    }
}

/// The folder that a file went to, as people see it.
fn place(record: &Record, op: &Operation) -> String {
    match op.kind {
        Kind::Trash => "the Trash".into(),
        _ => folder_of(record, &op.destination),
    }
}

pub fn lines(past: &[Past], entries: &[Entry], opened: &HashSet<String>) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut last = None;
    for (i, entry) in entries.iter().enumerate() {
        let day = day(&past[entry.changes[0]].record);
        if last != Some(day) {
            lines.push(Line::Day(day));
            last = Some(day);
        }
        lines.push(Line::Entry(i));
        if opened.contains(&entry.key) && entry.is_done(past) && entry.only(past).is_none() {
            lines.extend(entry.lines(i, past));
        }
    }
    lines
}

/// The files whose old or new path has all of these words in it, newest first. Each is listed for the last
/// change that moved it, as soon as Sorta knows.
pub fn find(past: &[Past], words: &str) -> Vec<Line> {
    let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    let mut found = Vec::new();
    let mut more = 0;
    for (c, past) in past.iter().enumerate().filter(|(_, past)| is_shown(past)) {
        let record = &past.record;
        let root = file_name(&record.folder()).to_lowercase();
        for (i, op) in record.operations.iter().enumerate().filter(|(i, _)| !past.files[*i].is_old_news) {
            let (old, new) = (op.source.to_lowercase(), op.destination.to_lowercase());
            if !words.iter().all(|word| [&old, &new, &root].iter().any(|path| path.contains(word))) {
                continue;
            }
            if found.len() < MOST_FOUND { found.push(Line::Found((c, i))) } else { more += 1 }
        }
    }
    if more > 0 {
        found.push(Line::More(more));
    }
    found
}

/// The name of a file, and what to say about it below its folder.
pub fn note(past: &Past, file: usize) -> (&str, Option<String>) {
    let (record, op) = (&past.record, &past.record.operations[file]);
    let (name, became) = whereabouts(past, file, |rel| folder_of(record, rel));
    let mut parts = Vec::new();
    let from = folder_of(record, &op.source);
    if record.inside(&op.source).is_none_or(|rel| rel.contains('/')) || op.kind == Kind::Dedupe {
        parts.push(format!("from {from}"));
    }
    let (old, new) = (file_name(&op.source), file_name(&op.destination));
    if old != new && matches!(op.kind, Kind::Move | Kind::Rename) {
        parts.push(format!("was {old}"));
    }
    (name, became.or_else(|| (!parts.is_empty()).then(|| parts.join(", "))))
}

/// The name of a file, and where it is now.
pub fn now(past: &Past, file: usize) -> (&str, String) {
    let (record, op) = (&past.record, &past.record.operations[file]);
    let folder = |rel: &str| {
        let (root, name) = (record.folder(), folder_of(record, rel));
        let below = record.inside(rel).is_some_and(|rel| rel.contains('/'));
        if below { format!("{}/{name}", file_name(&root)) } else { name }
    };
    let (name, became) = whereabouts(past, file, folder);
    let place = became.unwrap_or_else(|| match op.kind {
        Kind::Trash => "In the Trash".into(),
        Kind::Dedupe => format!("Set aside from {}", folder(&op.source)),
        Kind::Tag if !op.tags.is_empty() => format!("Tagged {}", op.tags.join(", ")),
        _ => format!("In {}", folder(&op.destination)),
    });
    (name, place)
}

/// Such as "Today" or "Monday, 21 December".
pub fn day_name(day: Date) -> String {
    let today = Zoned::now().date();
    if day == today {
        "Today".into()
    } else if today.yesterday().is_ok_and(|yesterday| yesterday == day) {
        "Yesterday".into()
    } else if day.year() == today.year() {
        day.strftime("%A, %-d %B").to_string()
    } else {
        day.strftime("%-d %B %Y").to_string()
    }
}
