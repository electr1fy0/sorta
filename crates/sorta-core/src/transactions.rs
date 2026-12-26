//! Making the changes in a plan, and putting everything back.
//!
//! A record of every intended move is saved before the first one. Files are recognised by identity,
//! with receipts for outputs and Finder tags that cannot be inferred from a move.

use crate::rewind::Disk;
use crate::t;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{File, TryLockError};
use std::io;
use std::path::{MAIN_SEPARATOR_STR, Path, PathBuf, is_separator};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::actions::{Made, convert, pack, run_command};
use crate::compile::{blocked_parent, operation_id};
use crate::hash::{hash_unchanged, sync_folder, write_atomic};
use crate::names;
use crate::platform::change_tags;
use crate::platform::{rename_new, stat};
use crate::sorta::{Job, Root, Sorta, count_items, summary};
use crate::{
    Error, Fingerprint, FolderCopy, Kind, Mode, Operation, Plan, Progress, Result, Skipped, past, paths, trash,
};
use crate::{elsewhere, folders, is_elsewhere};

const LOCK_WAIT: Duration = Duration::from_secs(10);
const STAGING: &str = ".sorta/staging";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Still running, or interrupted.
    Applying,
    Done,
    /// It failed or was interrupted, and every file is back where it was.
    RolledBack,
    /// Some files could not be put back. `warnings` lists them.
    NeedsAttention,
}

/// A command that runs longer on one file than this is stopped.
const COMMAND_LIMIT: Duration = Duration::from_secs(300);

/// What happened to one folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub root: String,
    pub root_fingerprint: Fingerprint,
    pub mode: Mode,
    pub status: Status,
    pub created_at: Timestamp,
    /// Counts up with every change, as the clock can be set back. Changes of older versions have none.
    #[serde(default)]
    pub seq: u64,
    pub operations: Vec<Operation>,
    /// The rules that the operations are by. See [`rule_behind`](crate::rule_behind). Versions before this
    /// didn't note them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<String>,
    /// Folders that didn't exist before, parents first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub created_folders: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<Skipped>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// The transaction this one reversed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_of: Option<String>,
    /// The transaction that reversed this one.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub undone_by: Option<String>,
    /// It moved files as they arrived in a watched folder.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub arrivals: bool,
    /// Someone dropped just these files on Sorta.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dropped: bool,
    /// The folder, below `root`, that the files were sorted into. Empty if that is `root` itself.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub into: String,
    /// What didn't work of what rules do besides moving, such as a command that failed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Skipped>,
    /// Where files were that were put back since, in order. Until that is all of them, the rest can still be undone.
    #[serde(default, skip_deserializing, skip_serializing_if = "Vec::is_empty")]
    pub put_back: Vec<String>,
    /// Shared by the changes that one press made in several folders, which each have a record of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batch: Option<String>,
}

impl Record {
    pub fn can_undo(&self) -> bool {
        self.status == Status::Done && self.undo_of.is_none() && self.undone_by.is_none() && !self.operations.is_empty()
    }

    /// The folder that this is about. Files that came from elsewhere have a `root` further up.
    pub fn folder(&self) -> Cow<'_, str> {
        folder_in(&self.root, &self.into)
    }

    /// A path of this change as seen from its folder, unless it is outside of that.
    pub fn inside<'a>(&self, rel: &'a str) -> Option<&'a str> {
        paths::inside(&self.into, rel)
    }

    /// Whether a file that this moved was put back. `destination` is where it had moved it.
    pub fn is_put_back(&self, destination: &str) -> bool {
        self.undone_by.is_some() || self.put_back.binary_search_by(|rel| rel.as_str().cmp(destination)).is_ok()
    }

    /// Whether this is an undo whose files can go where they were sent before. See [`Sorta::redo_plan`].
    pub fn can_redo(&self) -> bool {
        self.status == Status::Done && self.undo_of.is_some() && self.undone_by.is_none() && !self.operations.is_empty()
    }

    pub fn is_pending(&self) -> bool {
        matches!(self.status, Status::Applying | Status::NeedsAttention)
    }

    pub fn summary(&self) -> String {
        let folders = self.operations.iter().filter(|op| op.folder).count();
        let files = count_items(self.operations.len() - folders, folders);
        if !self.operations.is_empty() && self.operations.iter().all(|op| op.kind == Kind::Tag) {
            return match self.mode {
                Mode::Undo => t!("Took the tags off {files}", files = files),
                _ => t!("Tagged {files}", files = files),
            };
        }
        match self.mode {
            Mode::Sort => t!("Moved {files}", files = files),
            Mode::Rename => t!("Renamed {files}", files = files),
            Mode::Duplicates if self.operations.iter().any(|op| op.kind == Kind::Trash) => {
                t!("Moved {files} to the Trash", files = files)
            }
            Mode::Duplicates => t!("Set aside {files}##done", files = files),
            Mode::Custom => t!("Changed {files}", files = files),
            Mode::Undo => t!("Put back {files}##done", files = files),
        }
    }
}

fn folder_in<'a>(root: &'a str, into: &str) -> Cow<'a, str> {
    if into.is_empty() {
        return root.into();
    }
    let gap = if root.ends_with(is_separator) { "" } else { MAIN_SEPARATOR_STR };
    format!("{root}{gap}{}", into.replace('/', MAIN_SEPARATOR_STR)).into()
}

pub(crate) fn find_in<'a>(records: &'a [Record], id: &str) -> Result<&'a Record> {
    let found = records.iter().find(|record| record.id == id);
    found.ok_or_else(|| Error::new("not_found", t!("there is no change with the id {id}", id = id)))
}

/// Only one copy of Sorta changes files at a time.
struct Lock(File);

impl Drop for Lock {
    /// Closing the file isn't enough: a program that is just being started can hold it for a moment longer.
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl Sorta {
    fn lock(&self, job: &Job) -> Result<Lock> {
        let path = self.data_dir.join(".lock");
        let failed = |e: io::Error| Error::io(&path, &e);
        std::fs::create_dir_all(&self.data_dir).map_err(failed)?;
        let file = File::options().create(true).truncate(false).write(true).open(&path).map_err(failed)?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Lock(file)),
                Err(TryLockError::Error(e)) => return Err(failed(e)),
                Err(TryLockError::WouldBlock) if start.elapsed() > LOCK_WAIT => {
                    return Err(Error::new("busy", t!("Sorta is already changing files")).recovery("try_again"));
                }
                Err(TryLockError::WouldBlock) => {
                    job.check()?;
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }

    fn lock_if_free(&self) -> Option<Lock> {
        let file = File::options().create(true).truncate(false).write(true).open(self.data_dir.join(".lock")).ok()?;
        file.try_lock().ok().map(|()| Lock(file))
    }

    fn records_dir(&self) -> PathBuf {
        self.data_dir.join("transactions")
    }

    fn receipts(&self, record: &Record) -> PathBuf {
        self.records_dir().join(format!("{}.receipts", crate::hash::sha256(record.id.as_bytes())))
    }

    fn save(&self, record: &Record) -> Result<()> {
        let path = self.records_dir().join(format!("{}.json", record.id));
        let data = serde_json::to_vec(record).map_err(|e| Error::new("journal_failed", e.to_string()))?;
        write_atomic(&path, &data).map_err(|e| Error::new("journal_failed", format!("{}: {e}", path.display())))?;
        // Files move on the strength of this record, so it must not be lost to a power cut that keeps the moves. The
        // folder of records can be new itself.
        sync_folder(&self.records_dir());
        sync_folder(&self.data_dir);
        if !record.is_pending() {
            let _ = std::fs::remove_dir_all(self.receipts(record));
        }
        Ok(())
    }

    /// Makes the chosen changes, or all of them if `selected` is `None`.
    ///
    /// A file that can't be moved is skipped and reported. Cancelling puts everything back.
    pub fn apply(&self, plan: &Plan, selected: Option<&HashSet<String>>, job: &Job) -> Result<Record> {
        let record = self.apply_with(plan, selected, false, None, job, &|_| Ok(()), None)?;
        self.run_commands(record, job)
    }

    /// The same as one of several folders that are changed together.
    pub fn apply_in_batch(&self, plan: &Plan, selected: &HashSet<String>, batch: &str, job: &Job) -> Result<Record> {
        let record = self.apply_with(plan, Some(selected), false, Some(batch), job, &|_| Ok(()), None)?;
        self.run_commands(record, job)
    }

    /// The same for files that arrived in a watched folder.
    pub fn apply_arrivals(&self, plan: &Plan, job: &Job) -> Result<Record> {
        let record = self.apply_with(plan, None, true, None, job, &|_| Ok(()), None)?;
        self.run_commands(record, job)
    }

    /// Forgets a change that moved nothing, so trying again and again leaves no trail.
    pub(crate) fn forget(&self, record: &Record) {
        if record.operations.is_empty() {
            std::fs::remove_file(self.records_dir().join(format!("{}.json", record.id))).ok();
        }
    }

    /// Runs the commands of rules, on files that have moved. The lock is free by now, because a command can
    /// take a while.
    fn run_commands(&self, mut record: Record, job: &Job) -> Result<Record> {
        let mut notes = Vec::new();
        let commands = record.operations.iter().filter(|op| !op.run.is_empty() && op.kind != Kind::Trash);
        let total = commands.clone().count();
        for (n, op) in commands.enumerate() {
            let result = if job.check().is_err() {
                Err(t!("you stopped before its command").into())
            } else if !self.command_allowed(&op.run) {
                Err(t!("its command isn't allowed on this computer yet").into())
            } else {
                job.report(Progress { stage: "running", completed: n, total });
                run_command(&op.run, &paths::on_disk(Path::new(&record.root), &op.destination), COMMAND_LIMIT)
            };
            if let Err(reason) = result {
                notes.push(Skipped { path: op.destination.clone(), reason });
            }
        }
        if !notes.is_empty() {
            record.notes.append(&mut notes);
            // The files have moved, so notes that can't be kept are no reason to say that this failed.
            let _ = self.lock(&Job::default()).and_then(|_lock| {
                let kept = Record { notes: record.notes.clone(), ..self.find(&record.id)? };
                self.save(&kept)
            });
        }
        Ok(record)
    }

    /// `step` runs around every change to the disk. Tests use it to stop at each one.
    ///
    /// `known` are all records, for a caller that makes many changes in a row and keeps them up to date. Without
    /// it they are read from disk.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_with(
        &self,
        plan: &Plan,
        selected: Option<&HashSet<String>>,
        arrivals: bool,
        batch: Option<&str>,
        job: &Job,
        step: &dyn Fn(&str) -> Result<()>,
        known: Option<&[Record]>,
    ) -> Result<Record> {
        let _lock = self.lock(job)?;
        let root = self.open_root(Path::new(&plan.root))?;
        if root.text != plan.root || !root.fingerprint.same_object(&plan.root_fingerprint) {
            return Err(
                Error::new("stale_plan", t!("the folder was replaced after the preview")).recovery("preview_again")
            );
        }
        let folder = folder_in(&plan.root, &plan.into);
        // Only an undo needs to know what came before. Anything else only has to know what was interrupted.
        let (read, newest);
        let records = match known {
            Some(records) => {
                newest = 0;
                records
            }
            None => {
                (read, newest) = match plan.undo_of {
                    Some(_) => (self.records(None)?, 0),
                    None => self.pending()?,
                };
                &read
            }
        };
        if let Some(record) = records.iter().find(|r| r.is_pending() && r.folder() == folder) {
            let message = t!("an earlier change to this folder was interrupted ({id})", id = record.id);
            return Err(Error::new("recovery_required", message).recovery("recover"));
        }
        let undone = plan.undo_of.as_ref().map(|id| find_in(records, id)).transpose()?;
        if undone.is_some_and(|target| !target.can_undo() && !target.can_redo()) {
            return Err(Error::new("already_undone", t!("this change was already undone")));
        }
        let listed: HashSet<&String> = plan.operations.iter().map(|op| &op.id).collect();
        if let Some(id) = selected.into_iter().flatten().find(|id| !listed.contains(id)) {
            return Err(Error::new("invalid_selection", t!("{id} is not in this preview", id = id)));
        }
        let picked = |op: &&Operation| selected.map_or(!op.optional, |ids| ids.contains(&op.id));
        let operations: Vec<_> = plan.operations.iter().filter(picked).cloned().collect();
        if operations.is_empty() {
            return Err(Error::new("empty_selection", t!("nothing to change")));
        }
        for op in &operations {
            validate(&op.source)?;
            validate(&op.destination)?;
        }

        let targets = operations.iter().flat_map(|op| [&op.destination, &op.copy, &op.zip]);
        let mut checked = HashSet::new();
        for target in targets.filter(|target| is_elsewhere(target) && checked.insert(target.as_str())) {
            elsewhere::check_destination(&plan.destination_folders, target)?;
        }
        let mut skipped = Vec::new();
        let operations = keep_verified_duplicates(plan, &root.path, operations, &mut skipped, job)?;
        let seq = records.iter().map(|record| record.seq).fold(newest, u64::max) + 1;
        let mut record = Record {
            id: Uuid::new_v4().to_string(),
            root: root.text,
            root_fingerprint: root.fingerprint,
            mode: plan.mode,
            status: Status::Applying,
            created_at: Timestamp::now(),
            seq,
            created_folders: missing_folders(&root.path, &operations),
            operations,
            rules: plan.rules.clone(),
            skipped,
            warnings: Vec::new(),
            undo_of: plan.undo_of.clone(),
            undone_by: None,
            arrivals,
            dropped: plan.dropped,
            into: plan.into.clone(),
            notes: Vec::new(),
            put_back: Vec::new(),
            batch: batch.map(str::to_owned),
        };
        if record.undo_of.is_none() {
            // Noted before anything is written, so that an interrupted change can be cleared up.
            name_entries(&root.path, &mut record.operations, job)?;
        }
        self.save(&record)?;
        step("saved intent")?;

        let mut mover = Mover::new(&record, step, self.receipts(&record), &plan.destination_folders);
        mover.check_sets();
        let mut moved_all = Ok(());
        for turn in turns(&record.operations, record.undo_of.is_some()) {
            mover.turn = turn;
            moved_all = mover.run(job).and_then(|()| mover.convert(job)).and_then(|()| mover.tag(job));
            if moved_all.is_err() {
                break;
            }
            // From here on nothing is put back, because the system may not let go of its Trash.
            mover.copy(job);
            mover.pack(job)?;
            mover.trash(job)?;
            mover.unpack();
        }
        match moved_all {
            Ok(()) => {
                mover.take_back_made();
                let (moved, mut missed, mut notes) = mover.outcome();
                record.notes.append(&mut notes);
                step("before commit")?;
                record.operations = moved;
                record.skipped.append(&mut missed);
                record.status = Status::Done;
                remove_staging(&root.path, &record.id);
                if let Some(target) = undone {
                    remove_empty(&root.path, &target.created_folders);
                }
                remove_empty(&root.path, &record.created_folders);
                remove_emptied_copies(&root.path, &plan.folder_copies, &record.operations);
                record.created_folders.retain(|rel| stat(&paths::on_disk(&root.path, rel)).is_ok());
                self.save(&record)?;
                self.forget(&record);
                Ok(record)
            }
            // A simulated crash stops here, as a real one would.
            Err(error) if error.code == "crash" => Err(error),
            Err(error) => {
                job.report(Progress { stage: "putting_back", completed: 0, total: record.operations.len() });
                self.put_back(&mut record)?;
                if record.status == Status::NeedsAttention {
                    return Err(Error::new("recovery_required", record.warnings.join("; ")).recovery("recover"));
                }
                Err(error)
            }
        }
    }

