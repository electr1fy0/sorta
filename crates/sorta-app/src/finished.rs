//! What just happened, in words.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rune::Tx;
use sorta_core::{Kind, Mode, Operation, Record};

use crate::rows::{file_name, files, folder_of, size};

/// How long a toast stays, in seconds.
const SHOWN: f64 = 8.0;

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
            Kind::Tag => None,
            _ => Some(Place::Folder(folder_of(record, &op.destination))),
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
    /// The word before the places.
    to: &'static str,
    pub stayed: Option<Stayed>,
    pub undo: Option<String>,
    /// Extra copies that can be deleted for good.
    pub set_aside: Option<Record>,
    /// The files went into their folders in the list already, so they don't do it again in the toast.
    pub still: bool,
    /// Another one each time, so that its files land once.
    pub number: u64,
    at: Instant,
    /// The toast is gone. The shortcut for Undo still works.
    pub hidden: bool,
    /// The pointer or the focus is on it, so it stays.
    pub held: bool,
    closes: Option<f64>,
}

impl Finished {
    pub fn new(title: impl Into<String>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Finished {
            title: title.into(),
            detail: None,
            places: Vec::new(),
            to: "to",
            stayed: None,
            undo: None,
            set_aside: None,
            still: false,
            number: NEXT.fetch_add(1, Ordering::Relaxed),
            at: Instant::now(),
            hidden: false,
            held: false,
            closes: None,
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
                format!("Moved {}", crate::rows::items(ops.iter()))
            }
            _ => record.summary(),
        };
        let bytes = ops.iter().filter(|op| op.kind == Kind::Dedupe).map(|op| op.size).sum();
        let detail = set_aside.then(|| format!("They take up {} until you delete them.", size(bytes)));
        let mut done =
            Finished { detail, undo: record.can_undo().then(|| record.id.clone()), ..Finished::of(title, &record) };
        if record.mode == Mode::Undo {
            done.to = "in";
        }
        done.set_aside = set_aside.then_some(record);
        done
    }

    /// Something that watching did.
    pub fn arrival(record: &Record) -> Self {
        let title = match record.operations.as_slice() {
            [one] => format!("Sorted {}", file_name(&one.destination)),
            several if record.dropped => format!("Sorted {}", files(several.len())),
            several => format!("Sorted {}", files(several.len()).replace(" files", " new files")),
        };
        Finished { undo: record.can_undo().then(|| record.id.clone()), to: "into", ..Finished::of(title, record) }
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
        let detail = record.notes.first().map(|first| {
            let more = match record.notes.len() - 1 {
                0 => String::new(),
                others => format!(" And {others} more."),
            };
            format!("{}: {}.{more}", file_name(&first.path), first.reason)
        });
        Finished { places, stayed, detail, ..Finished::new(title) }
    }

    /// Whether the user has hardly had time to use its Undo.
    pub fn is_fresh(&self) -> bool {
        self.undo.is_some() && self.at.elapsed() < Duration::from_secs(60)
    }

    /// Whether the toast may go by itself. One with something to read or decide stays until it is closed.
    fn fades(&self) -> bool {
        self.stayed.is_none() && self.set_aside.is_none() && self.detail.is_none()
    }

    /// Hides the toast when it had its time, and asks to be called again until then. The time starts over
    /// after someone had the pointer or the focus on it.
    pub fn tick(&mut self, tx: &mut Tx) -> bool {
        if self.hidden || !self.fades() {
            return false;
        }
        if self.held {
            self.closes = None;
            return false;
        }
        let closes = *self.closes.get_or_insert(tx.clock() + SHOWN);
        if tx.clock() < closes {
            tx.wake_at(closes);
            return false;
        }
        self.hidden = true;
        tx.animated();
        true
    }

    /// Where the files went, after the title.
    pub fn whereto(&self) -> Option<String> {
        let folders = self.places.iter().filter(|(place, _)| *place != Place::Trash).count();
        let trash = folders < self.places.len();
        let to = self.to;
        Some(match self.places.as_slice() {
            [] => return None,
            [(Place::Folder(name), _)] => format!("{to} {name}"),
            [(Place::Trash, _)] => format!("{to} the Trash"),
            _ => {
                let folders = if folders == 1 { "1 folder".into() } else { format!("{folders} folders") };
                format!("{to} {folders}{}", if trash { " and the Trash" } else { "" })
            }
        })
    }

    /// All of it for a screen reader.
    pub fn sentence(&self) -> String {
        let mut text = self.title.clone();
        if let Some(whereto) = self.whereto() {
            text += &format!(" {whereto}");
        }
        if !text.ends_with('.') {
            text.push('.');
        }
        for more in self.detail.iter().cloned().chain(self.stayed.as_ref().map(Stayed::sentence)) {
            text += &format!(" {more}");
        }
        text
    }
}
