use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::actions::Made;
use crate::config::{Config, Rule};
use crate::platform::Stat;
use crate::{is_elsewhere, sorta, trash};

/// Identifies a file or folder, and its content when `sha256` is set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub device: u64,
    pub inode: u64,
    pub size: u64,
    /// Nanoseconds since the Unix epoch.
    pub mod_time: i64,
    /// The same, or 0 if the system didn't say. Versions before 0.9.2 didn't note it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub created: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sha256: String,
}

fn is_zero(number: &i64) -> bool {
    *number == 0
}

impl Fingerprint {
    /// The same object with the same size and modification time. Ignores content hashes.
    pub(crate) fn same_metadata(&self, other: &Fingerprint) -> bool {
        self.same_object(other) && self.size == other.size && self.mod_time == other.mod_time
    }

    /// A newly created file can reuse the number of a deleted one.
    pub(crate) fn same_identity(&self, other: &Fingerprint) -> bool {
        self.same_object(other) && (self.created == 0 || self.created == other.created)
    }

    pub(crate) fn same_object(&self, other: &Fingerprint) -> bool {
        self.device == other.device && self.inode == other.inode
    }
}

impl From<&Stat> for Fingerprint {
    fn from(stat: &Stat) -> Self {
        Fingerprint {
            device: stat.device,
            inode: stat.inode,
            size: stat.size,
            mod_time: stat.mod_time,
            created: stat.created,
            sha256: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Move,
    Rename,
    Dedupe,
    /// To the system's Trash, or out of it to undo that.
    Trash,
    /// Stays where it is, and gets a Finder tag, or loses it again.
    Tag,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Move => "move",
            Kind::Rename => "rename",
            Kind::Dedupe => "dedupe",
            Kind::Trash => "trash",
            Kind::Tag => "tag",
        }
    }

    /// Whether the file keeps its path: one for the Trash keeps it until everything else has moved.
    pub(crate) fn stays_put(self) -> bool {
        matches!(self, Kind::Trash | Kind::Tag)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Sort,
    Rename,
    Duplicates,
    /// Moves and renames that the caller chose.
    #[serde(alias = "goal")]
    Custom,
    Undo,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Sort => "sort",
            Mode::Rename => "rename",
            Mode::Duplicates => "duplicates",
            Mode::Custom => "custom",
            Mode::Undo => "undo",
        }
    }
}

/// One proposed change. Paths are relative to the plan's root and use `/` on every system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operation {
    pub id: String,
    pub kind: Kind,
    pub source: String,
    pub destination: String,
    pub size: u64,
    pub fingerprint: Fingerprint,
    pub reason: String,
    /// The [`DuplicateGroup`] this file belongs to.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group_id: String,
    /// Where the file was that this one belongs to, such as the photo of a Live Photo's video.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub with: String,
    /// Where the file is in the system's Trash. `destination` only says that it went there.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub trashed: String,
    /// Also put a copy of the file here.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub copy: String,
    /// The copy that was made. Undo takes it back if it didn't change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied: Option<Made>,
    /// The ending of the kind of picture to turn the file into, as it goes to `destination`. The file as it was
    /// goes to the Trash.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub convert: String,
    /// The picture that was made. Undo takes it back if it didn't change, and brings back the first one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub converted: Option<Made>,
    /// The first picture, which is in the Trash. `fingerprint` is the new one's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<Fingerprint>,
    /// The zip that the file goes into before it goes to the Trash. Undo takes it out again.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub zip: String,
    /// Only an archive made by this transaction may disappear when emptied.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub created_zip: bool,
    /// What the file is called in that zip.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub entry: String,
    /// The command to run on the file once it moved.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub run: String,
    /// The file has the same content as another one, but may be there on purpose, as in another folder. It only
    /// goes if someone picks it: [`Sorta::apply`](crate::Sorta::apply) leaves it out unless its id is selected.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    /// It is a whole folder.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folder: bool,
    /// Finder tags to put on it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Finder tags to take off again, to undo that.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub untag: Vec<String>,
    /// The rule that wants this, as an index into the `rules` of the plan or record. See [`rule_behind`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<usize>,
}