    /// Returns every file of an unfinished transaction to where it started.
    fn put_back(&self, record: &mut Record) -> Result<()> {
        let root = PathBuf::from(&record.root);
        let same_root = stat(&root).is_ok_and(|stat| record.root_fingerprint.same_object(&(&stat).into()));
        if !same_root {
            return Err(
                Error::new("root_missing", t!("{path} is not available", path = record.root)).recovery("reconnect")
            );
        }
        record.warnings.clear();
        record.skipped.clear();
        let receipts = self.receipts(record);
        // The last to move go back first, so that a folder is there again before what left it.
        for turn in turns(&record.operations, record.undo_of.is_some()).iter().rev() {
            let mut staged = Vec::new();
            for (n, op) in record.operations.iter().enumerate().filter(|(n, _)| turn[*n]) {
                // Reverse only completed tag changes, and only on the original object.
                if (!op.tags.is_empty() || !op.untag.is_empty())
                    && let Some(tags) = recorded::<Tagged>(&receipts, &format!("{n}.tags"))
                {
                    let path = [&op.destination, &op.source]
                        .into_iter()
                        .map(|rel| paths::on_disk(&root, rel))
                        .find(|path| stat(path).is_ok_and(|found| tags.file.same_object(&(&found).into())));
                    if let Some(path) = path {
                        for (names, add) in [(&tags.added, false), (&tags.removed, true)] {
                            if !names.is_empty()
                                && let Err(e) = change_tags(&path, names, add)
                            {
                                record.warnings.push(format!("{}: {e}", op.source));
                            }
                        }
                    } else {
                        record.warnings.push(t!("{file} could not be found", file = op.source));
                    }
                }
                if op.kind == Kind::Tag {
                    continue;
                }
                if !op.convert.is_empty() && record.undo_of.is_none() {
                    if stat(&paths::on_disk(&root, &op.source)).is_err() {
                        record
                            .skipped
                            .push(Skipped { path: op.source.clone(), reason: t!("it is in the Trash").into() });
                    }
                    continue;
                }
                // What is in a zip is dealt with below.
                if !op.zip.is_empty() && record.undo_of.is_some() {
                    continue;
                }
                if op.kind == Kind::Trash {
                    // This is the last step, so few of these have happened. Those files are safe where they are.
                    let from = if op.trashed.is_empty() { &op.source } else { &op.destination };
                    if stat(&paths::on_disk(&root, from)).is_ok() != op.trashed.is_empty() {
                        let place =
                            if op.trashed.is_empty() { t!("it is in the Trash") } else { t!("it is out of the Trash") };
                        record.skipped.push(Skipped { path: from.clone(), reason: place.into() });
                    }
                    continue;
                }
                let stage = stage_path(&record.id, n);
                // One that only has its copy elsewhere was moved inside the folder, like any other.
                if moves_elsewhere(op) {
                    if let Err(e) = elsewhere::recover_source(
                        &paths::on_disk(&root, &op.source),
                        &paths::on_disk(&root, &op.destination),
                        &op.fingerprint,
                    ) {
                        record.warnings.push(e.to_string());
                        continue;
                    }
                    let transferred = recorded::<Made>(&receipts, &crate::hash::sha256(op.destination.as_bytes()));
                    match locate(&root, op, &stage, transferred.as_ref()) {
                        Place::Source => {}
                        // Straight back, without a stop in between that would copy it twice.
                        place @ (Place::Destination | Place::Stage) => {
                            let at = if place == Place::Stage { &stage } else { &op.destination };
                            if let Err(e) = move_file(&root, at, &op.source) {
                                record.warnings.push(t!(
                                    "{file} is still at {place}: {error}",
                                    file = op.source,
                                    place = at,
                                    error = e
                                ));
                            }
                        }
                        Place::Lost => record.warnings.push(t!("{file} could not be found", file = op.source)),
                    }
                    continue;
                }
                let only_case = paths::collision_key(&op.source) == paths::collision_key(&op.destination);
                match locate(&root, op, &stage, None) {
                    // Both names may find the file, so give it the old one whichever it has.
                    Place::Source if only_case => match move_file(&root, &op.source, &stage) {
                        Ok(()) => staged.push((op, stage)),
                        Err(e) => record.warnings.push(format!("{}: {e}", op.source)),
                    },
                    Place::Source => {}
                    Place::Stage => staged.push((op, stage)),
                    Place::Destination => match move_file(&root, &op.destination, &stage) {
                        Ok(()) => staged.push((op, stage)),
                        Err(e) => record.warnings.push(t!(
                            "{file} is still at {place}: {error}",
                            file = op.source,
                            place = op.destination,
                            error = e
                        )),
                    },
                    Place::Lost => record.warnings.push(t!("{file} could not be found", file = op.source)),
                }
            }
            for (op, stage) in staged {
                if let Err(e) = move_file(&root, &stage, &op.source) {
                    // Leave it somewhere visible instead of a hidden folder.
                    let place =
                        if move_file(&root, &stage, &op.destination).is_ok() { &op.destination } else { &stage };
                    record.warnings.push(t!(
                        "{file} is still at {place}: {error}",
                        file = op.source,
                        place = place,
                        error = e
                    ));
                }
            }
        }
        let mut copy_folders = BTreeSet::new();
        for (n, op) in record.operations.iter().enumerate() {
            if !op.copy.is_empty() {
                // It was being written under the first name that was free, which may have a number.
                for n in 1..MOST_COPIES {
                    let path = paths::on_disk(&root, &copy_name(&op.copy, n));
                    elsewhere::clear_part(&path);
                    if stat(&path).is_err() {
                        break;
                    }
                }
                if let Some(made) = recorded::<Made>(&receipts, &format!("{n}.copy")) {
                    // Trash may already have taken the source. Never roll back the last accessible copy.
                    let source = paths::on_disk(&root, &op.source);
                    let backup = paths::on_disk(&root, &made.path);
                    if stat(&backup).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
                        copy_folders.extend(made.folders);
                    } else if made.original_matches(&source, op) {
                        take_back_output(&root, &made, &mut record.warnings);
                        copy_folders.extend(made.folders);
                    } else {
                        record.warnings.push(t!(
                            "kept the copy at {path} because the original could not be verified",
                            path = made.path
                        ));
                    }
                }
            }
            if !op.convert.is_empty() && record.undo_of.is_none() {
                let dest = paths::on_disk(&root, &op.destination);
                let temp = convert_temp(&record.id, n);
                let _ = std::fs::remove_file(dest.with_file_name(format!("{temp}.{}", op.convert)));
                if content_matches(&paths::on_disk(&root, &op.source), op)
                    && let Some(made) = recorded::<Made>(&receipts, &format!("{n}.converted"))
                {
                    take_back_output(&root, &made, &mut record.warnings);
                }
            }
        }
        if record.undo_of.is_none() {
            remove_empty(&root, &copy_folders.into_iter().collect::<Vec<_>>());
            take_back_packed(&root, record, &receipts);
        }
        remove_staging(&root, &record.id);
        remove_empty(&root, &record.created_folders);
        record.status = if record.warnings.is_empty() { Status::RolledBack } else { Status::NeedsAttention };
        self.save(record)
    }

    /// Finishes interrupted transactions by putting their files back.
    pub fn recover(&self, id: &str, job: &Job) -> Result<Record> {
        let _lock = self.lock(job)?;
        let mut record = self.find(id)?;
        if record.is_pending() {
            self.put_back(&mut record)?;
        }
        Ok(record)
    }

    /// Accepts files where they are, for a transaction that can't be put back completely.
    pub fn dismiss(&self, id: &str, job: &Job) -> Result<Record> {
        let _lock = self.lock(job)?;
        let mut record = self.find(id)?;
        if record.is_pending() {
            record.status = Status::RolledBack;
            self.save(&record)?;
        }
        Ok(record)
    }

    /// Transactions that were interrupted. A running one isn't listed.
    pub fn interrupted(&self) -> Result<Vec<Record>> {
        let mut pending = self.pending()?.0;
        pending.sort_by_key(|record| std::cmp::Reverse(record.created_at));
        if pending.is_empty() {
            return Ok(pending);
        }
        let path = self.data_dir.join(".lock");
        let running =
            File::open(&path).is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)));
        Ok(if running { Vec::new() } else { pending })
    }

    /// The records on disk. Each is its own file.
    fn record_files(&self) -> Result<Vec<PathBuf>> {
        let dir = self.records_dir();
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(Error::io(&dir, &e)),
        };
        let paths = entries.flatten().map(|entry| entry.path());
        Ok(paths.filter(|path| path.extension().is_some_and(|extension| extension == "json")).collect())
    }

    /// Changes that were interrupted or are running now. Every change asks this first, so only those are read in
    /// full: of the others, a long history is just looked over. Also gives the highest number that a change has.
    fn pending(&self) -> Result<(Vec<Record>, u64)> {
        #[derive(Deserialize)]
        struct Head {
            status: Status,
            #[serde(default)]
            seq: u64,
        }
        let files = self.record_files()?;
        let found = Job::default().each("history", &files, |path| {
            let data = std::fs::read(path).map_err(|e| Error::io(path, &e))?;
            let head = serde_json::from_slice::<Head>(&data);
            // A broken record is left out here as everywhere.
            let Ok(head) = head else { return Ok((0, None)) };
            let pending = matches!(head.status, Status::Applying | Status::NeedsAttention);
            Ok((head.seq, if pending { serde_json::from_slice::<Record>(&data).ok() } else { None }))
        })?;
        let mut records = crate::legacy::history(&self.data_dir);
        records.retain(Record::is_pending);
        let mut newest = 0;
        for found in found {
            let (seq, record) = found?;
            newest = newest.max(seq);
            records.extend(record);
        }
        Ok((records, newest))
    }

    /// Past changes, newest first, for one folder or all of them.
    pub fn records(&self, root: Option<&Path>) -> Result<Vec<Record>> {
        let root = root.map(|root| self.open_root(root)).transpose()?;
        let mut records = crate::legacy::history(&self.data_dir);
        let files = self.record_files()?;
        // A long history takes a while to read, so it is read on several threads.
        let read = Job::default().each("history", &files, |path| {
            let data = std::fs::read(path).map_err(|e| Error::io(path, &e))?;
            // One file that a full disk or a sync tool broke must not keep Sorta from sorting and from undoing
            // everything else. It stays where it is.
            Ok(serde_json::from_slice::<Record>(&data).ok())
        })?;
        for record in read {
            records.extend(record?);
        }
        // Not by time alone: a clock that was set back would put a new change before older ones.
        records.sort_by_key(|record| std::cmp::Reverse((record.seq, record.created_at)));
        mark_undone(&mut records);
        if let Some(root) = root {
            self.follow_renames(&mut records, &root)?;
            records.retain(|record| record.folder() == root.text);
        }
        Ok(records)
    }

    /// The folder can have been renamed or moved since a change. It is the same one if it is the same object, made at
    /// the same time, and nothing is where it was.
    fn follow_renames(&self, records: &mut [Record], root: &Root) -> Result<()> {
        let renamed = |record: &Record| {
            let (old, new) = (&record.root_fingerprint, &root.fingerprint);
            record.root != root.text
                && old.same_object(new)
                && old.created != 0
                && old.created == new.created
                && !Path::new(&record.root).exists()
        };
        // This runs while only reading, so a change may be writing these records right now. Then the new name is
        // only used here, and written down another time.
        let mut lock = None;
        for record in records.iter_mut().filter(|record| renamed(record)) {
            record.root.clone_from(&root.text);
            let lock = lock.get_or_insert_with(|| self.lock_if_free());
            // What is on disk may be newer than what was read. Legacy history has no file of its own to write.
            let path = self.records_dir().join(format!("{}.json", record.id));
            if lock.is_some()
                && let Ok(data) = std::fs::read(path)
                && let Ok(mut saved) = serde_json::from_slice::<Record>(&data)
            {
                saved.root.clone_from(&root.text);
                self.save(&saved)?;
            }
        }
        Ok(())
    }

    /// All changes, newest first, and the name of a folder as they have it, for one reading of the history.
    pub(crate) fn records_for(&self, root: &Path) -> Result<(Vec<Record>, String)> {
        let root = self.open_root(root)?;
        let mut all = self.records(None)?;
        self.follow_renames(&mut all, &root)?;
        Ok((all, root.text))
    }

    pub fn find(&self, id: &str) -> Result<Record> {
        find_in(&self.records(None)?, id).cloned()
    }

    /// The last change to a folder with a file that can be put back now, or else the last one that can say why
    /// it has none.
    pub fn last_to_undo(&self, root: &Path) -> Result<Option<Record>> {
        Ok(self.last_undo(root)?.map(|(record, _)| record))
    }

    /// The same, with the plan that puts it back if looking for it already made one.
    pub fn last_undo(&self, root: &Path) -> Result<Option<(Record, Option<Plan>)>> {
        let (all, folder) = self.records_for(root)?;
        let mut last = None;
        for record in all.iter().filter(|record| record.folder() == folder && record.can_undo()) {
            let plan = self.undo_plan_from(&all, &record.id)?;
            if !plan.operations.is_empty() {
                return Ok(Some((record.clone(), Some(plan))));
            }
            last.get_or_insert(record);
        }
        Ok(last.map(|record| (record.clone(), None)))
    }

    /// Proposes moving files back. Files that were moved or deleted since are left out, also if other files
    /// have their names now.
    pub fn undo_plan(&self, id: &str) -> Result<Plan> {
        self.undo_plan_from(&self.records(None)?, id)
    }

    /// Proposes sending the files of an undo back to where they were before it, with the same checks.
    pub fn redo_plan(&self, id: &str) -> Result<Plan> {
        self.redo_plan_from(&self.records(None)?, id)
    }

    pub(crate) fn redo_plan_from(&self, records: &[Record], id: &str) -> Result<Plan> {
        let record = find_in(records, id)?;
        if !record.can_redo() {
            return Err(Error::new(
                "not_undoable",
                t!("cannot undo {id}: {reason}", id = id, reason = t!("it was already undone")),
            ));
        }
        // What an undo took out of the Trash stays out, and copies it removed aren't made again.
        let mut omitted = Vec::new();
        for op in &record.operations {
            if op.kind == Kind::Trash {
                omitted.push(Skipped {
                    path: op.destination.clone(),
                    reason: t!("Redo leaves restored files in place").into(),
                });
            }
            if let Some(copy) = &op.copied {
                omitted.push(Skipped {
                    path: copy.path.clone(),
                    reason: t!("Redo does not recreate backup copies").into(),
                });
            }
        }
        let mut record = record.clone();
        record.operations.retain(|op| op.kind != Kind::Trash);
        for op in &mut record.operations {
            (op.converted, op.original) = (None, None);
            op.copied = None;
        }
        record.undo_of = None;
        let mut plan = self.plan_back(&past::Checks::new(records), &record, &Disk::default())?;
        plan.skipped.extend(omitted);
        plan.undo_of = Some(record.id);
        Ok(plan)
    }

    pub(crate) fn undo_plan_from(&self, records: &[Record], id: &str) -> Result<Plan> {
        let record = find_in(records, id)?;
        if !record.can_undo() {
            let reason =
                if record.undone_by.is_some() { t!("it was already undone") } else { t!("it changed nothing") };
            return Err(Error::new("not_undoable", t!("cannot undo {id}: {reason}", id = id, reason = reason)));
        }
        self.plan_back(&past::Checks::new(records), record, &Disk::default())
    }

    /// The way back for the files of `record`, on the disk as `disk` has it.
    pub(crate) fn plan_back(&self, checks: &past::Checks, record: &Record, disk: &Disk) -> Result<Plan> {
        let root = self.open_root(Path::new(&record.root))?;
        let plan_id = Uuid::new_v4().to_string();
        let mut operations = Vec::new();
        let mut skipped = Vec::new();
        // Looked up for every file, so a long change takes as long per file as a short one.
        let back: HashSet<&str> = record.put_back.iter().map(String::as_str).collect();
        let is_back = |op: &Operation| record.undone_by.is_some() || back.contains(op.destination.as_str());
        let left: Vec<_> = record.operations.iter().filter(|op| !is_back(op)).collect();
        let folders: Vec<_> = left.iter().filter(|op| op.folder && op.kind != Kind::Tag).collect();
        let moved = left.iter().filter(|op| !op.kind.stays_put());
        let leaving: HashSet<_> = moved.map(|op| paths::collision_key(&op.destination)).collect();
        for &op in &left {
            let trashed = op.kind == Kind::Trash;
            // A file that got a new name in a folder is wherever the folder went afterwards.
            let carried = folders.iter().filter(|_| !op.folder);
            let carried = carried.into_iter().find_map(|folder| {
                let rest = paths::inside(&folder.source, &op.destination)?;
                Some(match folder.kind {
                    Kind::Trash => Path::new(&folder.trashed).join(rest),
                    _ => paths::on_disk(&root.path, &paths::join(Some(&folder.destination), rest)),
                })
            });
            let now_at = match carried {
                Some(path) => path,
                None if trashed => PathBuf::from(&op.trashed),
                None => paths::on_disk(&root.path, &op.destination),
            };
            let unplugged = !trashed && is_elsewhere(&op.destination) && !now_at.parent().is_some_and(Path::is_dir);
            let real = disk.real(&now_at);
            let found = match &real {
                Some(path) => stat(path),
                None => Err(io::ErrorKind::NotFound.into()),
            };
            // A Mac can keep apps from looking into the Trash.
            let hidden = trashed
                && (op.trashed.is_empty()
                    || found.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied));
            let found = found.ok().filter(|stat| stat.is_file() || op.folder && stat.is_dir());
            let other = found
                .as_ref()
                .zip(real.as_ref())
                .is_some_and(|(found, path)| !checks.is_still(record, op, path, found));
            let taken = op.kind != Kind::Tag
                && !leaving.contains(&paths::collision_key(&op.source))
                && disk.real(&paths::on_disk(&root.path, &op.source)).is_some_and(|path| stat(&path).is_ok());
            let mut skip =
                |reason: &str| skipped.push(Skipped { path: op.destination.clone(), reason: reason.to_owned() });
            // Out of the zip, if the Trash has it no more or won't be looked into.
            if !op.zip.is_empty() && (found.is_none() || other) && !taken && zip_has(&root.path, op) {
                operations.push(out_of_zip(&plan_id, op));
                continue;
            }
            match found {
                None if unplugged => skip(t!("its folder isn't there. Is the disk connected?")),
                None if hidden => skip(t!("it is in the Trash, and only you can put it back from there")),
                None if trashed => skip(t!("it is no longer in the Trash")),
                None => skip(t!("it is no longer there")),
                Some(_) if other => skip(t!("another file is there now")),
                Some(_) if taken => skip(t!("another file now has its old name")),
                // The new picture goes, and the first one comes out of the Trash.
                Some(_) if op.converted.is_some() => match &op.original {
                    Some(original) if !op.trashed.is_empty() => {
                        let first = Path::new(&op.trashed);
                        match stat(first) {
                            Err(e) if e.kind() != io::ErrorKind::PermissionDenied => {
                                skip(t!("the first picture is no longer in the Trash"));
                            }
                            _ => operations.push(Operation {
                                id: operation_id(&plan_id, Kind::Trash, &op.destination, &op.source),
                                kind: Kind::Trash,
                                source: op.destination.clone(),
                                destination: op.source.clone(),
                                size: original.size,
                                fingerprint: original.clone(),
                                reason: t!("Back to where it was").into(),
                                group_id: String::new(),
                                with: op.with.clone(),
                                trashed: op.trashed.clone(),
                                run: String::new(),
                                convert: String::new(),
                                converted: op.converted.clone(),
                                original: None,
                                zip: String::new(),
                                created_zip: false,
                                entry: String::new(),
                                copy: String::new(),
                                copied: op.copied.clone(),
                                rule: None,
                                optional: false,
                                folder: false,
                                tags: Vec::new(),
                                untag: Vec::new(),
                            }),
                        }
                    }
                    _ => skip(t!("the first picture is in the Trash, and only you can put it back from there")),
                },
                // Editing a file after it moved is normal, so its new state is what goes back.
                Some(stat) => operations.push(Operation {
                    id: operation_id(&plan_id, op.kind, &op.destination, &op.source),
                    kind: if op.kind == Kind::Dedupe { Kind::Move } else { op.kind },
                    source: op.destination.clone(),
                    destination: op.source.clone(),
                    size: stat.size,
                    // What is in the zip is told apart by its content.
                    fingerprint: Fingerprint { sha256: op.fingerprint.sha256.clone(), ..(&stat).into() },
                    reason: t!("Back to where it was").into(),
                    group_id: String::new(),
                    with: op.with.clone(),
                    trashed: op.trashed.clone(),
                    run: String::new(),
                    convert: String::new(),
                    converted: None,
                    original: None,
                    zip: op.zip.clone(),
                    created_zip: op.created_zip,
                    entry: op.entry.clone(),
                    copy: String::new(),
                    copied: op.copied.clone(),
                    optional: false,
                    folder: op.folder,
                    tags: op.untag.clone(),
                    untag: op.tags.clone(),
                    rule: None,
                }),
            }
        }
        operations.sort_by(|a, b| a.source.cmp(&b.source));
        Ok(Plan {
            id: plan_id,
            root: root.text,
            mode: Mode::Undo,
            root_fingerprint: root.fingerprint,
            destination_folders: elsewhere::destination_folders(&operations)?,
            created_at: Timestamp::now(),
            summary: summary(Mode::Undo, &operations),
            operations,
            rules: Vec::new(),
            skipped,
            unmatched: Vec::new(),
            pending: Vec::new(),
            warnings: Vec::new(),
            duplicate_groups: Vec::new(),
            folder_copies: Vec::new(),
            undo_of: Some(record.id.clone()),
            into: record.into.clone(),
            dropped: false,
        })
    }
}

/// The same for one undo that was just made, on records that were read before it.
pub(crate) fn note_undo(records: &mut [Record], undo: &Record) {
    let Some(id) = &undo.undo_of else { return };
    let Some(target) = records.iter().position(|record| record.id == *id) else { return };
    if let Some(first) = records[target].undo_of.clone()
        && let Some(first) = records.iter_mut().find(|record| record.id == first)
    {
        let again: HashSet<&String> = undo.operations.iter().map(|op| &op.destination).collect();
        first.put_back.retain(|rel| !again.contains(rel));
        first.undone_by = None;
    }
    let target = &mut records[target];
    target.put_back.extend(undo.operations.iter().map(|op| op.source.clone()));
    let back: HashSet<&String> = target.put_back.iter().collect();
    let all = target.operations.iter().all(|op| back.contains(&op.destination));
    target.undone_by = all.then(|| undo.id.clone());
    target.put_back.sort_unstable();
}

/// Notes on each record what later undos put back. An undo that was itself undone takes that back.
fn mark_undone(records: &mut [Record]) {
    // For each change, the last undo of it, and every file that is back.
    let mut undone: HashMap<String, (String, Vec<String>)> = HashMap::new();
    let of: HashMap<&str, &Record> = records.iter().map(|record| (record.id.as_str(), record)).collect();
    let done = records.iter().rev().filter(|record| record.status == Status::Done && !record.operations.is_empty());
    for undo in done {
        let Some(id) = &undo.undo_of else { continue };
        let (_, put_back) = undone.entry(id.clone()).or_insert_with(|| (undo.id.clone(), Vec::new()));
        put_back.extend(undo.operations.iter().map(|op| op.source.clone()));
        // It undid an undo, so those files are where the first change put them.
        if let Some(first) = of.get(id.as_str()).and_then(|undone| undone.undo_of.as_ref()) {
            let again: HashSet<&String> = undo.operations.iter().map(|op| &op.destination).collect();
            if let Some((_, put_back)) = undone.get_mut(first) {
                put_back.retain(|rel| !again.contains(rel));
            }
        }
    }
    for record in records {
        let Some((by, put_back)) = undone.remove(&record.id) else { continue };
        // Files that weren't where Sorta left them may come back, so they don't count as undone.
        let known: HashSet<&String> = put_back.iter().collect();
        let is_back = |op: &Operation| known.contains(&op.destination);
        record.undone_by = record.operations.iter().all(is_back).then_some(by);
        record.put_back = put_back;
        record.put_back.sort_unstable();
    }
}

/// Reads duplicates again in full, so none goes unless its keeper still has the same content.
fn keep_verified_duplicates(
    plan: &Plan,
    root: &Path,
    operations: Vec<Operation>,
    skipped: &mut Vec<Skipped>,
    job: &Job,
) -> Result<Vec<Operation>> {
    let total = operations.iter().filter(|op| op.is_extra_copy()).count();
    if total == 0 {
        return Ok(operations);
    }
    // The keeper itself may move: that happens later and doesn't change what is in it.
    let leaving: Vec<&String> = operations.iter().filter(|op| op.is_extra_copy()).map(|op| &op.source).collect();
    // The keeper can be in another folder, and is a full path then.
    let going: HashSet<PathBuf> = leaving.into_iter().map(|rel| paths::on_disk(root, rel)).collect();
    let intact = |rel: &str, expected: &Fingerprint| -> Result<bool> {
        match hash_unchanged(&paths::on_disk(root, rel), rel, expected, u64::MAX, job) {
            Ok(hash) => Ok(!hash.is_empty() && hash == expected.sha256),
            Err(e) if e.code == "cancelled" => Err(e),
            Err(_) => Ok(false),
        }
    };
    let groups: HashMap<&str, _> = plan.duplicate_groups.iter().map(|group| (group.id.as_str(), group)).collect();
    let mut keepers: HashMap<&str, bool> = HashMap::new();
    let mut kept = Vec::with_capacity(operations.len());
    let mut done = 0;
    for op in operations {
        if !op.is_extra_copy() {
            kept.push(op);
            continue;
        }
        let group = groups.get(op.group_id.as_str());
        let keeper_ok = match group {
            None => false,
            Some(group) => match keepers.get(group.id.as_str()) {
                Some(ok) => *ok,
                None => {
                    let expected = group.fingerprints.get(&group.keeper);
                    let ok = !going.contains(&paths::on_disk(root, &group.keeper))
                        && expected.is_some_and(|fp| fp.sha256 == op.fingerprint.sha256)
                        && expected.map_or(Ok(false), |fp| intact(&group.keeper, fp))?;
                    keepers.insert(&group.id, ok);
                    ok
                }
            },
        };
        if keeper_ok && intact(&op.source, &op.fingerprint)? {
            kept.push(op);
        } else {
            let reason = t!("it or the copy to keep changed after the preview").to_owned();
            skipped.push(Skipped { path: op.source, reason });
        }
        done += 1;
        job.report(Progress { stage: "checking", completed: done, total });
    }
    if kept.is_empty() {
        return Err(Error::new("stale_plan", t!("the files changed after the preview")).recovery("preview_again"));
    }
    Ok(kept)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Source,
    Stage,
    Destination,
    Lost,
}

/// Whether the file itself leaves the sorted folder, or comes back into it.
fn moves_elsewhere(op: &Operation) -> bool {
    is_elsewhere(&op.source) || is_elsewhere(&op.destination)
}

/// Finds a file that was being moved.
fn locate(root: &Path, op: &Operation, stage: &str, transferred: Option<&Made>) -> Place {
    let is_it = |s: &crate::platform::Stat| if op.folder { s.is_dir() } else { s.is_file() };
    let look = |rel: &str| stat(&paths::on_disk(root, rel)).ok().filter(is_it).map(|s| Fingerprint::from(&s));
    let places =
        [(Place::Stage, look(stage)), (Place::Source, look(&op.source)), (Place::Destination, look(&op.destination))];
    let find = |same: &dyn Fn(&Fingerprint) -> bool| {
        places.iter().find(|(_, found)| found.as_ref().is_some_and(same)).map(|(place, _)| *place)
    };
    find(&|found| op.fingerprint.same_identity(found))
        .or_else(|| {
            let made = transferred?;
            made.untouched(&paths::on_disk(root, &op.destination)).ok()?.then_some(Place::Destination)
        })
        .unwrap_or(Place::Lost)
}

/// Which operations go when. A folder that files leave first moves after them, and undoing that puts the folder
/// back first. Each turn says for every operation whether it is its turn.
fn turns(operations: &[Operation], undo: bool) -> Vec<Vec<bool>> {
    let holds = |folder: &Operation| folder.folder && folder.kind != Kind::Tag;
    let nested: Vec<bool> = operations
        .iter()
        .map(|folder| {
            // Undoing, the files go back into where the folder goes back to.
            let at = if undo { &folder.destination } else { &folder.source };
            holds(folder)
                && operations.iter().any(|file| {
                    let path = if undo { &file.destination } else { &file.source };
                    !file.folder && paths::inside(at, path).is_some()
                })
        })
        .collect();
    if !nested.contains(&true) {
        return vec![vec![true; operations.len()]];
    }
    let rest = nested.iter().map(|nested| !nested).collect();
    if undo { vec![nested, rest] } else { vec![rest, nested] }
}

