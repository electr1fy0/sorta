//! What just happened, in words.

use sorta_core::{t, tn};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rune::Tx;
use sorta_core::{Kind, Mode, Operation, Record};

use crate::rows::{file_name, files, folder_of};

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
            Kind::Trash if record.mode != Mode::Undo && !op.zip.is_empty() => {
                Some(Place::Folder(folder_of(record, &format!("{}/{}", op.zip, op.entry))))
            }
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
    pub fn new(name: String, others: usize, reason: String) -> Self {
        Stayed { name, others, reason }
    }

    pub fn sentence(&self) -> String {
        let Stayed { name, others, reason } = self;
        match *others {
            0 => t!("{names} stayed: {reason}.", names = name, reason = reason),
            others => {
                let names = tn!(others, "{first} and {n} other", "{first} and {n} others", first = name);
                t!("{names} stayed: {reason}.", names = names, reason = reason)
            }
        }
    }
}

/// Such as "to Images" or "into 3 folders".
fn toward(to: &str, place: &str) -> String {
    match to {
        "into" => t!("into {place}", place = place),
        _ => t!("to {place}", place = place),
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
    /// The changes that Undo takes back, newest first.
    pub undo: Vec<String>,
    /// The undos to take back, after going back in time.
    pub redo: Vec<String>,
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
            undo: Vec::new(),
            redo: Vec::new(),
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
        let title = match record.mode {
            // Such as on a network drive, which has no Trash.
            _ if ops.is_empty() => t!("Nothing changed").to_owned(),
            Mode::Undo => record.summary(),
            _ if ops.iter().all(|op| !op.zip.is_empty()) => {
                t!("Compressed {files}", files = crate::rows::items(ops.iter()))
            }
            _ if ops.iter().all(|op| matches!(op.kind, Kind::Move | Kind::Trash)) => {
                t!("Moved {files}", files = crate::rows::items(ops.iter()))
            }
            _ => record.summary(),
        };
        let undo = record.can_undo().then(|| record.id.clone()).into_iter().collect();
        let mut done = Finished { undo, ..Finished::of(title, &record) };
        if record.mode == Mode::Undo {
            done.to = "in";
        }
        done
    }

    /// Something that watching did.
    pub fn arrival(record: &Record) -> Self {
        let title = match record.operations.as_slice() {
            [one] => t!("Sorted {files}", files = file_name(&one.destination)),
            several if record.dropped => t!("Sorted {files}", files = files(several.len())),
            several => t!("Sorted {files}", files = tn!(several.len(), "1 new file", "{n} new files")),
        };
        let undo = record.can_undo().then(|| record.id.clone()).into_iter().collect();
        Finished { undo, to: "into", ..Finished::of(title, record) }
    }

    /// One press that changed several folders, as if it were one change.
    pub fn several(records: &[Record]) -> Self {
        let mut all: Vec<Finished> = records.iter().cloned().map(Finished::change).collect();
        let Some(mut done) = all.pop() else { return Finished::new(t!("Nothing changed")) };
        if all.is_empty() {
            return done;
        }
        let ops = || records.iter().flat_map(|record| &record.operations);
        done.title = if records[0].mode == Mode::Undo {
            t!("Put back {files}##done", files = crate::rows::items(ops()))
        } else {
            t!("Moved {files}", files = crate::rows::items(ops()))
        };
        let mut counts: BTreeMap<Place, usize> = done.places.into_iter().collect();
        for one in all.iter_mut().rev() {
            for (place, count) in one.places.drain(..) {
                *counts.entry(place).or_default() += count;
            }
            done.stayed = done.stayed.take().or(one.stayed.take());
            done.detail = done.detail.take().or(one.detail.take());
        }
        done.places = counts.into_iter().collect();
        done.places.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        // The last to be made is the first to be taken back.
        done.undo = records.iter().rev().filter(|record| record.can_undo()).map(|record| record.id.clone()).collect();
        done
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
                others => format!(" {}", t!("And {n} more.", n = others)),
            };
            format!("{}{more}", t!("{name}: {reason}.", name = file_name(&first.path), reason = first.reason))
        });
        Finished { places, stayed, detail, ..Finished::new(title) }
    }

    /// Whether the user has hardly had time to use its Undo.
    pub fn is_fresh(&self) -> bool {
        (!self.undo.is_empty() || !self.redo.is_empty()) && self.at.elapsed() < Duration::from_secs(60)
    }

    /// Whether the toast may go by itself. One with something to read or decide stays until it is closed.
    fn fades(&self) -> bool {
        self.stayed.is_none() && self.detail.is_none()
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
            [(Place::Folder(name), _)] => toward(to, name),
            [(Place::Trash, _)] => toward(to, t!("the Trash")),
            _ => {
                let mut folders = tn!(folders, "1 folder", "{n} folders");
                if trash {
                    folders = t!("{folders} and the Trash", folders = folders);
                }
                toward(to, &folders)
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
