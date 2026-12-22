//! What just happened, in words.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use sorta_core::{Kind, Mode, Operation, Record};

use crate::rows::{file_name, files, size};

/// Where files went.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Folder(String),
    Trash,
}

impl Place {
    /// Where one file went, or `None` if it is where it was, or out of sight.
    fn of(op: &Operation, record: &Record) -> Option<Self> {
        match op.kind {
            Kind::Trash if record.mode != Mode::Undo => Some(Place::Trash),
            Kind::Rename | Kind::Dedupe if record.mode != Mode::Undo => None,
            _ => Some(Place::Folder(match op.destination.rsplit_once('/') {
                Some((folder, _)) => folder.to_owned(),
                None => file_name(&record.root).to_owned(),
            })),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Place::Folder(name) => name,
            Place::Trash => "Trash",
        }
    }
}

/// Files that should have moved and didn't.
#[derive(Debug)]
pub struct Stayed {
    /// The first of them.
    pub name: String,
    others: usize,
    reason: String,
}

impl Stayed {
    pub fn sentence(&self) -> String {
        let Stayed { name, others, reason } = self;
        match others {
            0 => format!("{name} stayed: {reason}."),
            _ => format!(
                "{name} and {} stayed: {reason}.",
                if *others == 1 { "1 other".into() } else { format!("{others} others") }
            ),
        }
    }
}

/// What just happened, with a way back if there is one.
pub struct Finished {
    pub title: String,
    pub detail: Option<String>,
    /// Where the files went and how many, the most first.
    pub places: Vec<(Place, usize)>,
    pub stayed: Option<Stayed>,
    pub undo: Option<String>,
    /// Extra copies that can be deleted for good.
    pub set_aside: Option<Record>,
    /// Another one each time, so that its files land once.
    pub number: u64,
    at: Instant,
}

impl Finished {
    pub fn new(title: impl Into<String>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Finished {
            title: title.into(),
            detail: None,
            places: Vec::new(),
            stayed: None,
            undo: None,
            set_aside: None,
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            at: Instant::now(),
        }
    }

    /// Something that the user did.
    pub fn change(record: Record) -> Self {
        let ops = &record.operations;
        let set_aside = record.mode == Mode::Duplicates && ops.iter().any(|op| op.kind == Kind::Dedupe);
        let title = match record.mode {
            // Such as on a network drive, which has no Trash.
            _ if ops.is_empty() => "Nothing changed".to_owned(),
            Mode::Undo => record.summary(),
            _ if ops.iter().all(|op| matches!(op.kind, Kind::Move | Kind::Trash)) => {
                format!("Moved {}", files(ops.len()))
            }
            _ => record.summary(),
        };
        let bytes = ops.iter().filter(|op| op.kind == Kind::Dedupe).map(|op| op.size).sum();
        let detail = set_aside.then(|| format!("They take up {} until you delete them.", size(bytes)));
        let mut done =
            Finished { detail, undo: record.can_undo().then(|| record.id.clone()), ..Finished::of(title, &record) };
        done.set_aside = set_aside.then_some(record);
        done
    }

    /// Something that watching did.
    pub fn arrival(record: &Record) -> Self {
        let title = match record.operations.as_slice() {
            [one] => format!("Sorted {}", file_name(&one.destination)),
            several => format!("Sorted {} new files", several.len()),
        };
        Finished { undo: record.can_undo().then(|| record.id.clone()), ..Finished::of(title, record) }
    }

    fn of(title: String, record: &Record) -> Self {
        let mut counts: BTreeMap<Place, usize> = BTreeMap::new();
        for place in record.operations.iter().filter_map(|op| Place::of(op, record)) {
            *counts.entry(place).or_default() += 1;
        }
        let mut places: Vec<_> = counts.into_iter().collect();
        places.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let stayed = record.skipped.first().map(|first| Stayed {
            name: file_name(&first.path).to_owned(),
            others: record.skipped.len() - 1,
            reason: first.reason.clone(),
        });
        Finished { places, stayed, ..Finished::new(title) }
    }

    /// Whether the user has hardly had time to use its Undo.
    pub fn is_fresh(&self) -> bool {
        self.undo.is_some() && self.at.elapsed() < Duration::from_secs(60)
    }

    /// All of it for a screen reader, with this many places by name.
    pub fn sentence(&self, most: usize) -> String {
        let mut names: Vec<_> = self.places.iter().take(most).map(|(place, _)| place.name().to_owned()).collect();
        if self.places.len() > most {
            names.push(format!("{} more", self.places.len() - most));
        }
        let last = names.pop();
        let places = match last {
            None => String::new(),
            Some(last) if names.is_empty() => format!(" to {last}"),
            Some(last) => format!(" to {} and {last}", names.join(", ")),
        };
        let stayed = self.stayed.as_ref().map(|stayed| format!(" {}", stayed.sentence())).unwrap_or_default();
        let detail = self.detail.as_ref().map(|detail| format!(" {detail}")).unwrap_or_default();
        let dot = if self.title.ends_with('.') { "" } else { "." };
        format!("{}{places}{dot}{detail}{stayed}", self.title)
    }
}