fn stage_path(id: &str, n: usize) -> String {
    format!("{STAGING}/{id}/{n}")
}

/// How many names a copy tries.
const MOST_COPIES: usize = 1000;

/// The name at which a copy is tried for the `n`th time: `a.pdf`, `a 2.pdf` and so on.
fn copy_name(to: &str, n: usize) -> String {
    if n == 1 {
        return to.to_owned();
    }
    let (stem, ending) = names::split(paths::name(to));
    let end = format!(" {n}{ending}");
    let name = format!("{}{end}", names::shortened(stem, &end));
    paths::parent(to).map_or_else(|| name.clone(), |parent| format!("{}/{name}", parent.trim_end_matches('/')))
}

fn take_back_output(root: &Path, made: &Made, warnings: &mut Vec<String>) {
    let path = paths::on_disk(root, &made.path);
    match made.untouched(&path) {
        Ok(true) => match trash::put(&path) {
            Ok(_) => {}
            Err(e) => warnings.push(format!("{}: {e}", made.path)),
        },
        Ok(false) => warnings.push(format!("{}: {}", made.path, t!("it changed, so it stays"))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => warnings.push(format!("{}: {e}", made.path)),
    }
}

/// The name of the file that a picture is written to before it gets its own. It starts with a dot, so nothing
/// else looks at it.
fn convert_temp(id: &str, n: usize) -> String {
    format!(".sorta-converting-{}-{n}", id.get(..8).unwrap_or(id))
}

/// Copies the file at `from` to `to`, or to a free name next to it. Nothing is copied if the same file is
/// already there.
fn copy_file(
    root: &Path,
    from: &str,
    to: &str,
    leaving: &HashSet<String>,
    remember: impl Fn(&Made) -> io::Result<()>,
) -> std::result::Result<Option<Made>, String> {
    let failed = |e: io::Error| t!("couldn't copy it: {error}", error = describe(&e));
    let source = paths::on_disk(root, from);
    let blocked =
        if is_elsewhere(to) { elsewhere::blocked_parent(to) } else { blocked_parent(root, to, &mut HashMap::new()) };
    if let Some(folder) = blocked {
        return Err(t!("couldn't copy it: {folder} is not a normal folder", folder = folder));
    }
    let parent = paths::parent(to);
    let folders: Vec<String> = paths::ancestors(parent.unwrap_or_default())
        .filter(|folder| stat(&paths::on_disk(root, folder)).is_err())
        .map(str::to_owned)
        .collect();
    let holder = parent.map_or_else(|| root.to_owned(), |parent| paths::on_disk(root, parent));
    std::fs::create_dir_all(holder).map_err(failed)?;
    for n in 1..MOST_COPIES {
        let rel = copy_name(to, n);
        let path = paths::on_disk(root, &rel);
        match elsewhere::copy_new(&source, &path, |part| {
            let mut made = Made::of(part, rel.clone())?;
            made.folders.clone_from(&folders);
            remember(&made)?;
            Ok(made)
        }) {
            Ok(made) => return Ok(Some(made)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                // A backup must survive this batch. Do not count a link, the source
                // itself, or another file about to be trashed as a successful copy.
                if !leaving.contains(&paths::collision_key(&rel))
                    && stat(&path).is_ok_and(|other| {
                        other.is_file()
                            && stat(&source).is_ok_and(|src| (src.device, src.inode) != (other.device, other.inode))
                    })
                    && elsewhere::same_content(&source, &path).unwrap_or(false)
                {
                    return Ok(None);
                }
            }
            Err(e) => return Err(failed(e)),
        }
    }
    Err(t!("couldn't copy it: too many files have its name").into())
}

fn move_file(root: &Path, from: &str, to: &str) -> io::Result<()> {
    move_with_receipt(root, from, to, |_| Ok(()))
}

fn move_with_receipt(
    root: &Path,
    from: &str,
    to: &str,
    remember: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    if let Some(parent) = paths::parent(to) {
        std::fs::create_dir_all(paths::on_disk(root, parent))?;
    }
    let (old, new) = (paths::on_disk(root, from), paths::on_disk(root, to));
    match rename_new(&old, &new) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices && (is_elsewhere(from) || is_elsewhere(to)) => {
            elsewhere::move_across(&old, &new, remember)
        }
        result => result,
    }
}

/// Paths in a plan are inside its folder, or written in full.
fn validate(path: &str) -> Result<()> {
    if is_elsewhere(path) && elsewhere::tidy(path).as_deref() == Some(path) && !path.starts_with('~') {
        return Ok(());
    }
    paths::validate(path)
}

fn missing_folders(root: &Path, operations: &[Operation]) -> Vec<String> {
    let mut missing = BTreeSet::new();
    let zips = operations.iter().filter(|op| !op.zip.is_empty() && op.trashed.is_empty()).map(|op| &op.zip);
    for folder in zips.filter_map(|zip| paths::parent(zip)).flat_map(paths::ancestors) {
        if !folder.is_empty() && stat(&paths::on_disk(root, folder)).is_err() {
            missing.insert(folder.to_owned());
        }
    }
    // A file that comes out of the Trash has its place in `trashed`, and may need a folder again.
    for op in operations.iter().filter(|op| !op.kind.stays_put() || !op.trashed.is_empty()) {
        let folders = paths::parent(&op.destination).into_iter().flat_map(paths::ancestors);
        for folder in folders.filter(|folder| !folder.is_empty()) {
            if !missing.contains(folder) && stat(&paths::on_disk(root, folder)).is_err() {
                missing.insert(folder.to_owned());
            }
        }
    }
    missing.into_iter().collect()
}

/// The name of the file that a zip is written to before it gets its own.
fn pack_temp(zip: &Path, id: &str) -> PathBuf {
    zip.with_file_name(format!(".sorta-packing-{}", id.get(..8).unwrap_or(id)))
}

/// Gives each file that goes into a zip a name that is free in it, and notes what is in the file. One whose zip
/// can't be read gets no name, and stays.
fn name_entries(root: &Path, operations: &mut [Operation], job: &Job) -> Result<()> {
    let mut taken: HashMap<String, Option<HashSet<String>>> = HashMap::new();
    for op in operations.iter_mut().filter(|op| !op.zip.is_empty()) {
        job.check()?;
        op.created_zip = matches!(stat(&paths::on_disk(root, &op.zip)), Err(e) if e.kind() == io::ErrorKind::NotFound);
        let names = taken.entry(op.zip.clone()).or_insert_with(|| pack::names(&paths::on_disk(root, &op.zip)).ok());
        let Some(names) = names else { continue };
        op.entry = pack::free_name(names, paths::name(&op.source));
    }
    Ok(())
}

fn zip_has(root: &Path, op: &Operation) -> bool {
    pack::is_fine(&op.zip)
        && pack::holds(&paths::on_disk(root, &op.zip), &op.entry, &op.fingerprint.sha256, op.fingerprint.size)
}

/// Brings back a file that is only in its zip now.
fn out_of_zip(plan_id: &str, op: &Operation) -> Operation {
    Operation {
        id: operation_id(plan_id, Kind::Trash, &op.destination, &op.source),
        source: op.destination.clone(),
        destination: op.source.clone(),
        reason: t!("Back to where it was").into(),
        tags: Vec::new(),
        untag: Vec::new(),
        copy: String::new(),
        ..op.clone()
    }
}

fn zip_receipt(zip: &str) -> String {
    format!("{}.zip", crate::hash::sha256(zip.as_bytes()))
}

fn content_matches(path: &Path, op: &Operation) -> bool {
    !op.fingerprint.sha256.is_empty()
        && hash_unchanged(path, &op.source, &op.fingerprint, u64::MAX, &Job::default())
            .is_ok_and(|hash| hash == op.fingerprint.sha256)
}

/// Takes out of zips what an interrupted change put into them, as far as the files are still where they were.
fn take_back_packed(root: &Path, record: &mut Record, receipts: &Path) {
    let mut zips: BTreeMap<&str, Vec<&Operation>> = BTreeMap::new();
    for op in record.operations.iter().filter(|op| !op.zip.is_empty() && pack::is_fine(&op.zip)) {
        zips.entry(&op.zip).or_default().push(op);
    }
    for (name, ops) in zips {
        let zip = paths::on_disk(root, name);
        let temp = pack_temp(&zip, &record.id);
        let _ = std::fs::remove_file(&temp);
        if stat(&zip).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
            continue;
        }
        let owned =
            recorded::<Made>(receipts, &zip_receipt(name)).is_some_and(|made| made.untouched(&zip).unwrap_or(false));
        if !owned {
            if ops.iter().any(|op| zip_has(root, op)) {
                record.warnings.push(format!("{name}: {}", t!("it changed, so it stays")));
            }
            continue;
        }
        let mut files = Vec::new();
        for op in &ops {
            let source = paths::on_disk(root, &op.source);
            if content_matches(&source, op) {
                files.push((op.entry.as_str(), op.fingerprint.sha256.as_str(), op.fingerprint.size));
            } else if !stat(&source).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
                record
                    .warnings
                    .push(t!("kept the copy at {path} because the original could not be verified", path = name));
            }
        }
        if !files.is_empty()
            && let Err(e) = pack::remove(&zip, &files, &temp, ops[0].created_zip)
        {
            record.warnings.push(format!("{name}: {e}"));
        }
    }
}

/// Removes the folders that are empty, deepest first.
fn remove_empty(root: &Path, folders: &[String]) {
    for rel in folders.iter().rev() {
        // This fails for a folder with something in it, which is what we want.
        let _ = std::fs::remove_dir(paths::on_disk(root, rel));
    }
}

/// Removes what is left of a copied folder once its files are gone: empty folders, and what the system puts in them.
fn remove_emptied_copies(root: &Path, copies: &[FolderCopy], moved: &[Operation]) {
    let mut folders = BTreeSet::new();
    for copy in copies {
        let inside = moved.iter().filter_map(|op| paths::parent(&op.source));
        for folder in inside.filter(|folder| paths::inside(&copy.folder, folder).is_some()) {
            folders.extend(paths::ancestors(folder).filter(|one| paths::inside(&copy.folder, one).is_some()));
        }
    }
    // In reverse order, a folder comes after what is in it.
    for folder in folders.into_iter().rev() {
        let path = paths::on_disk(root, folder);
        let Ok(entries) = std::fs::read_dir(&path).and_then(|entries| entries.collect::<io::Result<Vec<_>>>()) else {
            continue;
        };
        let litter = |entry: &std::fs::DirEntry| {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            [".ds_store", "thumbs.db", "desktop.ini"].contains(&name.as_str())
        };
        if entries.iter().all(litter) {
            for entry in entries {
                let _ = std::fs::remove_file(entry.path());
            }
            let _ = std::fs::remove_dir(path);
        }
    }
}

fn remove_staging(root: &Path, id: &str) {
    for rel in [format!("{STAGING}/{id}"), STAGING.to_owned(), paths::RESERVED.to_owned()] {
        let _ = std::fs::remove_dir(paths::on_disk(root, &rel));
    }
}

#[derive(Serialize, Deserialize)]
struct Tagged {
    file: Fingerprint,
    added: Vec<String>,
    removed: Vec<String>,
}

fn receipt(dir: &Path, name: &str, value: &impl Serialize) -> io::Result<()> {
    let data = serde_json::to_vec(value)?;
    write_atomic(&dir.join(name), &data)?;
    sync_folder(dir);
    Ok(())
}

fn recorded<T: serde::de::DeserializeOwned>(dir: &Path, name: &str) -> Option<T> {
    serde_json::from_slice(&std::fs::read(dir.join(name)).ok()?).ok()
}

struct Mover<'a> {
    destinations: &'a BTreeMap<String, Fingerprint>,
    receipts: PathBuf,
    root: PathBuf,
    record: &'a Record,
    step: &'a dyn Fn(&str) -> Result<()>,
    parents: HashMap<String, bool>,
    /// By operation. `None` means it moved.
    failures: Vec<Option<String>>,
    /// Where files are in the Trash, by operation.
    trashed: HashMap<usize, String>,
    copied: HashMap<usize, Made>,
    /// The new pictures, by operation, with what the disk says about each.
    converted: HashMap<usize, (Made, Fingerprint)>,
    /// The tags that were put on and taken off, by operation.
    tagged: HashMap<usize, (Vec<String>, Vec<String>)>,
    /// The operations whose file is in its zip.
    packed: HashSet<usize>,
    notes: Vec<Skipped>,
    done: usize,
    /// The operations whose turn it is.
    turn: Vec<bool>,
}

impl<'a> Mover<'a> {
    fn new(
        record: &'a Record,
        step: &'a dyn Fn(&str) -> Result<()>,
        receipts: PathBuf,
        destinations: &'a BTreeMap<String, Fingerprint>,
    ) -> Self {
        Mover {
            destinations,
            receipts,
            root: PathBuf::from(&record.root),
            record,
            step,
            parents: HashMap::new(),
            failures: vec![None; record.operations.len()],
            trashed: HashMap::new(),
            copied: HashMap::new(),
            converted: HashMap::new(),
            tagged: HashMap::new(),
            packed: HashSet::new(),
            turn: Vec::new(),
            notes: Vec::new(),
            done: 0,
        }
    }

    /// Keeps files together that belong together. If one of them can't go, such as a photo that changed after the
    /// preview, its video stays too. What goes back when undoing goes one by one.
    fn check_sets(&mut self) {
        let operations = &self.record.operations;
        if self.record.undo_of.is_some() || operations.iter().all(|op| op.with.is_empty()) {
            return;
        }
        let mut sets: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (n, op) in operations.iter().enumerate().filter(|(_, op)| !op.folder) {
            sets.entry(op.set(false)).or_default().push(n);
        }
        let leaving: HashSet<_> = operations.iter().map(|op| paths::collision_key(&op.source)).collect();
        for set in sets.into_values().filter(|set| set.len() > 1) {
            let reasons = set.iter().map(|&n| {
                let to = &operations[n].destination;
                let taken = !operations[n].kind.stays_put()
                    && !leaving.contains(&paths::collision_key(to))
                    && stat(&paths::on_disk(&self.root, to)).is_ok();
                match self.check(n) {
                    Ok(()) => taken.then(|| t!("{path} already exists", path = to)),
                    Err(Failure::File(reason)) => Some(reason),
                    Err(Failure::Stop(error)) => Some(error.to_string()),
                }
            });
            let reasons: Vec<Option<String>> = reasons.collect();
            if reasons.iter().all(Option::is_none) {
                continue;
            }
            for (n, reason) in set.into_iter().zip(reasons) {
                let because = || t!("a file that belongs with it can't move").into();
                self.failures[n] = Some(reason.unwrap_or_else(because));
            }
        }
    }

    fn run(&mut self, job: &Job) -> Result<()> {
        let operations = &self.record.operations;
        // A file steps aside first if its name is where another file is going. That covers swaps,
        // and changing only the case of a name on a disk that ignores case.
        // A picture to convert doesn't move: a new file is written where it goes.
        let goes = |n: &usize| {
            let op = &operations[*n];
            self.turn[*n] && self.failures[*n].is_none() && !op.kind.stays_put() && op.convert.is_empty()
        };
        let moves = (0..operations.len()).filter(goes);
        let wanted: HashSet<_> = moves.clone().map(|n| paths::collision_key(&operations[n].destination)).collect();
        let (aside, direct): (Vec<_>, Vec<_>) =
            moves.partition(|n| wanted.contains(&paths::collision_key(&operations[*n].source)));

        for &n in &aside {
            job.check()?;
            self.check(n)
                .and_then(|()| self.relocate(&operations[n].source, &stage_path(&self.record.id, n)))
                .or_else(|e| match e {
                    Failure::File(reason) => {
                        self.failures[n] = Some(reason);
                        Ok(())
                    }
                    Failure::Stop(e) => Err(e),
                })?;
        }
        for n in direct {
            job.check()?;
            match self.check(n).and_then(|()| self.place(n, &operations[n].source)) {
                Ok(()) => {}
                Err(Failure::File(reason)) => self.failures[n] = Some(reason),
                Err(Failure::Stop(e)) => return Err(e),
            }
            self.report(job);
        }
        for n in aside {
            job.check()?;
            if self.failures[n].is_none() {
                self.place(n, &stage_path(&self.record.id, n)).map_err(|e| match e {
                    // Its old name may be taken by now, so only putting everything back is safe.
                    Failure::File(reason) => Error::new("move_failed", format!("{}: {reason}", operations[n].source))
                        .recovery("preview_again"),
                    Failure::Stop(e) => e,
                })?;
            }
            self.report(job);
        }
        Ok(())
    }

    /// Writes the pictures that rules convert, and moves the first ones to the Trash. Cancelling leaves the rest
    /// as they are.
    fn convert(&mut self, job: &Job) -> Result<()> {
        let record = self.record;
        for (n, op) in record.operations.iter().enumerate().filter(|(_, op)| !op.convert.is_empty()) {
            if !self.turn[n] || self.failures[n].is_some() {
                continue;
            }
            job.report(Progress { stage: "converting", completed: self.done, total: record.operations.len() });
            let result = match job.check() {
                Err(_) => Err(Failure::File(t!("you stopped before its turn").into())),
                Ok(()) => self.convert_one(n, op),
            };
            match result {
                Ok(()) => {}
                Err(Failure::File(reason)) => self.failures[n] = Some(reason),
                Err(Failure::Stop(e)) => return Err(e),
            }
            self.report(job);
        }
        Ok(())
    }

    fn convert_one(&mut self, n: usize, op: &Operation) -> std::result::Result<(), Failure> {
        let failed = |reason: String| Failure::File(t!("couldn't convert it: {error}", error = reason));
        let format = sorta_convert::Format::parse(&op.convert).ok_or_else(|| failed(op.convert.clone()))?;
        self.check(n)?;
        if let Some(folder) = blocked_parent(&self.root, &op.destination, &mut self.parents) {
            return Err(Failure::File(t!("{folder} is not a normal folder", folder = folder)));
        }
        let from = paths::on_disk(&self.root, &op.source);
        let to = paths::on_disk(&self.root, &op.destination);
        (self.step)("before convert").map_err(Failure::Stop)?;
        elsewhere::check_destination(self.destinations, &op.destination).map_err(Failure::Stop)?;
        to.parent().map_or(Ok(()), std::fs::create_dir_all).map_err(|e| failed(describe(&e)))?;
        let output = convert::write(&from, &to, format, &convert_temp(&self.record.id, n), |temp| {
            let made = Made::of(temp, op.destination.clone())?;
            receipt(&self.receipts, &format!("{n}.converted"), &made)?;
            Ok(made)
        })
        .map_err(|e| match e {
            convert::Error::Unreadable(reason) => failed(reason),
            convert::Error::Disk(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                Failure::File(t!("{path} already exists", path = op.destination))
            }
            convert::Error::Disk(e) => failed(describe(&e)),
        })?;
        (self.step)("after convert").map_err(Failure::Stop)?;
        if !output.untouched(&to).unwrap_or(false) {
            return Err(failed(t!("it changed, so it stays").into()));
        }
        // A large picture takes a while, and someone may have saved over the first one in the meantime. The new
        // one is then of the old content, so it goes and the first one stays.
        if let Err(changed) = self.check(n) {
            let _ = std::fs::remove_file(&to);
            return Err(changed);
        }
        let made = stat(&to).map(|found| (output, found));
        // The first picture only leaves once the new one is there, and only to where it can come back from.
        match made.and_then(|made| Ok((made, trash::put(&from)?))) {
            Ok(((made, found), place)) => {
                self.converted.insert(n, (made, (&found).into()));
                self.trashed.insert(n, place.and_then(|place| place.to_str().map(str::to_owned)).unwrap_or_default());
            }
            Err(e) => {
                if let Some(made) = recorded::<Made>(&self.receipts, &format!("{n}.converted"))
                    && made.untouched(&to).unwrap_or(false)
                {
                    let _ = std::fs::remove_file(&to);
                }
                return Err(failed(describe(&e)));
            }
        }
        (self.step)("after trash").map_err(Failure::Stop)
    }

    /// Puts Finder tags on files, or takes them off again to undo that.
    fn tag(&mut self, job: &Job) -> Result<()> {
        for (n, op) in self.record.operations.iter().enumerate() {
            let only = op.kind == Kind::Tag;
            if !self.turn[n] || self.failures[n].is_some() || op.tags.is_empty() && op.untag.is_empty() && !only {
                continue;
            }
            job.check()?;
            let checked = if only { self.check(n) } else { Ok(()) };
            let result = match checked {
                Ok(()) => {
                    (self.step)("before tag")?;
                    let path = paths::on_disk(&self.root, &op.destination);
                    let change = |tags: &[String], add| match tags {
                        [] => Ok(Vec::new()),
                        tags => change_tags(&path, tags, add),
                    };
                    let changed = (|| -> io::Result<_> {
                        let file = Fingerprint::from(&stat(&path)?);
                        let added = change(&op.tags, true)?;
                        let removed = match change(&op.untag, false) {
                            Ok(removed) => removed,
                            Err(error) => {
                                let _ = change(&added, false);
                                return Err(error);
                            }
                        };
                        let tags = Tagged { file, added, removed };
                        if let Err(error) = receipt(&self.receipts, &format!("{n}.tags"), &tags) {
                            let _ = change(&tags.added, false);
                            let _ = change(&tags.removed, true);
                            return Err(error);
                        }
                        Ok((tags.added, tags.removed))
                    })();
                    let changed = changed.map_err(|e| t!("couldn't tag it: {error}", error = e));
                    (self.step)("after tag")?;
                    changed
                }
                Err(Failure::File(reason)) => Err(reason),
                Err(Failure::Stop(e)) => return Err(e),
            };
            match result {
                Ok((added, removed)) if only && added.is_empty() && removed.is_empty() => {
                    self.failures[n] = Some(match op.tags.is_empty() {
                        true => t!("it doesn't have the tag").into(),
                        false => t!("it has the tag already").into(),
                    });
                }
                Ok(changed) => _ = self.tagged.insert(n, changed),
                Err(reason) if only => self.failures[n] = Some(reason),
                Err(reason) => self.notes.push(Skipped { path: op.destination.clone(), reason }),
            }
            if only {
                self.report(job);
            }
        }
        Ok(())
    }