/// The rule that moved a file, as it was then. A file that only went along with another one has that one's rule.
pub fn rule_behind(rules: &[String], operations: &[Operation], op: &Operation) -> Option<Rule> {
    Config::parse(rule_text(rules, operations, op)?).ok()?.rules.pop()
}

/// The same as it is written down, to tell whether two files have one rule.
pub fn rule_text<'a>(rules: &'a [String], operations: &[Operation], op: &Operation) -> Option<&'a str> {
    let leader = || operations.iter().find(|other| !op.with.is_empty() && other.source == op.with)?.rule;
    Some(rules.get(op.rule.or_else(leader)?)?)
}

/// A folder that is a copy of another one, such as `Review - Copy` of `Review`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderCopy {
    pub folder: String,
    pub original: String,
    /// The files that are the same in both, which the plan takes out of the copy.
    pub files: Vec<String>,
    /// The files in the copy that the other folder doesn't have, or has with different content. They stay.
    pub differ: Vec<String>,
}

impl Operation {
    /// Whether an identical file stays, so this one may only go if that one is still there.
    pub fn is_extra_copy(&self) -> bool {
        self.kind == Kind::Dedupe || !self.group_id.is_empty()
    }

    /// Whether it takes a file out of the plan's folder, or brings it back.
    pub fn goes_elsewhere(&self) -> bool {
        is_elsewhere(&self.source) || is_elsewhere(&self.destination) || is_elsewhere(&self.copy)
    }

    /// The same for files that belong together, also when this is part of an undo.
    pub fn set(&self, undo: bool) -> &str {
        match undo {
            _ if !self.with.is_empty() => &self.with,
            true => &self.destination,
            false => &self.source,
        }
    }
}

/// A file that stays where it is, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    pub path: String,
    pub reason: String,
}

/// Identical files and the one to keep.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub id: String,
    pub keeper: String,
    pub members: Vec<String>,
    pub fingerprints: BTreeMap<String, Fingerprint>,
    pub size: u64,
}

/// Proposed changes to one folder, as it was when the plan was made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub id: String,
    pub root: String,
    pub mode: Mode,
    pub root_fingerprint: Fingerprint,
    /// Existing ancestors of external destinations at preview time.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub destination_folders: BTreeMap<String, Fingerprint>,
    pub created_at: Timestamp,
    pub operations: Vec<Operation>,
    /// The rules that the operations are by, each written as a rules file of its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<Skipped>,
    /// Files that no rule wants, or whose names stay the same in a rename.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmatched: Vec<String>,
    /// Files that no operation is for yet, because they weren't read. See [`crate::Request::quick`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub duplicate_groups: Vec<DuplicateGroup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folder_copies: Vec<FolderCopy>,
    pub summary: String,
    /// The transaction this plan reverses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_of: Option<String>,
    /// The folder, below `root`, that the files are sorted into. Empty if that is `root` itself. Only files that
    /// come from somewhere else need it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub into: String,
    /// Someone handed over just these files, by dropping them on Sorta.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dropped: bool,
}

impl Plan {
    /// The same plan, with extra copies going to the system's Trash instead of being set aside.
    /// Operations keep their ids, so a selection made before still fits.
    pub fn with_copies_in_trash(mut self) -> Self {
        let mut taken = BTreeSet::new();
        for op in self.operations.iter_mut().filter(|op| op.kind == Kind::Dedupe) {
            op.kind = Kind::Trash;
            op.destination = trash::plan_path(&op.source, &mut taken);
        }
        self.summary = sorta::summary(self.mode, &self.operations);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub stage: &'static str,
    pub completed: usize,
    /// Zero while the total is unknown.
    pub total: usize,
}