    /// Puts files into the zips of their rules. They go to the Trash after that. One whose zip can't be written
    /// stays where it is.
    fn pack(&mut self, job: &Job) -> Result<()> {
        if self.record.undo_of.is_some() {
            return Ok(());
        }
        let record = self.record;
        let mut zips: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (n, op) in record.operations.iter().enumerate().filter(|(_, op)| !op.zip.is_empty()) {
            if self.turn[n] && self.failures[n].is_none() {
                zips.entry(&op.zip).or_default().push(n);
            }
        }
        for (zip, turn) in zips {
            if job.check().is_err() {
                turn.iter().for_each(|&n| self.failures[n] = Some(t!("you stopped before its turn").into()));
                continue;
            }
            job.report(Progress { stage: "compressing", completed: self.done, total: record.operations.len() });
            let mut files = Vec::new();
            let mut ready = Vec::new();
            for n in turn {
                let op = &record.operations[n];
                match self.check(n) {
                    Ok(()) if !op.entry.is_empty() => {
                        files.push(pack::Packing {
                            from: paths::on_disk(&self.root, &op.source),
                            entry: op.entry.clone(),
                            sha256: op.fingerprint.sha256.clone(),
                            mod_time: op.fingerprint.mod_time,
                        });
                        ready.push(n);
                    }
                    Ok(()) => self.failures[n] = Some(t!("its zip can't be read").into()),
                    Err(Failure::File(reason)) => self.failures[n] = Some(reason),
                    Err(Failure::Stop(e)) => return Err(e),
                }
            }
            if files.is_empty() {
                continue;
            }
            let written = match blocked_parent(&self.root, zip, &mut self.parents) {
                Some(folder) => Err(t!("{folder} is not a normal folder", folder = folder)),
                // A link may have appeared since the preview.
                None if crate::places::is_trusted(&paths::on_disk(&self.root, zip)) => {
                    Err(crate::places::reason(&crate::shown(zip)))
                }
                None => {
                    (self.step)("before pack")?;
                    let path = paths::on_disk(&self.root, zip);
                    let made = elsewhere::check_destination(self.destinations, zip)
                        .map_err(io::Error::other)
                        .and_then(|()| path.parent().map_or(Ok(()), std::fs::create_dir_all));
                    let written = made.and_then(|()| {
                        pack::add(
                            &path,
                            &files,
                            &pack_temp(&path, &record.id),
                            record.operations[ready[0]].created_zip,
                            |temp| receipt(&self.receipts, &zip_receipt(zip), &Made::of(temp, zip.to_owned())?),
                        )
                    });
                    (self.step)("after pack")?;
                    written.map_err(|e| t!("couldn't compress it: {error}", error = describe(&e)))
                }
            };
            match written {
                Ok(()) => self.packed.extend(ready),
                Err(reason) => ready.into_iter().for_each(|n| self.failures[n] = Some(reason.clone())),
            }
        }
        Ok(())
    }

    /// Takes out of zips what didn't go to the Trash after all, and what an undo brought back.
    fn unpack(&mut self) {
        let undo = self.record.undo_of.is_some();
        let mut zips: BTreeMap<&str, Vec<(&str, &str, u64)>> = BTreeMap::new();
        for (n, op) in self.record.operations.iter().enumerate().filter(|(_, op)| !op.zip.is_empty()) {
            let goes = match undo {
                true => self.failures[n].is_none(),
                false => {
                    self.failures[n].is_some()
                        && self.packed.contains(&n)
                        && content_matches(&paths::on_disk(&self.root, &op.source), op)
                }
            };
            if self.turn[n] && goes && pack::is_fine(&op.zip) {
                zips.entry(&op.zip).or_default().push((&op.entry, &op.fingerprint.sha256, op.fingerprint.size));
            }
        }
        for (zip, files) in zips {
            let path = paths::on_disk(&self.root, zip);
            let created = self.record.operations.iter().any(|op| op.zip == zip && op.created_zip);
            if let Err(e) = pack::remove(&path, &files, &pack_temp(&path, &self.record.id), created) {
                self.notes.push(Skipped { path: zip.to_owned(), reason: describe(&e) });
            }
        }
    }

    /// Moves files to the Trash, or out of it to undo that. Cancelling leaves the rest where it is.
    fn trash(&mut self, job: &Job) -> Result<()> {
        for (n, op) in self.record.operations.iter().enumerate().filter(|(_, op)| op.kind == Kind::Trash) {
            // A file whose copy failed stays.
            if !self.turn[n] || self.failures[n].is_some() {
                continue;
            }
            let result = match job.check() {
                Err(_) => Err(Failure::File(t!("you stopped before its turn").into())),
                Ok(()) => self.trash_one(n, op),
            };
            match result {
                Ok(()) => {}
                Err(Failure::File(reason)) => self.failures[n] = Some(reason),
                Err(Failure::Stop(e)) => return Err(e),
            }
            self.report(job);
        }
        Ok(())
    }

    fn trash_one(&mut self, n: usize, op: &Operation) -> std::result::Result<(), Failure> {
        (self.step)("before trash").map_err(Failure::Stop)?;
        let zipped = !op.zip.is_empty();
        if zipped && self.record.undo_of.is_none() || !zipped && op.trashed.is_empty() {
            self.check(n)?;
            let place = trash::put(&paths::on_disk(&self.root, &op.source));
            let place = place.map_err(|e| Failure::File(describe(&e)))?;
            self.trashed.insert(n, place.and_then(|place| place.to_str().map(str::to_owned)).unwrap_or_default());
        } else {
            let from = Path::new(&op.trashed);
            let same = |found: &Fingerprint| {
                if op.folder { op.fingerprint.inode == found.inode } else { op.fingerprint.same_metadata(found) }
            };
            let there = !op.trashed.is_empty() && stat(from).is_ok_and(|found| same(&(&found).into()));
            if !there && !(zipped && zip_has(&self.root, op)) {
                return Err(Failure::File(t!("it changed after the preview").into()));
            }
            if let Some(folder) = blocked_parent(&self.root, &op.destination, &mut HashMap::new()) {
                return Err(Failure::File(t!("{folder} is not a normal folder", folder = folder)));
            }
            let to = paths::on_disk(&self.root, &op.destination);
            let back = to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| {
                let zip = || paths::on_disk(&self.root, &op.zip);
                let (sha256, time) = (&op.fingerprint.sha256, op.fingerprint.mod_time);
                match there.then(|| trash::take_back(from, &to)) {
                    Some(Ok(())) => Ok(()),
                    Some(Err(e)) if !zipped || e.kind() == io::ErrorKind::AlreadyExists => Err(e),
                    _ => pack::extract(&zip(), &op.entry, &to, (sha256, op.fingerprint.size), time),
                }
            });
            back.map_err(|e| {
                Failure::File(match e.kind() {
                    io::ErrorKind::AlreadyExists => t!("another file now has its old name").into(),
                    io::ErrorKind::PermissionDenied => {
                        t!("it is in the Trash, and only you can put it back from there").into()
                    }
                    _ => describe(&e),
                })
            })?;
        }
        (self.step)("after trash").map_err(Failure::Stop)
    }

    /// Makes the copies that rules ask for. A file for the Trash stays if that fails.
    fn copy(&mut self, job: &Job) {
        if self.record.undo_of.is_some() || self.record.operations.iter().all(|op| op.copy.is_empty()) {
            return;
        }
        let leaving = self
            .record
            .operations
            .iter()
            .filter(|op| op.kind == Kind::Trash)
            .map(|op| paths::collision_key(&op.source))
            .collect();
        for (n, op) in self.record.operations.iter().enumerate().filter(|(_, op)| !op.copy.is_empty()) {
            if !self.turn[n] || self.failures[n].is_some() || job.check().is_err() {
                continue;
            }
            job.report(Progress { stage: "copying", completed: 0, total: 0 });
            let at = if op.kind == Kind::Trash { &op.source } else { &op.destination };
            let copy = || {
                copy_file(&self.root, at, &op.copy, &leaving, |made| {
                    receipt(&self.receipts, &format!("{n}.copy"), made)
                })
            };
            match elsewhere::check_destination(self.destinations, &op.copy)
                .map_err(|e| e.to_string())
                .and_then(|()| copy())
            {
                Ok(Some(made)) => {
                    self.copied.insert(n, made);
                }
                Ok(None) => {}
                Err(reason) if op.kind == Kind::Trash => self.failures[n] = Some(reason),
                Err(reason) => self.notes.push(Skipped { path: at.clone(), reason }),
            }
        }
    }

    /// Undo sends copies to the Trash, unless someone changed them since.
    fn take_back_made(&mut self) {
        if self.record.undo_of.is_none() {
            return;
        }
        let mut folders = BTreeSet::new();
        for (n, op) in self.record.operations.iter().enumerate() {
            if self.failures[n].is_some() {
                continue;
            }
            for made in [&op.copied, &op.converted].into_iter().flatten() {
                let path = paths::on_disk(&self.root, &made.path);
                // One that was moved or deleted is left to whoever did that.
                let known = is_elsewhere(&made.path) || paths::validate(&made.path).is_ok();
                if !known || stat(&path).is_err() {
                    continue;
                }
                let reason = match made.untouched(&path) {
                    Ok(true) => trash::put(&path).err().map(|e| describe(&e)),
                    Ok(false) => Some(t!("it changed, so it stays").into()),
                    Err(e) => Some(describe(&e)),
                };
                match reason {
                    Some(reason) => self.notes.push(Skipped { path: made.path.clone(), reason }),
                    None => folders.extend(made.folders.iter().cloned()),
                }
            }
        }
        // Only the first copy into a folder knows that Sorta made it, and the others are in there until now.
        remove_empty(&self.root, &folders.into_iter().collect::<Vec<_>>());
    }

    fn report(&mut self, job: &Job) {
        self.done += 1;
        job.report(Progress { stage: "moving", completed: self.done, total: self.record.operations.len() });
    }

    /// Makes sure the file is still the one in the preview.
    fn check(&self, n: usize) -> std::result::Result<(), Failure> {
        let op = &self.record.operations[n];
        let path = paths::on_disk(&self.root, &op.source);
        match stat(&path) {
            // Undoing takes a folder back as it is now. Otherwise nothing in it may have changed.
            Ok(found) if op.folder && found.is_dir() && op.fingerprint.same_object(&(&found).into()) => {
                if self.record.undo_of.is_none() {
                    // Files that a rule above the folder's took have left by now.
                    let except = folders::leaving(self.record.operations.iter(), &op.source);
                    let stayed = self.record.operations.iter().zip(&self.failures).find_map(|(file, failure)| {
                        let reason = failure.as_ref().filter(|_| except.contains(&file.source))?;
                        Some(format!("{}: {reason}", file.source))
                    });
                    if let Some(reason) = stayed {
                        return Err(Failure::File(reason));
                    }
                    let inside =
                        folders::survey(&path, &op.source, None, &except, &Job::default()).map_err(Failure::Stop)?;
                    if inside.stays.is_some() || inside.digest != op.fingerprint.sha256 {
                        return Err(Failure::File(t!("something in it changed after the preview").into()));
                    }
                }
            }
            Ok(found)
                if !op.folder
                    && found.is_file()
                    && op.fingerprint.same_metadata(&(&found).into())
                    && (self.record.undo_of.is_some()
                        || (op.kind != Kind::Trash && op.convert.is_empty())
                        || content_matches(&path, op)) => {}
            Ok(_) => return Err(Failure::File(t!("it changed after the preview").into())),
            Err(e) => return Err(Failure::File(describe(&e))),
        }
        match blocked_parent(&self.root, &op.source, &mut HashMap::new()) {
            Some(folder) => Err(Failure::File(t!("{folder} is no longer a normal folder", folder = folder))),
            None => Ok(()),
        }
    }

    fn place(&mut self, n: usize, from: &str) -> std::result::Result<(), Failure> {
        let to = &self.record.operations[n].destination;
        if let Some(folder) = blocked_parent(&self.root, to, &mut self.parents) {
            return Err(Failure::File(t!("{folder} is not a normal folder", folder = folder)));
        }
        self.relocate(from, to)
    }

    fn relocate(&self, from: &str, to: &str) -> std::result::Result<(), Failure> {
        (self.step)("before move").map_err(Failure::Stop)?;
        elsewhere::check_destination(self.destinations, to).map_err(Failure::Stop)?;
        match move_with_receipt(&self.root, from, to, |part| {
            receipt(&self.receipts, &crate::hash::sha256(to.as_bytes()), &Made::of(part, to.to_owned())?)
        }) {
            Ok(()) => (self.step)("after move").map_err(Failure::Stop),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                Err(Failure::File(t!("{path} already exists", path = to)))
            }
            Err(e) => Err(Failure::File(describe(&e))),
        }
    }

    fn outcome(mut self) -> (Vec<Operation>, Vec<Skipped>, Vec<Skipped>) {
        let mut moved = Vec::new();
        let mut skipped = Vec::new();
        for (n, (op, failure)) in self.record.operations.iter().zip(self.failures).enumerate() {
            match failure {
                None => {
                    let trashed = self.trashed.remove(&n).unwrap_or_else(|| op.trashed.clone());
                    let copied = self.copied.remove(&n).or_else(|| op.copied.clone());
                    let (tags, untag) = self.tagged.remove(&n).unwrap_or_default();
                    let mut op = Operation { trashed, copied, tags, untag, ..op.clone() };
                    if let Some((made, print)) = self.converted.remove(&n) {
                        op.converted = Some(made);
                        op.original = Some(std::mem::replace(&mut op.fingerprint, print));
                        op.size = op.fingerprint.size;
                    }
                    // On another disk it is a new file, which undo and history have to know.
                    // So is one that came out of a zip.
                    if (op.goes_elsewhere() || self.record.undo_of.is_some() && !op.zip.is_empty())
                        && let Ok(found) = stat(&paths::on_disk(&self.root, &op.destination))
                        && found.device != op.fingerprint.device
                    {
                        let sha256 = std::mem::take(&mut op.fingerprint.sha256);
                        op.fingerprint = Fingerprint { sha256, ..(&found).into() };
                    }
                    moved.push(op);
                }
                Some(reason) => skipped.push(Skipped { path: op.source.clone(), reason }),
            }
        }
        (moved, skipped, self.notes)
    }
}

enum Failure {
    /// Only this file is affected.
    File(String),
    Stop(Error),
}

fn describe(e: &io::Error) -> String {
    const SHARING_VIOLATION: i32 = 32;
    match e.kind() {
        io::ErrorKind::NotFound => t!("it is no longer there").into(),
        io::ErrorKind::PermissionDenied => t!("you don't have permission to move it").into(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => t!("the disk is full").into(),
        io::ErrorKind::ReadOnlyFilesystem => t!("this disk can only be read").into(),
        _ if cfg!(windows) && e.raw_os_error() == Some(SHARING_VIOLATION) => t!("it is open in another app").into(),
        _ => e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::case::Case;
    use crate::names::Recipe;
    use crate::{Request, Rules};

    struct Bench {
        _temp: tempfile::TempDir,
        root: PathBuf,
        sorta: Sorta,
    }

    const RULES: &str = "rules:\n  - {folder: Docs/Text, keywords: [.txt]}\n  - {folder: Pics, keywords: [.png]}";

    impl Bench {
        fn new(files: &[(&str, &str)]) -> Self {
            let temp = tempfile::tempdir().unwrap();
            let root = dunce::canonicalize(temp.path()).unwrap().join("root");
            for (rel, text) in files {
                let path = root.join(rel);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            let sorta = Sorta::new(temp.path().join("data"));
            Bench { _temp: temp, root, sorta }
        }

        fn request(&self) -> Request {
            Request { root: self.root.clone(), rules: Rules::Text(RULES.into()), max_depth: 9, ..Request::default() }
        }

        fn sort(&self) -> Plan {
            self.sorta.plan_sort(&self.request(), &Job::default()).unwrap()
        }

        fn apply(&self, plan: &Plan) -> Result<Record> {
            self.sorta.apply(plan, None, &Job::default())
        }

        /// Every file and folder, with file contents.
        fn tree(&self) -> BTreeMap<String, Option<String>> {
            fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Option<String>>) {
                for entry in std::fs::read_dir(dir).unwrap() {
                    let path = entry.unwrap().path();
                    // A Mac keeps notes about a file next to it on disks such as exFAT.
                    if path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("._")) {
                        continue;
                    }
                    let rel = path.strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/");
                    if path.is_dir() {
                        out.insert(rel, None);
                        walk(root, &path, out);
                    } else {
                        out.insert(rel, Some(std::fs::read_to_string(&path).unwrap()));
                    }
                }
            }
            let mut out = BTreeMap::new();
            walk(&self.root, &self.root, &mut out);
            out
        }

        fn files(&self) -> Vec<String> {
            self.tree().into_iter().filter(|(_, text)| text.is_some()).map(|(rel, _)| rel).collect()
        }
    }

    #[test]
    fn a_record_keeps_the_rule_that_moved_each_file() {
        let t = Bench::new(&[("a.png", "a"), ("b.txt", "b"), ("c.none", "c")]);
        let plan = t.sorta.plan_sort(&Request { rules: Rules::Text(RULES.into()), ..t.request() }, &Job::default());
        let done = t.apply(&plan.unwrap()).unwrap();
        let record = t.sorta.records(None).unwrap().into_iter().find(|record| record.id == done.id).unwrap();
        let by = |op: &Operation| crate::rule_behind(&record.rules, &record.operations, op).map(|rule| rule.folder);
        let found: Vec<_> = record.operations.iter().map(|op| (op.source.as_str(), by(op))).collect();
        assert_eq!(found, [("a.png", Some("Pics".to_owned())), ("b.txt", Some("Docs/Text".to_owned()))]);
        assert_eq!(record.rules.len(), 2);
    }

    #[test]
    fn a_clock_that_was_set_back_leaves_the_order_of_changes() {
        let b = Bench::new(&[("a.txt", "a")]);
        let first = b.apply(&b.sort()).unwrap();
        // The clock was a day ahead back then.
        let path = b.sorta.records_dir().join(format!("{}.json", first.id));
        let mut saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        saved["created_at"] = (Timestamp::now() + jiff::SignedDuration::from_hours(24)).to_string().into();
        std::fs::write(&path, saved.to_string()).unwrap();

        std::fs::write(b.root.join("b.txt"), "b").unwrap();
        let second = b.apply(&b.sort()).unwrap();
        assert_eq!(b.sorta.records(None).unwrap()[0].id, second.id);
        assert_eq!(b.sorta.last_to_undo(&b.root).unwrap().unwrap().id, second.id);
    }

    #[test]
    fn a_broken_history_file_does_not_stop_the_rest() {
        let t = Bench::new(&[("a.txt", "a")]);
        let records = t.sorta.records_dir();
        std::fs::create_dir_all(&records).unwrap();
        std::fs::write(records.join("broken.json"), "{").unwrap();
        let record = t.apply(&t.sort()).unwrap();
        t.sorta.apply(&t.sorta.undo_plan(&record.id).unwrap(), None, &Job::default()).unwrap();
        assert_eq!(t.files(), ["a.txt"]);
        assert!(records.join("broken.json").exists());
    }

    #[test]
    fn undo_still_works_after_the_folder_was_renamed() {
        let mut t = Bench::new(&[("a.txt", "a")]);
        t.apply(&t.sort()).unwrap();
        let renamed = t.root.with_file_name("renamed");
        std::fs::rename(&t.root, &renamed).unwrap();
        t.root = renamed;
        // Some disks don't note when a folder was made, and then it can't be known for sure.
        if stat(&t.root).unwrap().created == 0 {
            return;
        }
        let record = t.sorta.last_to_undo(&t.root).unwrap().expect("it is found");
        t.sorta.apply(&t.sorta.undo_plan(&record.id).unwrap(), None, &Job::default()).unwrap();
        assert_eq!(t.files(), ["a.txt"]);
    }

    #[test]
    fn rules_that_came_with_a_download_start_switched_off() {
        let t = Bench::new(&[("a.txt", "a"), (".sorta/config", RULES)]);
        let rules = t.root.join(".sorta/config");
        let found = t.sorta.config(Some(&t.root), &Rules::default()).unwrap();
        assert!(found.config.rules.iter().any(|rule| !rule.off));
        if !crate::platform::tests::mark_download(&rules, "https://example.com/a.zip") {
            return;
        }
        let found = t.sorta.config(Some(&t.root), &Rules::default()).unwrap();
        assert!(found.config.rules.iter().all(|rule| rule.off));
        assert_eq!(found.warnings.len(), 1);
    }

    fn compressing(files: &[(&str, &str)], rules: &str) -> (Bench, Plan) {
        let bench = Bench::new(files);
        let plan = replan(&bench, rules);
        (bench, plan)
    }

    fn replan(bench: &Bench, rules: &str) -> Plan {
        let request = Request { rules: Rules::Text(format!("rules:\n  - {rules}\n")), max_depth: 0, ..bench.request() };
        bench.sorta.plan_sort(&request, &Job::default()).unwrap()
    }

    fn zipped(bench: &Bench, zip: &str) -> Vec<(String, String)> {
        let file = std::fs::File::open(bench.root.join(zip)).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut found: Vec<_> = (0..archive.len())
            .map(|i| {
                let mut entry = archive.by_index(i).unwrap();
                let mut text = String::new();
                std::io::Read::read_to_string(&mut entry, &mut text).unwrap();
                (entry.name().to_owned(), text)
            })
            .collect();
        found.sort();
        found
    }

    fn pair(name: &str, text: &str) -> (String, String) {
        (name.to_owned(), text.to_owned())
    }

    #[test]
    fn undo_leaves_a_replacement_with_the_same_stamp_when_the_original_is_elsewhere() {
        let b = Bench::new(&[("a.txt", "one")]);
        let r = b.apply(&replan(&b, "{folder: Docs, keywords: [.txt]}")).unwrap();
        let dest = b.root.join("Docs/a.txt");
        let stamp = dest.metadata().unwrap().modified().unwrap();
        std::fs::rename(&dest, b.root.join("saved.txt")).unwrap();
        std::fs::write(&dest, "two").unwrap();
        std::fs::File::options().write(true).open(&dest).unwrap().set_modified(stamp).unwrap();
        let back = b.sorta.undo_plan(&r.id).unwrap();
        assert!(back.operations.is_empty());
        assert_eq!(back.skipped.len(), 1);
    }

    #[test]
    fn undo_extracts_from_zip_without_replaying_the_copy() {
        let (b, p) =
            compressing(&[("a.txt", "one")], "{folder: Old, compress: true, keywords: [.txt], copy_to: Backup}");
        let r = b.apply(&p).unwrap();
        assert!(b.root.join("Backup/a.txt").exists());
        std::fs::remove_file(&r.operations[0].trashed).unwrap();
        let back = undo(&b, &r.id);
        assert!(back.skipped.is_empty(), "{:?}", back.skipped);
        assert_eq!(std::fs::read_to_string(b.root.join("a.txt")).unwrap(), "one");
        assert!(!b.root.join("Backup/a.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn private_files_stay_private_after_compression_extraction_and_conversion() {
        use std::os::unix::fs::PermissionsExt;
        let restrict = |path: &Path| std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
        let b = Bench::new(&[("a.txt", "one")]);
        let file = b.root.join("a.txt");
        restrict(&file);
        let first = b.apply(&replan(&b, PACK)).unwrap();
        let zip = b.root.join("Old.zip");
        assert_eq!(mode(&zip), 0o600);
        std::fs::write(b.root.join("b.txt"), "two").unwrap();
        b.apply(&replan(&b, PACK)).unwrap();
        assert_eq!(mode(&zip), 0o600);
        std::fs::remove_file(&first.operations[0].trashed).unwrap();
        undo(&b, &first.id);
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(&zip), 0o600);
        let (b, p) = pictures(&["a.png"], "{folder: Pics, keywords: [.png], convert: jpg}");
        restrict(&b.root.join("a.png"));
        b.apply(&p).unwrap();
        assert_eq!(mode(&b.root.join("Pics/a.jpg")), 0o600);
    }

    #[test]
    fn recovery_keeps_the_backup_after_the_original_went_to_trash() {
        let b = Bench::new(&[("a.txt", "one")]);
        let p = replan(&b, "{trash: true, keywords: [.txt], copy_to: Backup}");
        let crash = |s: &str| if s == "after trash" { Err(Error::new("crash", "")) } else { Ok(()) };
        b.sorta.apply_with(&p, None, false, None, &Job::default(), &crash, None).unwrap_err();
        assert!(b.root.join("Backup/a.txt").exists());
        let id = b.sorta.interrupted().unwrap()[0].id.clone();
        let r = b.sorta.recover(&id, &Job::default()).unwrap();
        assert_eq!(r.status, Status::NeedsAttention);
        assert!(r.warnings[0].contains("Backup/a.txt"));
        assert_eq!(std::fs::read_to_string(b.root.join("Backup/a.txt")).unwrap(), "one");
    }

    #[test]
    fn a_file_cannot_be_its_own_backup() {
        let b = Bench::new(&[("a.txt", "one")]);
        let p = replan(&b, &format!("{{trash: true, keywords: [.txt], copy_to: '{}'}}", slashed(&b.root)));
        assert!(p.operations.is_empty());
        assert_eq!(p.skipped.len(), 1);
        // Older previews still have to produce a distinct copy at apply time.
        let mut old = replan(&b, "{trash: true, keywords: [.txt], copy_to: Backup}");
        old.operations[0].copy = "a.txt".into();
        b.apply(&old).unwrap();
        assert_eq!(std::fs::read_to_string(b.root.join("a 2.txt")).unwrap(), "one");
    }

    const PACK: &str = "{folder: Old, compress: true, catch_all: true}";

    #[test]
    fn a_rule_compresses_files_and_undo_brings_them_back() {
        let (bench, plan) = compressing(&[("a.txt", "one"), ("b.txt", "two")], PACK);
        assert_eq!(plan.operations.len(), 2);
        assert_eq!(plan.operations[0].reason, "Matches your Old rule, compressed into Old.zip");
        let changed = stat(&bench.root.join("a.txt")).unwrap().mod_time;
        let first = bench.apply(&plan).unwrap();
        assert!(first.skipped.is_empty() && first.notes.is_empty(), "{:?}", first.skipped);
        assert_eq!(there(&bench), ["Old.zip"]);
        assert_eq!(zipped(&bench, "Old.zip"), [pair("a.txt", "one"), pair("b.txt", "two")]);

        // The rule never takes its own zip, and later files join it under free names.
        assert!(replan(&bench, PACK).operations.is_empty());
        std::fs::write(bench.root.join("a.txt"), "three").unwrap();
        let second = bench.apply(&replan(&bench, PACK)).unwrap();
        assert_eq!(zipped(&bench, "Old.zip"), [pair("a 2.txt", "three"), pair("a.txt", "one"), pair("b.txt", "two")]);

        undo(&bench, &second.id);
        assert_eq!(there(&bench), ["Old.zip", "a.txt"]);
        assert_eq!(zipped(&bench, "Old.zip"), [pair("a.txt", "one"), pair("b.txt", "two")]);
        std::fs::remove_file(bench.root.join("a.txt")).unwrap();

        let back = undo(&bench, &first.id);
        assert!(back.skipped.is_empty() && back.notes.is_empty(), "{:?} {:?}", back.skipped, back.notes);
        assert_eq!(there(&bench), ["a.txt", "b.txt"]);
        assert_eq!(std::fs::read_to_string(bench.root.join("a.txt")).unwrap(), "one");
        assert_eq!(stat(&bench.root.join("a.txt")).unwrap().mod_time, changed);
    }

    #[test]
    fn undo_takes_files_out_of_the_zip_if_the_trash_was_emptied() {
        let (bench, plan) =
            compressing(&[("a.txt", "one")], "{folder: 'Archive/{year}', compress: true, keywords: [.txt]}");
        let record = bench.apply(&plan).unwrap();
        let zip = there(&bench).remove(0);
        assert!(zip.starts_with("Archive/20") && zip.ends_with(".zip"), "{zip}");
        std::fs::remove_file(&record.operations[0].trashed).unwrap();
        let back = undo(&bench, &record.id);
        assert!(back.skipped.is_empty(), "{:?}", back.skipped);
        assert_eq!(there(&bench), ["a.txt"]);
        assert!(!bench.root.join("Archive").exists());
        assert_eq!(std::fs::read_to_string(bench.root.join("a.txt")).unwrap(), "one");
    }

    #[test]
    fn a_file_stays_if_its_zip_is_not_one() {
        let (bench, plan) = compressing(&[("a.txt", "one"), ("Old.zip", "no zip")], PACK);
        let record = bench.apply(&plan).unwrap();
        assert!(record.operations.is_empty());
        assert_eq!(record.skipped.len(), 1, "{:?}", record.skipped);
        assert_eq!(there(&bench), ["Old.zip", "a.txt"]);
        assert_eq!(std::fs::read_to_string(bench.root.join("Old.zip")).unwrap(), "no zip");
    }

    #[test]
    fn a_zip_of_your_own_keeps_its_encrypted_files_and_links() {
        use zip::unstable::write::FileOptionsExt;
        let bench = Bench::new(&[("a.txt", "one")]);
        let zip = bench.root.join("Old.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("secret", options.with_deprecated_encryption(b"pw").unwrap()).unwrap();
        std::io::Write::write_all(&mut writer, b"hidden").unwrap();
        writer.add_symlink("link", "secret", options).unwrap();
        writer.finish().unwrap();
        let read = || {
            let mut archive = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
            assert!(archive.by_name("link").unwrap().is_symlink());
            let mut secret = String::new();
            std::io::Read::read_to_string(&mut archive.by_name_decrypt("secret", b"pw").unwrap(), &mut secret).unwrap();
            assert_eq!(secret, "hidden");
        };
        let record = bench.apply(&replan(&bench, PACK)).unwrap();
        assert!(record.skipped.is_empty(), "{:?}", record.skipped);
        read();
        undo(&bench, &record.id);
        assert_eq!(there(&bench), ["Old.zip", "a.txt"]);
        read();
    }

    fn interrupt(bench: &Bench, plan: &Plan, stop: &str) -> String {
        let crash = |name: &str| if name == stop { Err(Error::new("crash", "")) } else { Ok(()) };
        let error = bench.sorta.apply_with(plan, None, false, None, &Job::default(), &crash, None).unwrap_err();
        assert_eq!(error.code, "crash");
        bench.sorta.interrupted().unwrap()[0].id.clone()
    }

    fn replace_bytes(path: &Path) {
        let modified = path.metadata().unwrap().modified().unwrap();
        std::fs::write(path, "new").unwrap();
        File::options().write(true).open(path).unwrap().set_modified(modified).unwrap();
    }

    #[test]
    fn trash_checks_the_preview_even_when_the_size_and_time_match() {
        let bench = Bench::new(&[("a.txt", "old")]);
        let plan = replan(&bench, "{trash: true, keywords: [.txt]}");
        let path = bench.root.join("a.txt");
        replace_bytes(&path);
        let record = bench.apply(&plan).unwrap();
        assert_eq!(record.skipped.len(), 1);
        assert_eq!(std::fs::read(path).unwrap(), b"new");
    }

    #[test]
    fn recovery_keeps_the_last_archived_version_and_an_unrelated_archive() {
        for replace_zip in [false, true] {
            let (bench, plan) = compressing(&[("a.txt", "old")], PACK);
            let id = interrupt(&bench, &plan, "after pack");
            if replace_zip {
                let zip = bench.root.join("Old.zip");
                let owned = bench.root.join("elsewhere.zip");
                std::fs::rename(&zip, &owned).unwrap();
                std::fs::copy(owned, zip).unwrap();
            } else {
                replace_bytes(&bench.root.join("a.txt"));
            }
            let record = bench.sorta.recover(&id, &Job::default()).unwrap();
            assert_eq!(record.status, Status::NeedsAttention);
            assert_eq!(zipped(&bench, "Old.zip"), [pair("a.txt", "old")]);
        }
    }

    #[test]
    fn recovery_leaves_a_replacement_at_the_move_destination() {
        let bench = Bench::new(&[("a.txt", "old")]);
        let plan = bench.sort();
        let id = interrupt(&bench, &plan, "after move");
        let path = bench.root.join(&plan.operations[0].destination);
        let saved = bench.root.join("elsewhere.txt");
        std::fs::rename(&path, &saved).unwrap();
        std::fs::copy(&saved, &path).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(saved.metadata().unwrap().modified().unwrap())
            .unwrap();
        replace_bytes(&path);
        let record = bench.sorta.recover(&id, &Job::default()).unwrap();
        assert_eq!(record.status, Status::NeedsAttention);
        assert_eq!(std::fs::read(path).unwrap(), b"new");
        assert!(!bench.root.join("a.txt").exists());
    }

    #[test]
    fn an_external_folder_must_survive_a_saved_preview() {
        let bench = Bench::new(&[("a.txt", "old")]);
        let away = tempfile::tempdir().unwrap();
        let folder = dunce::canonicalize(away.path()).unwrap().join("disk");
        std::fs::create_dir(&folder).unwrap();
        let request = elsewhere_request(&bench, &slashed(&folder));
        let preview = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        let token = bench.sorta.save_preview(&preview).unwrap();
        let plan = bench.sorta.load_preview(&token).unwrap();
        std::fs::rename(&folder, folder.with_file_name("gone")).unwrap();
        assert_eq!(bench.apply(&plan).unwrap_err().code, "stale_plan");
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(bench.apply(&plan).unwrap_err().code, "stale_plan");
        assert!(bench.root.join("a.txt").exists());
    }

    #[test]
    fn redo_lists_the_restored_files_and_backups_it_leaves_alone() {
        let bench = Bench::new(&[("a.txt", "old"), ("b.log", "log")]);
        let plan = replan(
            &bench,
            "{folder: Docs, keywords: [.txt], copy_to: Backup}\n  - {folder: Old, compress: true, keywords: [.log]}",
        );
        let done = bench.apply(&plan).unwrap();
        let job = Job::default();
        let (_, ids) = bench.sorta.go_back(&[done.id], &job).unwrap();
        let redo = bench.sorta.go_forward(&ids, &job).unwrap();
        assert_eq!(redo.operations.len(), 1);
        let paths: BTreeSet<_> = redo.skipped.iter().map(|skip| skip.path.as_str()).collect();
        assert_eq!(paths, BTreeSet::from(["Backup/a.txt", "b.log"]));
        assert_eq!(bench.files(), ["Docs/a.txt", "b.log"]);
    }

    #[test]
    fn extra_copy_rules_warn_about_hard_links() {
        let bench = Bench::new(&[("a.txt", "same")]);
        std::fs::hard_link(bench.root.join("a.txt"), bench.root.join("a (1).txt")).unwrap();
        let plan = replan(&bench, "{trash: true, extra_copy: true}");
        assert!(plan.warnings.iter().any(|warning| warning.contains("hard-linked")));
    }

    #[test]
    fn an_interrupted_compression_loses_no_file() {
        for stop in ["before pack", "after pack", "before trash", "after trash", "before commit"] {
            let (bench, plan) = compressing(&[("a.txt", "one")], PACK);
            let crash = |name: &str| if name == stop { Err(Error::new("crash", "")) } else { Ok(()) };
            bench.sorta.apply_with(&plan, None, false, None, &Job::default(), &crash, None).unwrap_err();
            let id = bench.sorta.interrupted().unwrap()[0].id.clone();
            let record = bench.sorta.recover(&id, &Job::default()).unwrap();
            assert_eq!(record.status, Status::RolledBack, "{stop}: {:?}", record.warnings);
            match stop {
                // The file is in the Trash by then, so the zip keeps it.
                "after trash" | "before commit" => assert_eq!(zipped(&bench, "Old.zip"), [pair("a.txt", "one")]),
                _ => assert_eq!(there(&bench), ["a.txt"], "{stop}"),
            }
        }
    }

    #[test]
    fn a_rule_takes_a_tag_off_and_undo_puts_it_back() {
        if !crate::HAS_TAGS {
            return;
        }
        let bench = Bench::new(&[("a.txt", "one"), ("b.txt", "two")]);
        let path = bench.root.join("a.txt");
        // A disk without room for notes can't be asked.
        if change_tags(&path, &["Urgent".into(), "Work".into()], true).is_err() {
            return;
        }
        let rules = "{stay: true, catch_all: true, remove_tag: urgent, add_tag: Done}";
        let plan = replan(&bench, rules);
        let a = plan.operations.iter().find(|op| op.source == "a.txt").unwrap();
        assert_eq!((a.kind, &a.tags[..], &a.untag[..]), (Kind::Tag, &["Done".into()][..], &["urgent".into()][..]));
        let record = bench.apply(&plan).unwrap();
        assert_eq!(crate::platform::tags(&path), ["Work", "Done"]);
        assert!(replan(&bench, rules).operations.is_empty());

        let back = undo(&bench, &record.id);
        let mut tags = crate::platform::tags(&path);
        tags.sort();
        assert_eq!(tags, ["Work", "urgent"]);
        bench.sorta.apply(&bench.sorta.redo_plan(&back.id).unwrap(), None, &Job::default()).unwrap();
        assert_eq!(crate::platform::tags(&path), ["Work", "Done"], "{:?}", back.notes);
    }

    fn stop_before_changes(b: &Bench, p: &Plan) -> String {
        let crash = |_: &str| Err(Error::new("crash", ""));
        let err = b.sorta.apply_with(p, None, false, None, &Job::default(), &crash, None).unwrap_err();
        assert_eq!(err.code, "crash");
        b.sorta.interrupted().unwrap()[0].id.clone()
    }
    #[test]
    fn recovery_keeps_unrelated_conversion_destinations() {
        let (b, p) = pictures(&["a.png"], "{folder: Pics, keywords: [.png], convert: jpg}");
        let id = stop_before_changes(&b, &p);
        let file = b.root.join("Pics/a.jpg");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "unrelated").unwrap();
        b.sorta.recover(&id, &Job::default()).unwrap();
        assert!(file.exists(), "unrelated file removed");
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn recovery_leaves_manually_added_tags_alone() {
        let b = Bench::new(&[("a.txt", "one")]);
        let file = b.root.join("a.txt");
        let p = replan(&b, "{stay: true, catch_all: true, add_tag: Work, remove_tag: urgent}");
        let id = stop_before_changes(&b, &p);
        change_tags(&file, &["Work".into()], true).unwrap();
        b.sorta.recover(&id, &Job::default()).unwrap();
        assert_eq!(crate::platform::tags(&file), ["Work"]);
    }
    #[test]
    fn undo_keeps_a_replacement_with_the_same_size_and_time() {
        let b = Bench::new(&[("a.txt", "one")]);
        let plan = replan(&b, "{folder: Docs, keywords: [.txt], copy_to: Backup}");
        let record = b.apply(&plan).unwrap();
        let file = b.root.join("Backup/a.txt");
        let mtime = file.metadata().unwrap().modified().unwrap();
        std::fs::remove_file(&file).unwrap();
        std::fs::write(&file, "two").unwrap();
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(mtime).unwrap();
        b.apply(&b.sorta.undo_plan(&record.id).unwrap()).unwrap();
        assert!(file.exists(), "unrelated replacement trashed");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_saved_tag_preview_cannot_replace_an_earlier_one() {
        let b = Bench::new(&[("a.txt", "one")]);
        let p = replan(&b, "{stay: true, catch_all: true, add_tag: Work}");
        let q = replan(&b, "{stay: true, catch_all: true, add_tag: Personal}");
        assert_ne!(p.operations[0].tags, q.operations[0].tags);
        let token = b.sorta.save_preview(&p).unwrap();
        b.sorta.save_preview(&q).unwrap();
        assert_eq!(b.sorta.load_preview(&token).unwrap().operations[0].tags, p.operations[0].tags);
    }
    #[test]
    fn a_preview_expires_even_if_no_other_plan_is_saved() {
        let b = Bench::new(&[("a.txt", "one")]);
        let token = b.sorta.save_preview(&b.sort()).unwrap();
        let file = b.sorta.data_dir.join("previews").join(format!("{token}.json"));
        std::fs::File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(90000))
            .unwrap();
        assert!(b.sorta.load_preview(&token).is_err());
    }
    #[test]
    fn undo_preserves_a_preexisting_empty_archive_and_comment() {
        let b = Bench::new(&[("a.txt", "one")]);
        let file = b.root.join("Old.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
        z.set_comment("personal").unwrap();
        z.finish().unwrap();
        let p = replan(&b, PACK);
        let r = b.apply(&p).unwrap();
        assert_eq!(r.operations.len(), 1);
        b.apply(&b.sorta.undo_plan(&r.id).unwrap()).unwrap();
        assert!(file.exists(), "original empty archive deleted");
        let zip = zip::ZipArchive::new(File::open(file).unwrap()).unwrap();
        assert!(zip.is_empty());
        assert_eq!(zip.comment(), b"personal");
    }

    #[test]
    fn recovery_keeps_a_different_folder_at_the_destination() {
        let b = Bench::new(&[("plain/one.txt", "original")]);
        let p = replan(&b, "{folder: Old, fit: folders, catch_all: true}");
        assert_eq!(p.operations.len(), 1, "{:?}", p);
        assert_eq!(p.operations[0].destination, "Old/plain");
        let id = stop_before_changes(&b, &p);
        std::fs::rename(b.root.join("plain"), b.root.join("elsewhere")).unwrap();
        let other = b.root.join("Old/plain");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("two.txt"), "unrelated").unwrap();
        b.sorta.recover(&id, &Job::default()).unwrap();
        assert!(other.join("two.txt").exists(), "recovery moved an unrelated folder");
    }

    #[test]
    fn saving_a_second_preview_preserves_the_first_selection() {
        let b = Bench::new(&[("a.txt", "one")]);
        let p = b.sort();
        let token = b.sorta.save_preview(&p).unwrap();
        let ids = HashSet::from([p.operations[0].id.clone()]);
        b.sorta.save_preview(&b.sort()).unwrap();
        let original = b.sorta.load_preview(&token).unwrap();
        b.sorta.apply(&original, Some(&ids), &Job::default()).unwrap();
    }

    const PICTURE: &[u8] = include_bytes!("../../sorta-convert/testdata/half.png");

    fn pictures(names: &[&str], rules: &str) -> (Bench, Plan) {
        let bench = Bench::new(&[]);
        std::fs::create_dir_all(&bench.root).unwrap();
        for name in names {
            std::fs::write(bench.root.join(name), PICTURE).unwrap();
        }
        let request = Request { rules: Rules::Text(format!("rules:\n  - {rules}\n")), max_depth: 0, ..bench.request() };
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        (bench, plan)
    }

    fn there(bench: &Bench) -> Vec<String> {
        fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
                if entry.path().is_dir() {
                    walk(&entry.path(), &format!("{name}/"), out);
                } else {
                    out.push(name);
                }
            }
        }
        let mut out = Vec::new();
        walk(&bench.root, "", &mut out);
        out.sort();
        out
    }

    fn is_jpeg(bench: &Bench, rel: &str) -> bool {
        std::fs::read(bench.root.join(rel)).unwrap().starts_with(&[0xff, 0xd8, 0xff])
    }

    fn undo(bench: &Bench, id: &str) -> Record {
        bench.sorta.apply(&bench.sorta.undo_plan(id).unwrap(), None, &Job::default()).unwrap()
    }

    #[test]
    fn a_rule_converts_pictures_and_undo_brings_the_first_ones_back() {
        let (bench, plan) =
            pictures(&["a.png", "b.jpg", "c.png"], "{folder: Pics, keywords: [.png, .jpg], convert: jpg}");
        let to: Vec<_> = plan.operations.iter().map(|op| (op.destination.as_str(), op.convert.as_str())).collect();
        assert_eq!(to, [("Pics/a.jpg", "jpg"), ("Pics/b.jpg", ""), ("Pics/c.jpg", "jpg")]);
        assert_eq!(plan.operations[0].reason, "Matches your Pics rule, converted to JPG");
        let changed = stat(&bench.root.join("a.png")).unwrap().mod_time;

        let record = bench.apply(&plan).unwrap();
        assert!(record.skipped.is_empty(), "{:?}", record.skipped);
        assert_eq!(there(&bench), ["Pics/a.jpg", "Pics/b.jpg", "Pics/c.jpg"]);
        assert!(is_jpeg(&bench, "Pics/a.jpg"));
        assert_eq!(stat(&bench.root.join("Pics/a.jpg")).unwrap().mod_time / 1000, changed / 1000);

        let back = undo(&bench, &record.id);
        assert!(back.skipped.is_empty() && back.notes.is_empty(), "{:?} {:?}", back.skipped, back.notes);
        assert_eq!(there(&bench), ["a.png", "b.jpg", "c.png"]);
        assert_eq!(std::fs::read(bench.root.join("a.png")).unwrap(), PICTURE);
    }

    #[test]
    fn a_taken_name_gets_a_number_and_a_changed_picture_stays() {
        let (bench, plan) = pictures(&["a.png", "a.jpg"], "{stay: true, keywords: [.png], convert: jpg}");
        assert_eq!(plan.operations.len(), 1);
        assert_eq!(plan.operations[0].destination, "a 2.jpg");
        let record = bench.apply(&plan).unwrap();
        assert_eq!(there(&bench), ["a 2.jpg", "a.jpg"]);

        std::fs::write(bench.root.join("a 2.jpg"), "edited since").unwrap();
        let back = undo(&bench, &record.id);
        assert_eq!(back.notes.len(), 1, "{:?}", back.notes);
        assert_eq!(there(&bench), ["a 2.jpg", "a.jpg", "a.png"]);
    }

    #[test]
    fn a_picture_that_cannot_be_read_stays() {
        let (bench, _) = pictures(&[], "{folder: Pics, keywords: [.png], convert: jpg}");
        std::fs::write(bench.root.join("broken.png"), "no picture").unwrap();
        let request = Request {
            rules: Rules::Text("rules:\n  - {folder: Pics, keywords: [.png], convert: jpg}\n".into()),
            max_depth: 0,
            ..bench.request()
        };
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        let record = bench.apply(&plan).unwrap();
        assert!(record.operations.is_empty());
        assert_eq!(record.skipped.len(), 1);
        assert_eq!(there(&bench), ["broken.png"]);
    }

    #[test]
    fn a_picture_that_is_saved_over_while_it_is_converted_stays() {
        let (bench, plan) = pictures(&["a.png"], "{folder: Pics, keywords: [.png], convert: jpg}");
        let save = |name: &str| {
            if name == "after convert" {
                std::fs::write(bench.root.join("a.png"), "saved again").unwrap();
            }
            Ok(())
        };
        let record = bench.sorta.apply_with(&plan, None, false, None, &Job::default(), &save, None).unwrap();
        assert!(record.operations.is_empty(), "{:?}", record.operations);
        assert_eq!(record.skipped.len(), 1);
        assert_eq!(there(&bench), ["a.png"]);
        assert_eq!(std::fs::read(bench.root.join("a.png")).unwrap(), b"saved again");
    }

    #[test]
    fn an_interrupted_conversion_loses_no_picture() {
        for stop in ["before convert", "after convert", "after trash", "before commit"] {
            let (bench, plan) = pictures(&["a.png"], "{folder: Pics, keywords: [.png], convert: jpg}");
            let crash = |name: &str| if name == stop { Err(Error::new("crash", "")) } else { Ok(()) };
            bench.sorta.apply_with(&plan, None, false, None, &Job::default(), &crash, None).unwrap_err();
            let id = bench.sorta.interrupted().unwrap()[0].id.clone();
            let record = bench.sorta.recover(&id, &Job::default()).unwrap();
            assert_eq!(record.status, Status::RolledBack, "{stop}: {:?}", record.warnings);
            match stop {
                // The first picture is in the Trash by then, so the new one has to stay.
                "after trash" | "before commit" => {
                    assert_eq!(there(&bench), ["Pics/a.jpg"], "{stop}");
                    assert_eq!(record.skipped.len(), 1, "{stop}");
                }
                _ => assert_eq!(there(&bench), ["a.png"], "{stop}"),
            }
        }
    }

    /// A copy can fail because the disk is full. Here a file is where the folder would be.
    #[test]
    fn a_file_whose_copy_fails_does_not_go_to_the_trash() {
        let t = Bench::new(&[("a.pdf", "a"), ("b.txt", "b")]);
        let rules = "rules:\n  - {trash: true, keywords: [.pdf, .txt], copy_to: Backup}";
        let request = Request { rules: Rules::Text(rules.into()), ..t.request() };
        let mut plan = t.sorta.plan_sort(&request, &Job::default()).unwrap();
        std::fs::write(t.root.join("taken"), "").unwrap();
        for op in plan.operations.iter_mut().filter(|op| op.source == "a.pdf") {
            op.copy = "taken/a.pdf".into();
        }
        let record = t.apply(&plan).unwrap();
        assert_eq!(record.skipped.iter().map(|skipped| skipped.path.as_str()).collect::<Vec<_>>(), ["a.pdf"]);
        assert_eq!(t.files(), ["Backup/b.txt", "a.pdf", "taken"]);
    }

    #[test]
    fn an_interrupted_copy_leaves_nothing_behind() {
        let bench = Bench::new(&[("a.pdf", "a"), ("b.pdf", "b"), ("Own/a.pdf", "a")]);
        let before = bench.tree();
        let rules = "rules:\n  - {folder: Docs, keywords: [.pdf], copy_to: Backup}\n";
        let request = Request { rules: Rules::Text(rules.into()), max_depth: 0, ..bench.request() };
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        let crash = |name: &str| if name == "before commit" { Err(Error::new("crash", "")) } else { Ok(()) };
        bench.sorta.apply_with(&plan, None, false, None, &Job::default(), &crash, None).unwrap_err();
        assert!(bench.root.join("Backup/a.pdf").exists());
        // As if it stopped in the middle of the second copy, which had to take a number.
        std::fs::remove_file(bench.root.join("Backup/b.pdf")).unwrap();
        std::fs::write(bench.root.join("Backup/b.pdf"), "another").unwrap();
        elsewhere::leave_half_copy(&bench.root.join("Backup/b 2.pdf"));
        let pending = bench.sorta.interrupted().unwrap().remove(0);
        std::fs::remove_file(bench.sorta.receipts(&pending).join("1.copy")).unwrap();
        let id = pending.id;
        let record = bench.sorta.recover(&id, &Job::default()).unwrap();
        assert_eq!(record.status, Status::RolledBack, "{:?}", record.warnings);
        std::fs::remove_file(bench.root.join("Backup/b.pdf")).unwrap();
        // Only the note about a finished copy says that its folder was made for it.
        let _ = std::fs::remove_dir(bench.root.join("Backup"));
        assert_eq!(bench.tree(), before);
    }

    #[test]
    fn a_rule_that_copies_leaves_its_copies_alone() {
        let t = Bench::new(&[("a.pdf", "a"), ("in/b.pdf", "b")]);
        let rule = "{folder: Docs, copy_to: 'Backup/{year}', keywords: [.pdf], subfolders: true}";
        let extra = "{trash: true, extra_copy: true, subfolders: true}";
        let rules = format!("top_rule_wins: true\nrules:\n  - {rule}\n  - {extra}");
        for max_depth in [0, 9] {
            let request = Request { rules: Rules::Text(rules.clone()), max_depth, ..t.request() };
            let plan = t.sorta.plan_sort(&request, &Job::default()).unwrap();
            if max_depth == 0 {
                assert_eq!(plan.operations.len(), 2);
                t.apply(&plan).unwrap();
            }
            let again = t.sorta.plan_sort(&request, &Job::default()).unwrap();
            assert!(again.operations.is_empty(), "{:?}", again.operations);
        }
        // Undo takes away the copies, and the folders that were made for them.
        let record = t.sorta.last_to_undo(&t.root).unwrap().unwrap();
        t.sorta.apply(&t.sorta.undo_plan(&record.id).unwrap(), None, &Job::default()).unwrap();
        assert_eq!(t.tree().into_keys().collect::<Vec<_>>(), ["a.pdf", "in", "in/b.pdf"]);
    }

    const TRASH_RULES: &str = "rules:
  - {folder: Images, keywords: [.png]}
  - {trash: true, keywords: [.dmg], older_than: 30 days}
  - {folder: 'Archive/{year}-{month}', keywords: [shot], older_than: 1 month}
  - {folder: Big, larger_than: 1 KB, keywords: [.bin]}
  - {folder: Web, from: [example.com]}
  - {folder: Bank, text: [Account Statement]}";

    fn later() -> jiff::Zoned {
        jiff::Zoned::now().checked_add(jiff::Span::new().days(40)).unwrap()
    }

    #[test]
    fn a_quick_plan_moves_only_what_is_settled_without_reading() {
        const READING: &str = "top_rule_wins: true\nrules:
  - {folder: Named, keywords: [invoice]}
  - {folder: Kept, keywords: [.txt], text: ['!draft']}
  - {folder: Bank, keywords: [.md], text: [statement]}
  - {folder: Other, keywords: [.txt, .md, .jpg, .xmp]}";
        let bench = Bench::new(&[
            ("invoice.txt", "statement"),
            ("notes.txt", "final"),
            ("may.md", "a statement"),
            ("photo.jpg", "p"),
            ("photo.xmp", "x"),
        ]);
        let request = Request { rules: Rules::Text(READING.into()), max_depth: 0, ..bench.request() };
        let quick = Request { quick: true, ..request.clone() };
        let plan = |request: &Request| bench.sorta.plan_sort(request, &Job::default()).unwrap();
        let moving = |plan: &Plan| plan.operations.iter().map(|op| op.destination.clone()).collect::<BTreeSet<_>>();

        let first = plan(&quick);
        // A rule that leaves text out is as open as one that asks for it.
        assert_eq!(first.pending, ["may.md", "notes.txt"]);
        let settled = ["Named/invoice.txt", "Other/photo.jpg", "Other/photo.xmp"];
        assert_eq!(moving(&first), settled.map(str::to_owned).into());
        assert!(first.unmatched.is_empty());

        // Once read, the quick plan knows as much as any.
        let full = plan(&request);
        assert!(full.pending.is_empty());
        assert_eq!(moving(&plan(&quick)), moving(&full));
        assert!(plan(&quick).pending.is_empty());

        bench.apply(&first).unwrap();
        assert!(bench.root.join("may.md").is_file() && bench.root.join("notes.txt").is_file());
        assert!(bench.root.join("Named/invoice.txt").is_file());
    }

    #[test]
    fn rules_ask_about_age_size_source_and_text() {
        let big = "x".repeat(2000);
        let statement = crate::names::details::samples::pdf_with_text("Account  Statement");
        let other = crate::names::details::samples::pdf_with_text("Dear Sir");
        let mut bench = Bench::new(&[
            ("app.dmg", "app"),
            ("shot 2024-03-09.png", "s"),
            ("big.bin", &big),
            ("small.bin", "x"),
            ("Images/shot 2023-01-02.png", "sorted before"),
            ("Images/other.dat", "not ours"),
            ("report.zip", "zip"),
            ("document(4).pdf", &statement),
            ("letter.pdf", &other),
        ]);
        let marked = crate::platform::tests::mark_download(&bench.root.join("report.zip"), "https://dl.example.com/x");
        let request = Request { rules: Rules::Text(TRASH_RULES.into()), max_depth: 0, ..bench.request() };
        let moves = |bench: &Bench| -> Vec<String> {
            let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
            assert!(!plan.unmatched.contains(&"Images/other.dat".to_owned()));
            let web = plan.operations.iter().filter(|op| marked || op.source != "report.zip");
            web.map(|op| format!("{} > {}", op.source, op.destination)).collect()
        };
        let web = marked.then_some("report.zip > Web/report.zip");
        let now = ["big.bin > Big/big.bin", "document(4).pdf > Bank/document(4).pdf"];
        let shot = "shot 2024-03-09.png > Images/shot 2024-03-09.png";
        assert_eq!(moves(&bench), now.into_iter().chain(web).chain([shot]).collect::<Vec<_>>());

        bench.sorta.clock = later;
        let first = ["Images/shot 2023-01-02.png > Archive/2023-01/shot 2023-01-02.png", "app.dmg > Trash/app.dmg"];
        let shot = "shot 2024-03-09.png > Archive/2024-03/shot 2024-03-09.png";
        assert_eq!(moves(&bench), first.into_iter().chain(now).chain(web).chain([shot]).collect::<Vec<_>>());

        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        bench.apply(&plan).unwrap();
        let deep = Request { max_depth: 9, ..request.clone() };
        let again = bench.sorta.plan_sort(&deep, &Job::default()).unwrap();
        assert!(again.operations.is_empty(), "{:?}", again.operations);
        let record = bench.sorta.records(None).unwrap().remove(0);
        bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
    }

    #[test]
    fn office_files_are_read_too() {
        let letter =
            "<w:p><w:r><w:t>Invoice No: INV-204</w:t></w:r></w:p><w:p><w:r><w:t>14 March 2026</w:t></w:r></w:p>";
        let bench = Bench::new(&[("notes.txt", "shopping")]);
        let docx = crate::document::samples::packed(&[("word/document.xml", letter)]);
        std::fs::write(bench.root.join("scan.docx"), docx).unwrap();
        let rules = "rules:
  - {folder: Bills, text: [invoice], rename: '{found date} {after:Invoice No}'}";
        let request = Request { rules: Rules::Text(rules.into()), ..bench.request() };
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        let moves: Vec<_> = plan.operations.iter().map(|op| (&*op.source, &*op.destination)).collect();
        assert_eq!(moves, [("scan.docx", "Bills/2026-03-14 INV-204.docx")]);
    }

    #[test]
    fn the_trash_gives_files_back() {
        let mut bench = Bench::new(&[("a.dmg", "a"), ("sub/a.dmg", "b"), ("c.dmg", "c"), ("d.png", "d")]);
        bench.sorta.clock = later;
        let before = bench.tree();
        let request = Request { rules: Rules::Text(TRASH_RULES.into()), ..bench.request() };
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        let to =
            |i: usize| plan.operations.iter().filter(|op| op.kind == Kind::Trash).nth(i).unwrap().destination.as_str();
        assert_eq!([to(0), to(1), to(2)], ["Trash/a.dmg", "Trash/c.dmg", "Trash/a 2.dmg"]);
        std::fs::write(bench.root.join("c.dmg"), "changed").unwrap();
        let record = bench.apply(&plan).unwrap();
        assert_eq!(bench.files(), ["Images/d.png", "c.dmg"]);
        assert_eq!(record.skipped.len(), 1);
        let trashed: Vec<_> = record.operations.iter().filter(|op| op.kind == Kind::Trash).collect();
        assert!(trashed.len() == 2 && trashed.iter().all(|op| Path::new(&op.trashed).exists()));

        std::fs::remove_dir(bench.root.join("sub")).unwrap();
        std::fs::write(bench.root.join("c.dmg"), "c").unwrap();
        let undo = bench.sorta.undo_plan(&record.id).unwrap();
        assert!(undo.skipped.is_empty(), "{:?}", undo.skipped);
        let one = undo.operations.iter().filter(|op| op.destination == "a.dmg").map(|op| op.id.clone()).collect();
        bench.sorta.apply(&undo, Some(&one), &Job::default()).unwrap();
        assert!(bench.root.join("a.dmg").exists() && !bench.root.join("sub/a.dmg").exists());
        bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
        assert_eq!(bench.tree(), before);
        assert!(!bench.sorta.find(&record.id).unwrap().can_undo());

        // Someone emptied the Trash, or made a new file with the old name.
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        let record = bench.apply(&plan).unwrap();
        let gone = record.operations.iter().find(|op| op.source == "a.dmg").unwrap();
        std::fs::remove_file(&gone.trashed).unwrap();
        std::fs::write(bench.root.join("c.dmg"), "new").unwrap();
        let undo = bench.sorta.undo_plan(&record.id).unwrap();
        let reasons: Vec<_> = undo.skipped.iter().map(|skipped| skipped.reason.as_str()).collect();
        assert_eq!(reasons, ["it is no longer in the Trash", "another file now has its old name"]);
        bench.apply(&undo).unwrap();
        assert_eq!(bench.tree()["c.dmg"].as_deref(), Some("new"));
        assert!(bench.root.join("sub/a.dmg").exists());
    }

    #[test]
    fn a_crash_around_the_trash_loses_nothing() {
        for crash_at in 0.. {
            let mut bench = Bench::new(&[("a.dmg", "a"), ("b.dmg", "b"), ("d.png", "d")]);
            bench.sorta.clock = later;
            let request = Request { rules: Rules::Text(TRASH_RULES.into()), ..bench.request() };
            let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
            let count = Cell::new(0);
            let step = |_: &str| {
                count.set(count.get() + 1);
                if count.get() > crash_at { Err(Error::new("crash", "")) } else { Ok(()) }
            };
            if bench.sorta.apply_with(&plan, None, false, None, &Job::default(), &step, None).is_ok() {
                assert!(crash_at > 6);
                break;
            }
            let id = bench.sorta.interrupted().unwrap()[0].id.clone();
            let record = bench.sorta.recover(&id, &Job::default()).unwrap();
            assert_eq!(record.status, Status::RolledBack, "{:?}", record.warnings);
            let here = bench.files();
            assert!(here.contains(&"d.png".to_owned()));
            assert_eq!(here.len() + record.skipped.len(), 3, "step {crash_at}: {:?}", record.skipped);
        }
    }

    fn swap(bench: &Bench, pairs: &[(&str, &str)]) -> Plan {
        let mut plan = bench.sort();
        plan.operations = pairs
            .iter()
            .map(|(from, to)| Operation {
                id: format!("{from}>{to}"),
                kind: Kind::Rename,
                source: (*from).into(),
                destination: (*to).into(),
                size: 0,
                fingerprint: (&stat(&bench.root.join(from)).unwrap()).into(),
                reason: String::new(),
                group_id: String::new(),
                with: String::new(),
                trashed: String::new(),
                run: String::new(),
                convert: String::new(),
                converted: None,
                original: None,
                zip: String::new(),
                created_zip: false,
                entry: String::new(),
                copy: String::new(),
                copied: None,
                optional: false,
                folder: false,
                tags: Vec::new(),
                untag: Vec::new(),
                rule: None,
            })
            .collect();
        plan
    }

    #[test]
    fn a_copy_is_made_and_taken_back() {
        let bench = Bench::new(&[("a.pdf", "a"), ("b.pdf", "b")]);
        let elsewhere = tempfile::tempdir().unwrap();
        let backup = dunce::canonicalize(elsewhere.path()).unwrap();
        let root = bench.request().root;
        let rules = format!(
            "top_rule_wins: true\nrules:\n  - folder: Docs\n    keywords: [.pdf]\n    copy_to: '{}/Backup'\n",
            backup.to_str().unwrap().replace('\\', "/")
        );
        let request = Request { rules: Rules::Text(rules), ..bench.request() };
        // Like a disk that isn't connected, a folder that isn't there keeps the files where they are.
        // On Windows the temporary folder is in the home folder, where folders are made as needed.
        if cfg!(unix) {
            let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
            assert_eq!((plan.operations.len(), plan.skipped.len()), (0, 2));
        }
        std::fs::create_dir(backup.join("Backup")).unwrap();
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        assert_eq!(plan.operations.len(), 2);
        assert!(plan.operations.iter().all(|op| !op.copy.is_empty() && op.reason.ends_with("with a copy")));
        // Something else has one of the names.
        std::fs::write(backup.join("Backup/b.pdf"), "other").unwrap();

        let record = bench.apply(&plan).unwrap();
        assert!(record.notes.is_empty(), "{:?}", record.notes);
        assert_eq!(std::fs::read_to_string(backup.join("Backup/a.pdf")).unwrap(), "a");
        assert_eq!(std::fs::read_to_string(backup.join("Backup/b 2.pdf")).unwrap(), "b");
        assert!(root.join("Docs/a.pdf").exists());

        bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
        assert!(root.join("a.pdf").exists() && !backup.join("Backup/a.pdf").exists());
        assert!(!backup.join("Backup/b 2.pdf").exists());
        assert_eq!(std::fs::read_to_string(backup.join("Backup/b.pdf")).unwrap(), "other");
    }

    #[cfg(unix)]
    #[test]
    fn a_command_runs_only_once_it_is_allowed() {
        let bench = Bench::new(&[("a.txt", "a")]);
        let root = bench.request().root;
        let command = r#"cp "$1" copy"#;
        let rules =
            format!("top_rule_wins: true\nrules:\n  - folder: Text\n    keywords: [.txt]\n    run: '{command}'\n");
        let request = Request { rules: Rules::Text(rules), ..bench.request() };
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();

        let record = bench.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert!(root.join("Text/a.txt").exists() && !root.join("Text/copy").exists());
        assert!(record.notes[0].reason.contains("isn't allowed"), "{:?}", record.notes);
        assert_eq!(bench.sorta.find(&record.id).unwrap().notes, record.notes);
        bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();

        bench.sorta.allow_command(command, true).unwrap();
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        let record = bench.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("Text/copy")).unwrap(), "a");
        assert!(record.notes.is_empty(), "{:?}", record.notes);
    }

    #[test]
    fn sorting_and_undoing_leaves_no_trace() {
        let bench = Bench::new(&[("a.txt", "a"), ("b.png", "b"), ("c.zip", "c"), ("Docs/Text/old.txt", "old")]);
        let before = bench.tree();
        let plan = bench.sort();
        assert_eq!(bench.tree(), before, "a preview changes nothing");
        let record = bench.apply(&plan).unwrap();
        assert_eq!(bench.files(), ["Docs/Text/a.txt", "Docs/Text/old.txt", "Pics/b.png", "c.zip"]);
        assert_eq!(record.created_folders, ["Pics"]);
        assert_eq!(record.summary(), "Moved 2 files");

        let undo = bench.sorta.undo_plan(&record.id).unwrap();
        let undone = bench.apply(&undo).unwrap();
        assert_eq!(bench.tree(), before);
        let history = bench.sorta.records(Some(&bench.root)).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[1].undone_by, Some(undone.id));
        assert_eq!(bench.sorta.undo_plan(&record.id).unwrap_err().code, "not_undoable");
        assert_eq!(bench.apply(&undo).unwrap_err().code, "already_undone");
    }

    #[test]
    fn files_that_change_after_the_preview_stay() {
        let bench = Bench::new(&[("a.txt", "a"), ("b.txt", "b"), ("c.txt", "c"), ("d.txt", "d")]);
        let plan = bench.sort();
        std::fs::write(bench.root.join("a.txt"), "longer").unwrap();
        std::fs::remove_file(bench.root.join("b.txt")).unwrap();
        std::fs::create_dir_all(bench.root.join("Docs/Text")).unwrap();
        std::fs::write(bench.root.join("Docs/Text/c.txt"), "someone else's").unwrap();
        let record = bench.apply(&plan).unwrap();
        assert_eq!(record.operations.len(), 1);
        assert_eq!(record.skipped.len(), 3);
        assert_eq!(bench.tree()["Docs/Text/c.txt"].as_deref(), Some("someone else's"));
        assert_eq!(bench.files(), ["Docs/Text/c.txt", "Docs/Text/d.txt", "a.txt", "c.txt"]);
    }

    #[test]
    fn a_change_that_moves_nothing_is_not_in_the_history() {
        let bench = Bench::new(&[("a.txt", "a")]);
        let plan = bench.sort();
        std::fs::write(bench.root.join("a.txt"), "longer").unwrap();
        assert_eq!(bench.apply(&plan).unwrap().skipped.len(), 1);
        assert!(bench.sorta.records(None).unwrap().is_empty());
    }

    #[test]
    fn a_command_that_cannot_be_noted_does_not_hide_that_files_moved() {
        let bench = Bench::new(&[("a.txt", "a")]);
        let mut plan = bench.sort();
        plan.operations[0].run = "not allowed".into();
        let job = Job::default();
        let record = bench.sorta.apply_with(&plan, None, false, None, &job, &|_| Ok(()), None).unwrap();
        std::fs::remove_dir_all(bench.sorta.records_dir()).unwrap();
        let record = bench.sorta.run_commands(record, &job).unwrap();
        assert_eq!((record.operations.len(), record.notes.len()), (1, 1));
    }

    #[test]
    fn only_chosen_files_move() {
        let bench = Bench::new(&[("a.txt", "a"), ("b.txt", "b")]);
        let plan = bench.sort();
        let chosen = HashSet::from([plan.operations[1].id.clone()]);
        bench.sorta.apply(&plan, Some(&chosen), &Job::default()).unwrap();
        assert_eq!(bench.files(), ["Docs/Text/b.txt", "a.txt"]);
        let unknown = HashSet::from(["op_x".to_owned()]);
        assert_eq!(bench.sorta.apply(&plan, Some(&unknown), &Job::default()).unwrap_err().code, "invalid_selection");
        assert_eq!(
            bench.sorta.apply(&plan, Some(&HashSet::new()), &Job::default()).unwrap_err().code,
            "empty_selection"
        );
    }

    #[test]
    fn files_are_put_back_one_at_a_time() {
        let bench = Bench::new(&[("a.txt", "a"), ("b.txt", "b"), ("c.txt", "c")]);
        let before = bench.tree();
        let id = bench.apply(&bench.sort()).unwrap().id;
        let put_back = |name: &str| {
            let plan = bench.sorta.undo_plan(&id).unwrap();
            let one = plan.operations.iter().filter(|op| op.destination == name).map(|op| op.id.clone()).collect();
            bench.sorta.apply(&plan, Some(&one), &Job::default()).unwrap();
            bench.sorta.find(&id).unwrap()
        };
        let record = put_back("b.txt");
        assert!(record.can_undo());
        assert_eq!(record.put_back, ["Docs/Text/b.txt"]);
        assert_eq!(bench.files(), ["Docs/Text/a.txt", "Docs/Text/c.txt", "b.txt"]);

        // Another file that takes the empty place has nothing to do with this change.
        std::fs::remove_file(bench.root.join("b.txt")).unwrap();
        std::fs::write(bench.root.join("Docs/Text/b.txt"), "b").unwrap();
        let sources: Vec<_> =
            bench.sorta.undo_plan(&id).unwrap().operations.into_iter().map(|op| op.destination).collect();
        assert_eq!(sources, ["a.txt", "c.txt"]);
        std::fs::rename(bench.root.join("Docs/Text/b.txt"), bench.root.join("b.txt")).unwrap();

        assert!(put_back("a.txt").can_undo());
        assert!(!put_back("c.txt").can_undo(), "that was the last one");
        assert_eq!(bench.tree(), before);
    }

    #[test]
    fn undo_puts_back_what_it_can() {
        let bench = Bench::new(&[("a.txt", "a"), ("b.txt", "b"), ("c.txt", "c")]);
        let record = bench.apply(&bench.sort()).unwrap();
        std::fs::write(bench.root.join("Docs/Text/a.txt"), "edited").unwrap();
        std::fs::remove_file(bench.root.join("Docs/Text/b.txt")).unwrap();
        std::fs::write(bench.root.join("c.txt"), "new c").unwrap();
        let undo = bench.sorta.undo_plan(&record.id).unwrap();
        assert_eq!(undo.skipped.len(), 2);
        bench.apply(&undo).unwrap();
        let tree = bench.tree();
        assert_eq!(tree["a.txt"].as_deref(), Some("edited"));
        assert_eq!(tree["c.txt"].as_deref(), Some("new c"));
        assert_eq!(tree["Docs/Text/c.txt"].as_deref(), Some("c"));
    }

    #[test]
    fn swaps_chains_and_case_changes_work() {
        let bench = Bench::new(&[("a", "1"), ("b", "2"), ("c", "3"), ("d", "4"), ("e", "5")]);
        let before = bench.tree();
        let plan = swap(&bench, &[("a", "b"), ("b", "a"), ("c", "d"), ("d", "x"), ("e", "E")]);
        let record = bench.apply(&plan).unwrap();
        let tree = bench.tree();
        let text = |name: &str| tree[name].as_deref().unwrap();
        assert_eq!([text("a"), text("b"), text("d"), text("x"), text("E")], ["2", "1", "3", "4", "5"]);
        assert_eq!(tree.len(), 5, "{tree:?}");
        bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
        assert_eq!(bench.tree(), before);
    }

    #[test]
    fn renaming_to_a_case() {
        let bench =
            Bench::new(&[("My File.txt", "1"), ("my_file.txt", "2"), ("sub/ParseHTTP.go", "3"), ("ok.md", "4")]);
        let recipe = Recipe { case: Some(Case::Snake), ..Default::default() };
        let plan = bench.sorta.plan_rename(&bench.request(), &recipe, &Job::default()).unwrap();
        assert_eq!(plan.skipped.len(), 1);
        bench.apply(&plan).unwrap();
        assert_eq!(bench.files(), ["My File.txt", "my_file.txt", "ok.md", "sub/parse_http.go"]);
    }

    #[test]
    fn duplicates_are_set_aside_and_checked_again() {
        let bench = Bench::new(&[("a.txt", "same"), ("b.txt", "same"), ("s/c copy.txt", "same"), ("d.txt", "diff")]);
        let before = bench.tree();
        let plan = bench.sorta.plan_duplicates(&bench.request(), &Job::default()).unwrap();
        assert_eq!(plan.duplicate_groups[0].keeper, "a.txt");
        let record = bench.apply(&plan).unwrap();
        assert_eq!(bench.files(), [".sorta/duplicates/b.txt", ".sorta/duplicates/s/c copy.txt", "a.txt", "d.txt"]);
        bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
        assert_eq!(bench.tree(), before);

        // Changing the keeper to different content of the same size must save the copies.
        let plan = bench.sorta.plan_duplicates(&bench.request(), &Job::default()).unwrap();
        std::fs::write(bench.root.join("a.txt"), "SAME").unwrap();
        assert_eq!(bench.apply(&plan).unwrap_err().code, "stale_plan");

        let mut request = bench.request();
        let plan = bench.sorta.plan_duplicates(&request, &Job::default()).unwrap();
        request.keepers = BTreeMap::from([(plan.duplicate_groups[0].id.clone(), "b.txt".into())]);
        let plan = bench.sorta.plan_duplicates(&request, &Job::default()).unwrap();
        let record = bench.apply(&plan).unwrap();
        assert_eq!(bench.files()[..2], [".sorta/duplicates/s/c copy.txt", "a.txt"]);
        bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
        assert_eq!(bench.files(), ["a.txt", "b.txt", "d.txt", "s/c copy.txt"]);
    }

    #[test]
    fn extra_copies_can_go_to_the_trash() {
        let files = [("a.txt", "same"), ("s/b copy.txt", "same"), ("t/b copy copy.txt", "same"), ("d.txt", "diff")];
        let bench = Bench::new(&files);
        let before = bench.tree();
        let plan = || bench.sorta.plan_duplicates(&bench.request(), &Job::default()).unwrap().with_copies_in_trash();
        let first = plan();
        assert_eq!(first.summary, "Move 2 files to the Trash");
        let to: Vec<_> = first.operations.iter().map(|op| op.destination.as_str()).collect();
        assert_eq!(to, ["Trash/b copy.txt", "Trash/b copy copy.txt"]);
        let record = bench.apply(&first).unwrap();
        assert_eq!(record.summary(), "Moved 2 files to the Trash");
        assert_eq!(bench.files(), ["a.txt", "d.txt"]);
        bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
        assert_eq!(bench.tree(), before);

        // The copies stay if the one to keep changed or is gone.
        let second = plan();
        std::fs::write(bench.root.join("a.txt"), "SAME").unwrap();
        assert_eq!(bench.apply(&second).unwrap_err().code, "stale_plan");
        let third = plan();
        std::fs::remove_file(bench.root.join("s/b copy.txt")).unwrap();
        assert_eq!(bench.apply(&third).unwrap_err().code, "stale_plan");
        assert_eq!(bench.files(), ["a.txt", "d.txt", "t/b copy copy.txt"]);
    }

    #[test]
    fn starting_another_program_does_not_hide_an_interrupted_change() {
        let bench = Bench::new(&[("a.txt", "1")]);
        let crash = |text: &str| if text == "before move" { Err(Error::new("crash", "")) } else { Ok(()) };
        bench.sorta.apply_with(&bench.sort(), None, false, None, &Job::default(), &crash, None).unwrap_err();
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    while !done.load(Ordering::Relaxed) {
                        let _ = std::process::Command::new("hostname").output();
                    }
                });
            }
            let found = (0..300).filter(|_| {
                // Taking the lock and letting go of it, as a change does.
                drop(bench.sorta.lock(&Job::default()));
                bench.sorta.interrupted().unwrap().len() == 1
            });
            let found = found.count();
            done.store(true, Ordering::Relaxed);
            assert_eq!(found, 300);
        });
    }

    /// Stops the work at every step in turn, as if the power went out.
    #[test]
    fn a_crash_at_any_step_can_be_recovered() {
        for scenario in 0..5 {
            for crash_at in 0.. {
                let away = tempfile::tempdir().unwrap();
                let bench = Bench::new(&[("a.txt", "1"), ("b.txt", "2"), ("c.png", "3"), ("Docs/Text/z.txt", "4")]);
                let before = bench.tree();
                let mut plan = match scenario {
                    0 => bench.sort(),
                    1 | 3 => swap(&bench, &[("a.txt", "b.txt"), ("b.txt", "a.txt"), ("c.png", "new/C.png")]),
                    _ => swap(&bench, &[("a.txt", "A.txt"), ("b.txt", "c.png"), ("c.png", "q/w/e.png")]),
                };
                // A copy elsewhere doesn't change how the files themselves go back.
                if scenario > 2 {
                    for (n, op) in plan.operations.iter_mut().enumerate() {
                        op.copy = format!("{}/{n}", slashed(&dunce::canonicalize(away.path()).unwrap()));
                    }
                }
                let count = Cell::new(0);
                let step = |_: &str| {
                    count.set(count.get() + 1);
                    if count.get() > crash_at { Err(Error::new("crash", "")) } else { Ok(()) }
                };
                if bench.sorta.apply_with(&plan, None, false, None, &Job::default(), &step, None).is_ok() {
                    assert!(crash_at > 6, "{crash_at}");
                    break;
                }
                let pending = bench.sorta.interrupted().unwrap();
                assert_eq!(pending.len(), 1, "scenario {scenario} step {crash_at}");
                assert_eq!(bench.apply(&plan).unwrap_err().code, "recovery_required");
                let record = bench.sorta.recover(&pending[0].id, &Job::default()).unwrap();
                assert_eq!(record.status, Status::RolledBack, "{:?}", record.warnings);
                assert_eq!(bench.tree(), before, "scenario {scenario} step {crash_at}");
                assert!(bench.sorta.interrupted().unwrap().is_empty());
            }
        }
    }

    #[test]
    fn recovery_never_overwrites_and_can_be_dismissed() {
        let bench = Bench::new(&[("a.txt", "1"), ("b.txt", "2")]);
        let count = Cell::new(0);
        let step = |_: &str| {
            count.set(count.get() + 1);
            if count.get() > 3 { Err(Error::new("crash", "")) } else { Ok(()) }
        };
        bench.sorta.apply_with(&bench.sort(), None, false, None, &Job::default(), &step, None).unwrap_err();
        std::fs::write(bench.root.join("a.txt"), "newer").unwrap();
        let id = bench.sorta.interrupted().unwrap()[0].id.clone();
        let record = bench.sorta.recover(&id, &Job::default()).unwrap();
        assert_eq!(record.status, Status::NeedsAttention);
        let tree = bench.tree();
        assert_eq!(tree["a.txt"].as_deref(), Some("newer"));
        assert_eq!(tree["Docs/Text/a.txt"].as_deref(), Some("1"));
        assert_eq!(tree["b.txt"].as_deref(), Some("2"));
        bench.sorta.dismiss(&id, &Job::default()).unwrap();
        assert!(bench.sorta.interrupted().unwrap().is_empty());
    }

    #[test]
    fn cancelling_puts_everything_back() {
        let bench = Bench::new(&[("a.txt", "1"), ("b.txt", "2"), ("c.txt", "3")]);
        let before = bench.tree();
        let plan = bench.sort();
        let cancelled = AtomicBool::new(false);
        let progress = |p: Progress| {
            if p.stage == "moving" && p.completed == 2 {
                cancelled.store(true, Ordering::Relaxed);
            }
        };
        let job = Job { cancelled: Some(&cancelled), progress: Some(&progress) };
        assert_eq!(bench.sorta.apply(&plan, None, &job).unwrap_err().code, "cancelled");
        assert_eq!(bench.tree(), before);
        assert!(bench.sorta.interrupted().unwrap().is_empty());
    }

    #[test]
    fn another_copy_of_sorta_blocks_changes() {
        let bench = Bench::new(&[("a.txt", "1")]);
        let plan = bench.sort();
        let lock = bench.sorta.lock(&Job::default()).unwrap();
        let cancelled = AtomicBool::new(true);
        let job = Job { cancelled: Some(&cancelled), progress: None };
        assert_eq!(bench.sorta.apply(&plan, None, &job).unwrap_err().code, "cancelled");
        drop(lock);
        bench.apply(&plan).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn links_are_never_followed() {
        let bench = Bench::new(&[("a.txt", "1"), ("b.png", "2"), ("other/x", "3")]);
        std::os::unix::fs::symlink(bench.root.join("other"), bench.root.join("Pics")).unwrap();
        std::os::unix::fs::symlink(bench.root.join("other/x"), bench.root.join("link.txt")).unwrap();
        let plan = bench.sort();
        assert_eq!(plan.operations.len(), 1);
        assert_eq!(plan.skipped.len(), 3, "{:?}", plan.skipped);
        // The same link made after the preview.
        std::fs::create_dir(bench.root.join("Docs")).unwrap();
        std::os::unix::fs::symlink(bench.root.join("other"), bench.root.join("Docs/Text")).unwrap();
        let record = bench.apply(&plan).unwrap();
        assert_eq!(record.operations.len(), 0);
        assert!(bench.root.join("a.txt").exists());
    }

    #[test]
    fn v0_7_0_changes_can_be_undone() {
        let bench = Bench::new(&[("Docs/a.txt", "1")]);
        let root = bench.root.to_str().unwrap();
        let path = |rel: &str| bench.root.join(rel).to_str().unwrap().to_owned();
        let line = serde_json::json!({
            "ID": "2026-01-02T10:00:00.123456789Z", "TType": 0, "Irreversible": false,
            "Operations": [{
                "OpType": 0, "Size": 1, "StagedPath": "", "DestPath": path("Docs/a.txt"),
                "File": {"RootDir": root, "SourcePath": path("a.txt"), "Size": 1},
            }],
        });
        std::fs::create_dir_all(bench.sorta.data_dir()).unwrap();
        std::fs::write(bench.sorta.data_dir().join("history"), format!("{line}\nnot json\n")).unwrap();
        let records = bench.sorta.records(Some(&bench.root)).unwrap();
        assert!(records[0].can_undo());
        assert_eq!(records[0].created_at.to_string(), "2026-01-02T10:00:00.123456789Z");
        bench.apply(&bench.sorta.undo_plan(&records[0].id).unwrap()).unwrap();
        assert_eq!(bench.files(), ["a.txt"]);
        assert!(!bench.sorta.records(None).unwrap()[1].can_undo());
    }

    #[test]
    fn review_tokens_follow_the_changes() {
        let bench = Bench::new(&[("a.txt", "1")]);
        let token = crate::review_token(&bench.sort());
        assert_eq!(token, crate::review_token(&bench.sort()));
        std::fs::write(bench.root.join("b.txt"), "2").unwrap();
        assert_ne!(token, crate::review_token(&bench.sort()));
    }

    #[test]
    fn projects_and_other_whole_folders_are_never_opened() {
        let bench = Bench::new(&[
            ("a.txt", "same"),
            ("vendor invoices/b.txt", "b"),
            ("vendor/c.txt", "c"),
            ("site/.git/HEAD", "x"),
            ("site/README.txt", "same"),
            ("site/docs/logo.png", "x"),
            ("tool/package.json", "x"),
            ("tool/notes.txt", "same"),
            ("page.html", "x"),
            ("page_files/pic.png", "x"),
            ("$RECYCLE.BIN/old.txt", "same"),
            ("~$letter.txt", "x"),
            ("empty.txt", ""),
            ("empty2.txt", ""),
        ]);
        let sources = |plan: &Plan| plan.operations.iter().map(|op| op.source.clone()).collect::<Vec<_>>();
        let plan = bench.sort();
        assert_eq!(sources(&plan), ["a.txt", "empty.txt", "empty2.txt", "vendor invoices/b.txt", "vendor/c.txt"]);
        let skipped: Vec<_> = plan.skipped.iter().map(|s| format!("{}: {}", s.path, s.reason)).collect();
        for expected in ["site: a project", "tool: a project", "page_files: part of the saved page page.html"] {
            assert!(skipped.iter().any(|line| line == expected), "{skipped:?}");
        }
        assert!(sources(&bench.sorta.plan_duplicates(&bench.request(), &Job::default()).unwrap()).is_empty());
        let rename = Recipe { case: Some(Case::Upper), ..Recipe::default() };
        let renamed = sources(&bench.sorta.plan_rename(&bench.request(), &rename, &Job::default()).unwrap());
        assert!(!renamed.iter().any(|rel| rel.starts_with("site") || rel.starts_with("tool")), "{renamed:?}");
        let moves = [("site/README.txt".to_owned(), "README.txt".to_owned())].into();
        let moved = bench.sorta.plan_moves(&bench.request(), &moves, &Job::default()).unwrap();
        assert!(
            moved.operations.is_empty() && moved.skipped[0].reason == "inside site, a project",
            "{:?}",
            moved.skipped
        );
        let why = bench.sorta.explain_ignore(&bench.root, "site/docs/logo.png", &Rules::Automatic).unwrap().unwrap();
        assert_eq!((why.pattern.as_str(), why.source.as_str()), ("site", "a project"));
        // A list changes nothing, so it shows everything.
        let largest = bench.sorta.largest(&bench.request(), 99, &Job::default()).unwrap();
        assert!(largest.iter().any(|(rel, _)| rel == "site/README.txt"));
    }

    const PAIRS: &str = "rules:
  - {folder: Images, keywords: [.heic, .jpg]}
  - {folder: Videos, keywords: [.mov, .mkv]}
  - {folder: Pages, keywords: [.html]}";

    #[test]
    fn files_that_belong_together_move_together_or_not_at_all() {
        let bench = Bench::new(&[
            ("IMG_2041.HEIC", "photo"),
            ("IMG_2041.MOV", "its video"),
            ("IMG_2041.aae", "its edits"),
            ("IMG_2042.HEIC", "photo 2"),
            ("IMG_2042.MOV", "video 2"),
            ("Images/IMG_2042.MOV/x", "in the way"),
            ("Images/IMG_1.HEIC", "sorted before"),
            ("Images/IMG_1.MOV", "sorted before"),
            ("DSC1.JPG", "photo 3"),
            ("DSC1.NEF", "raw"),
            ("Film.mkv", "film"),
            ("Film.en.srt", "words"),
            ("trip.html", "page"),
            ("trip_files/a.jpg", "x"),
            ("other.html", "page"),
        ]);
        let request = Request { rules: Rules::Text(PAIRS.into()), ..bench.request() };
        let before = bench.files();
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        let moves: Vec<_> = plan.operations.iter().map(|op| op.destination.as_str()).collect();
        assert_eq!(
            moves,
            [
                "Images/DSC1.JPG",
                "Images/DSC1.NEF",
                "Videos/Film.en.srt",
                "Videos/Film.mkv",
                "Images/IMG_2041.HEIC",
                "Images/IMG_2041.MOV",
                "Images/IMG_2041.aae",
                "Pages/other.html",
            ]
        );
        let mut skipped: Vec<_> = plan.skipped.iter().map(|s| s.path.as_str()).collect();
        skipped.sort_unstable();
        assert_eq!(skipped, ["IMG_2042.HEIC", "IMG_2042.MOV", "trip.html", "trip_files"]);
        assert_eq!(plan.unmatched, ["Images/IMG_2042.MOV/x"]);
        assert_eq!(plan.operations[5].set(false), "IMG_2041.HEIC");

        let record = bench.apply(&plan).unwrap();
        let undo = bench.sorta.undo_plan(&record.id).unwrap();
        let photo: Vec<_> = undo.operations.iter().filter(|op| op.set(true) == "IMG_2041.HEIC").collect();
        assert_eq!(photo.len(), 3);
        bench.apply(&undo).unwrap();
        assert_eq!(bench.files(), before);

        // Also when one of them changes after the preview, or something is in its way by then.
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        std::fs::write(bench.root.join("IMG_2041.HEIC"), "edited since").unwrap();
        std::fs::create_dir_all(bench.root.join("Videos")).unwrap();
        std::fs::write(bench.root.join("Videos/Film.en.srt"), "other").unwrap();
        let record = bench.apply(&plan).unwrap();
        let moved: Vec<_> = record.operations.iter().map(|op| op.destination.as_str()).collect();
        assert_eq!(moved, ["Images/DSC1.JPG", "Images/DSC1.NEF", "Pages/other.html"], "{:?}", record.skipped);
    }

    #[test]
    fn a_chosen_folder_comes_before_the_rules() {
        let bench = Bench::new(&[
            ("IMG_2041.HEIC", "photo"),
            ("IMG_2041.MOV", "its video"),
            ("Film.mkv", "film"),
            ("notes.txt", "no rule wants it"),
            ("old.html", "a page for the Trash"),
            ("Albums/taken.mkv", "in the way"),
            ("taken.mkv", "another film"),
        ]);
        let rules = "rules:
  - {folder: Images, keywords: [.heic], rename: 'Goa {name}'}
  - {folder: Videos, keywords: [.mov, .mkv]}
  - {trash: true, keywords: [.html]}";
        // The video of a photo takes the photo along.
        let folders = [("IMG_2041.MOV", "Albums"), ("notes.txt", "Albums/2026"), ("old.html", "Pages")];
        let folders = folders.into_iter().chain([("taken.mkv", "Albums"), ("gone.txt", "Albums")]);
        let folders = folders.map(|(file, folder)| (file.to_owned(), folder.to_owned())).collect();
        let request = Request { rules: Rules::Text(rules.into()), folders, ..bench.request() };
        let request = Request { max_depth: 0, ..request };
        let before = bench.files();
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        let moves: Vec<_> = plan.operations.iter().map(|op| (op.kind, op.destination.as_str())).collect();
        assert_eq!(
            moves,
            [
                (Kind::Move, "Videos/Film.mkv"),
                (Kind::Move, "Albums/Goa IMG_2041.HEIC"),
                (Kind::Move, "Albums/Goa IMG_2041.MOV"),
                (Kind::Move, "Albums/2026/notes.txt"),
                (Kind::Move, "Pages/old.html"),
                (Kind::Move, "Albums/taken 2.mkv"),
            ]
        );
        assert!(plan.unmatched.is_empty() && plan.skipped.is_empty());

        let record = bench.apply(&plan).unwrap();
        bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
        assert_eq!(bench.files(), before);

        for folder in ["../out", ".sorta/x", "/etc"] {
            let folders = [("Film.mkv".to_owned(), folder.to_owned())].into();
            let request = Request { folders, ..bench.request() };
            assert!(bench.sorta.plan_sort(&request, &Job::default()).is_err(), "{folder}");
        }
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let bench = Bench::new(&[
            ("a.pdf", "new"),
            ("Documents/a.pdf", "there before"),
            ("Documents/a 2.pdf", "and another"),
            ("IMG_1.HEIC", "photo"),
            ("IMG_1.MOV", "its video"),
            ("Images/IMG_1.MOV", "only the video's name is taken"),
        ]);
        let before = bench.files();
        let rules = "rules:
  - {folder: Documents, keywords: [.pdf]}
  - {folder: Images, keywords: [.heic, .mov]}";
        let request = Request { rules: Rules::Text(rules.into()), ..bench.request() };
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        let moves: Vec<_> = plan.operations.iter().map(|op| op.destination.as_str()).collect();
        // Files that belong together keep one name.
        assert_eq!(moves, ["Images/IMG_1 2.HEIC", "Images/IMG_1 2.MOV", "Documents/a 3.pdf"]);
        let record = bench.apply(&plan).unwrap();
        assert!(record.skipped.is_empty());
        let after = bench.files();
        assert!(before.iter().filter(|name| name.contains('/')).all(|name| after.contains(name)));
        bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
        assert_eq!(bench.files(), before);

        // A folder that someone names for one file is different: they asked for that exact place.
        let moves = [("a.pdf".to_owned(), "Documents/a.pdf".to_owned())].into();
        let plan = bench.sorta.plan_moves(&request, &moves, &Job::default()).unwrap();
        assert!(plan.operations.is_empty() && plan.skipped[0].reason.ends_with("already exists"));
    }

    #[cfg(unix)]
    #[test]
    fn a_long_name_makes_room_for_its_number() {
        let long = format!("{}.txt", "é".repeat(125));
        let bench = Bench::new(&[(&long, "new"), (&format!("Docs/Text/{long}"), "old")]);
        let record = bench.apply(&bench.sort()).unwrap();
        assert_eq!(record.operations.len(), 1, "{:?}", record.skipped);
        assert!(record.operations[0].destination.ends_with(" 2.txt"), "{:?}", record.operations[0].destination);
        assert!(!bench.root.join(&long).exists());
    }

    #[test]
    fn a_folder_called_gitignore_stops_nothing() {
        let bench = Bench::new(&[("a.txt", "a"), (".gitignore/x", "x"), (".sortaignore/x", "x")]);
        assert_eq!(bench.apply(&bench.sort()).unwrap().operations.len(), 1);
    }

    #[test]
    fn a_folder_inside_that_is_written_in_full_is_the_folder_of_its_rule() {
        let bench =
            Bench::new(&[("a.txt", "a"), ("sub/b.txt", "b"), ("Docs/2020/old.txt", "o"), ("Docs/x/c.txt", "c")]);
        let root = bench.request().root;
        for folder in ["Docs", "Docs/{year}"] {
            let rules = |folder: &str| {
                let rules = format!("rules:\n  - {{folder: '{folder}', keywords: [.txt], subfolders: true}}\n");
                let request = Request { rules: Rules::Text(rules), ..bench.request() };
                let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
                plan.operations.into_iter().map(|op| (op.source, op.destination)).collect::<Vec<_>>()
            };
            let full = format!("{}/{folder}", root.display()).replace('\\', "/");
            assert!(!rules(folder).is_empty());
            assert_eq!(rules(&full), rules(folder));
        }
    }

    #[test]
    fn a_taken_name_gets_a_number_in_a_folder_elsewhere_too() {
        let bench = Bench::new(&[("a.pdf", "new")]);
        let other = tempfile::tempdir().unwrap();
        let other = dunce::canonicalize(other.path()).unwrap();
        std::fs::write(other.join("a.pdf"), "there before").unwrap();
        let rules = format!("rules:\n  - {{folder: '{}', keywords: [.pdf]}}", other.display());
        let request = Request { rules: Rules::Text(rules), ..bench.request() };
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        bench.apply(&plan).unwrap();
        assert_eq!(std::fs::read_to_string(other.join("a.pdf")).unwrap(), "there before");
        assert_eq!(std::fs::read_to_string(other.join("a 2.pdf")).unwrap(), "new");
    }

    #[test]
    fn files_that_belong_together_get_one_name() {
        let bench = Bench::new(&[
            ("IMG_2041.HEIC", "photo"),
            ("IMG_2041.MOV", "its video"),
            ("walk.mov", "another video"),
            ("Film.mkv", "film"),
            ("Film.en.srt", "words"),
        ]);
        let names = |recipe: &Recipe| -> Vec<String> {
            let request = Request { rules: Rules::Text(PAIRS.into()), ..bench.request() };
            let plan = bench.sorta.plan_rename(&request, recipe, &Job::default()).unwrap();
            assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
            plan.operations.into_iter().map(|op| op.destination).collect()
        };
        let upper = Recipe { case: Some(Case::Upper), ..Recipe::default() };
        assert_eq!(names(&upper), ["FILM.en.srt", "FILM.mkv", "WALK.mov"]);
        // The video that is called Goa already keeps the video of a photo from having that name.
        let pattern = Recipe { pattern: Some("Goa".parse().unwrap()), ..Recipe::default() };
        let mut made = names(&pattern);
        made.sort();
        made.dedup();
        assert_eq!(made.len(), 5, "{made:?}");
        let stem = |ending: &str| made.iter().find_map(|name| name.strip_suffix(ending)).unwrap().to_owned();
        assert_eq!(stem(".en.srt"), stem(".mkv"));
        assert!(made.contains(&(stem(".HEIC") + ".MOV")), "{made:?}");
    }

    #[test]
    fn throwing_away_jpegs_keeps_the_originals() {
        let bench = Bench::new(&[("DSC1.JPG", "photo"), ("DSC1.NEF", "raw"), ("DSC1.xmp", "edits of the raw photo")]);
        let request =
            Request { rules: Rules::Text("rules: [{trash: true, keywords: [.jpg]}]".into()), ..bench.request() };
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        let sources: Vec<_> = plan.operations.iter().map(|op| op.source.as_str()).collect();
        assert_eq!(sources, ["DSC1.JPG"]);
    }

    #[test]
    fn a_project_is_only_tidied_on_purpose() {
        let bench = Bench::new(&[(".git/HEAD", "x"), ("a.txt", "a"), ("docs/b.txt", "b"), ("target/c.txt", "c")]);
        let plan = |root: &Path, anyway| {
            let request = Request { root: root.to_owned(), anyway, ..bench.request() };
            bench.sorta.plan_sort(&request, &Job::default()).map(|plan| plan.operations.len()).map_err(|e| e.code)
        };
        let docs = bench.root.join("docs");
        assert_eq!(plan(&bench.root, false).unwrap_err(), "protected_folder");
        assert_eq!(plan(&docs, false).unwrap_err(), "protected_folder");
        assert!(bench.sorta.watch(&bench.root).is_err());
        assert_eq!(plan(&bench.root, true), Ok(2));

        bench.sorta.allow(&bench.root, true).unwrap();
        assert_eq!(plan(&bench.root, false), Ok(2));
        assert!(bench.sorta.watch(&bench.root).is_ok());
        assert!(plan(&docs, false).is_err(), "only the folder itself was allowed");
        bench.sorta.allow(&bench.root, false).unwrap();
        assert!(plan(&bench.root, false).is_err());
    }

    #[test]
    fn a_folder_with_other_letter_case_is_the_same_folder() {
        let bench = Bench::new(&[("docs/TEXT/a.txt", "a"), ("pics/b.png", "b")]);
        assert!(bench.sort().operations.is_empty());
    }

    /// Disks for cameras and sticks know no letter case and have no exclusive rename.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_exfat_disk_works_like_any_other() {
        on_disk("ExFAT", "20m");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn accented_names_on_fat32_move_and_come_back() {
        on_disk("MS-DOS FAT32", "100m");
    }

    #[cfg(target_os = "macos")]
    fn on_disk(format: &str, size: &str) {
        let mut bench = Bench::new(&[]);
        let image = bench._temp.path().join("disk.dmg");
        let disk = bench._temp.path().join("disk");
        std::fs::create_dir(&disk).unwrap();
        let hdiutil = |args: &[&str]| {
            assert!(std::process::Command::new("hdiutil").args(args).status().unwrap().success(), "{args:?}");
        };
        let (image, mount) = (image.to_str().unwrap(), disk.to_str().unwrap());
        hdiutil(&["create", "-quiet", "-size", size, "-fs", format, "-volname", "SORTA", image]);
        hdiutil(&["attach", "-quiet", "-nobrowse", "-mountpoint", mount, image]);
        let work = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            bench.root = dunce::canonicalize(&disk).unwrap().join("root");
            std::fs::create_dir_all(bench.root.join("pics")).unwrap();
            for name in ["a.txt", "B.TXT", "pics/c.png", "Café.txt", "nai\u{308}ve.txt", "ガ.txt"] {
                std::fs::write(bench.root.join(name), name).unwrap();
            }
            let before = bench.tree();
            let sorted = bench.apply(&bench.sort()).unwrap();
            assert_eq!((sorted.operations.len(), sorted.skipped.len()), (5, 0), "{:?}", sorted.skipped);
            let upper = Recipe { case: Some(Case::Upper), ..Recipe::default() };
            let plan = bench.sorta.plan_rename(&bench.request(), &upper, &Job::default()).unwrap();
            let renamed = bench.apply(&plan).unwrap();
            assert!(renamed.skipped.is_empty() && bench.files().iter().any(|rel| rel.ends_with("/A.txt")));
            for record in [renamed, sorted] {
                bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
            }
            assert_eq!(bench.tree(), before);
            std::fs::write(bench.root.join("Über.txt"), "trash").unwrap();
            let file = bench.root.join("U\u{308}ber.txt");
            let trashed = trash::put_on_disk(&file).unwrap().unwrap();
            trash::take_back(&trashed, &file).unwrap();
            assert_eq!(std::fs::read(file).unwrap(), b"trash");
        }));
        hdiutil(&["detach", "-quiet", "-force", mount]);
        work.unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn open_files_long_paths_and_odd_names_do_not_stop_the_rest() {
        use std::os::windows::fs::OpenOptionsExt;

        let long = format!("{}/{}/long.txt", "d".repeat(120), "e".repeat(120));
        let bench = Bench::new(&[("open.txt", "same"), ("copy.txt", "same"), ("free.txt", "free"), (&long, "long")]);
        let odd = format!(r"\\?\{}\dot.txt.", bench.root.display());
        std::fs::write(&odd, "odd").unwrap();
        let open = File::options().read(true).share_mode(0).open(bench.root.join("open.txt")).unwrap();

        let copies = bench.sorta.plan_duplicates(&bench.request(), &Job::default()).unwrap();
        assert!(copies.skipped.iter().any(|s| s.path == "open.txt" && s.reason == "it can't be opened"));
        let plan = bench.sort();
        assert!(plan.skipped.iter().any(|s| s.path == "dot.txt." && s.reason == "unsupported name"));
        let record = bench.apply(&plan).unwrap();
        assert_eq!(record.operations.len(), 3, "{:?}", record.skipped);
        assert_eq!(record.skipped[0].reason, "it is open in another app");
        drop(open);
        bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
        assert!(bench.root.join(&long).exists() && bench.root.join("free.txt").exists());
        std::fs::remove_file(&odd).unwrap();
    }

    #[test]
    fn a_rule_cannot_leave_the_folder() {
        let bench = Bench::new(&[("a.txt", "1")]);
        for folder in ["../x", "/tmp/../x", ".sorta/x", "."] {
            let rules = Rules::Text(format!("rules: [{{folder: '{folder}', keywords: [.txt]}}]"));
            let request = Request { rules, ..bench.request() };
            let error = bench.sorta.plan_sort(&request, &Job::default()).unwrap_err();
            assert_eq!(error.code, "invalid_rule_folder", "{folder}");
        }
    }

    fn elsewhere_request(bench: &Bench, folder: &str) -> Request {
        let rules =
            format!("top_rule_wins: true\nrules:\n  - {{folder: {}, keywords: [.txt]}}", serde_json::json!(folder));
        Request { rules: Rules::Text(rules), ..bench.request() }
    }

    fn slashed(path: &Path) -> String {
        path.to_str().unwrap().replace('\\', "/")
    }

    /// Sorts into `away`, and checks that undo and a crash at any step leave things as they were.
    fn there_and_back(away: &Path) {
        // The dated folder is made, and goes again with an undo.
        let folder = format!("{}/{{year}}", slashed(away));
        let year = jiff::Zoned::now().year().to_string();
        let moved = away.join(&year);
        let bench = Bench::new(&[("a.txt", "a"), ("b.png", "b")]);
        let before = bench.tree();
        let request = elsewhere_request(&bench, &folder);
        let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
        assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
        let record = bench.apply(&plan).unwrap();
        assert!(record.skipped.is_empty(), "{:?}", record.skipped);
        assert_eq!(bench.files(), ["b.png"]);
        assert_eq!(std::fs::read_to_string(moved.join("a.txt")).unwrap(), "a");
        let past = bench.sorta.look_back(9, &HashSet::from([record.id.clone()])).unwrap();
        assert_eq!(past[0].files[0].place, crate::Place::Here);

        bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
        assert_eq!(bench.tree(), before);
        assert!(!moved.exists(), "the folder that was made is gone again");

        for crash_at in 0.. {
            let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
            let count = Cell::new(0);
            let step = |_: &str| {
                count.set(count.get() + 1);
                if count.get() > crash_at { Err(Error::new("crash", "")) } else { Ok(()) }
            };
            if let Ok(record) = bench.sorta.apply_with(&plan, None, false, None, &Job::default(), &step, None) {
                bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
                assert!(crash_at > 3);
                break;
            }
            let id = bench.sorta.interrupted().unwrap()[0].id.clone();
            let record = bench.sorta.recover(&id, &Job::default()).unwrap();
            assert_eq!(record.status, Status::RolledBack, "{:?}", record.warnings);
            assert_eq!(bench.tree(), before, "step {crash_at}");
            assert!(!moved.exists(), "step {crash_at}");
        }
    }

    #[test]
    fn a_rule_can_send_files_to_a_folder_elsewhere() {
        let away = tempfile::tempdir().unwrap();
        there_and_back(&dunce::canonicalize(away.path()).unwrap());
    }

    /// Linux keeps `/dev/shm` in memory, which is another disk. No rule can name it, so the test aims a plan there.
    #[cfg(target_os = "linux")]
    #[test]
    fn moving_to_another_disk_can_be_undone_and_recovered() {
        use std::os::unix::fs::MetadataExt;

        let Ok(away) = tempfile::tempdir_in("/dev/shm") else { return };
        let bench = Bench::new(&[("a.txt", "a"), ("b.txt", "bb")]);
        if away.path().metadata().unwrap().dev() == bench.root.metadata().unwrap().dev() {
            return;
        }
        let before = bench.tree();
        let modified = bench.root.join("a.txt").metadata().unwrap().modified().unwrap();
        let there = format!("{}/new", slashed(away.path()));
        let plan = || {
            let mut plan = bench.sort();
            for op in &mut plan.operations {
                op.destination = format!("{there}/{}", op.source);
            }
            plan
        };
        let record = bench.apply(&plan()).unwrap();
        assert!(record.skipped.is_empty(), "{:?}", record.skipped);
        assert!(bench.files().is_empty());
        let moved = away.path().join("new/a.txt");
        assert_eq!(moved.metadata().unwrap().modified().unwrap(), modified);
        assert_eq!(record.operations[0].fingerprint.device, moved.metadata().unwrap().dev());
        let past = bench.sorta.look_back(9, &HashSet::from([record.id.clone()])).unwrap();
        assert_eq!(past[0].files[0].place, crate::Place::Here);
        bench.apply(&bench.sorta.undo_plan(&record.id).unwrap()).unwrap();
        assert_eq!(bench.tree(), before);
        assert!(!away.path().join("new").exists());

        for crash_at in 0.. {
            let count = Cell::new(0);
            let step = |_: &str| {
                count.set(count.get() + 1);
                if count.get() > crash_at { Err(Error::new("crash", "")) } else { Ok(()) }
            };
            if bench.sorta.apply_with(&plan(), None, false, None, &Job::default(), &step, None).is_ok() {
                assert!(crash_at > 3);
                break;
            }
            // As if it stopped with a whole copy made and the original not yet gone.
            if crash_at == 1 {
                std::fs::create_dir_all(away.path().join("new")).unwrap();
                std::fs::write(away.path().join("new/a.txt"), "a").unwrap();
            }
            let id = bench.sorta.interrupted().unwrap()[0].id.clone();
            let mut record = bench.sorta.recover(&id, &Job::default()).unwrap();
            if crash_at == 1 {
                // Nothing proves that Sorta made that copy, so both are kept for someone to look at.
                assert_eq!(record.status, Status::NeedsAttention);
                assert!(away.path().join("new/a.txt").exists() && bench.root.join("a.txt").exists());
                std::fs::remove_file(away.path().join("new/a.txt")).unwrap();
                record = bench.sorta.recover(&id, &Job::default()).unwrap();
            }
            assert_eq!(record.status, Status::RolledBack, "{:?}", record.warnings);
            assert_eq!(bench.tree(), before, "step {crash_at}");
            // The empty folder that was made for the copy above is the test's own.
            assert!(crash_at == 1 || !away.path().join("new").exists(), "step {crash_at}");
        }
    }

    #[test]
    fn files_stay_when_the_folder_elsewhere_is_not_there() {
        let away = tempfile::tempdir().unwrap();
        let gone = format!("{}/unplugged", slashed(&dunce::canonicalize(away.path()).unwrap()));
        let bench = Bench::new(&[("a.txt", "a")]);
        // Windows keeps its temporary folders in the home folder, where Sorta makes what is missing.
        let folders = if cfg!(unix) { vec![gone.clone(), format!("{gone}/{{year}}")] } else { Vec::new() };
        for folder in folders {
            let plan = bench.sorta.plan_sort(&elsewhere_request(&bench, &folder), &Job::default()).unwrap();
            assert!(plan.operations.is_empty());
            assert!(plan.skipped[0].reason.contains("isn't there"), "{}", plan.skipped[0].reason);
        }
        // A folder written in full can be inside the sorted one.
        let inside = format!("{}/Text", slashed(&bench.root));
        std::fs::create_dir(bench.root.join("Text")).unwrap();
        let plan = bench.sorta.plan_sort(&elsewhere_request(&bench, &inside), &Job::default()).unwrap();
        assert_eq!(plan.operations[0].destination, "Text/a.txt");
        // Sorta's own folder is off limits.
        std::fs::create_dir_all(bench.sorta.data_dir()).unwrap();
        let own = slashed(bench.sorta.data_dir());
        let plan = bench.sorta.plan_sort(&elsewhere_request(&bench, &own), &Job::default()).unwrap();
        assert!(plan.operations.is_empty());
    }
}
