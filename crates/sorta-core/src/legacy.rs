//! Reads the history of v0.7.0, so changes made with it can still be undone.

use std::path::Path;

use jiff::Timestamp;
use serde::Deserialize;

use crate::{Fingerprint, Kind, Mode, Operation, Record, Status};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Transaction {
    #[serde(rename = "ID")]
    id: String,
    #[serde(rename = "TType")]
    kind: i64,
    operations: Option<Vec<FileOperation>>,
    #[serde(default)]
    irreversible: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct FileOperation {
    op_type: i64,
    file: FileEntry,
    #[serde(default)]
    dest_path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct FileEntry {
    root_dir: String,
    source_path: String,
    #[serde(default)]
    size: i64,
}

/// Lines that can't be read are left out: this file is only ever read.
pub(crate) fn history(data_dir: &Path) -> Vec<Record> {
    let text = std::fs::read_to_string(data_dir.join("history")).unwrap_or_default();
    let lines: Vec<Transaction> = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
    let undone: Vec<&str> = lines.iter().filter(|line| line.kind == 1).map(|line| line.id.as_str()).collect();
    let records = lines.iter().enumerate().filter(|(_, line)| line.kind == 0);
    records.filter_map(|(n, line)| record(n, line, undone.contains(&line.id.as_str()))).collect()
}

/// v0.7.0 wrote `2026-01-02T15:04:05Z`, and earlier versions `2026-01-02 15:04:05.6 +0100 CET m=+1.2`.
fn time(id: &str) -> Option<Timestamp> {
    let spaced = || {
        let mut parts = id.split(' ');
        let text = format!("{} {} {}", parts.next()?, parts.next()?, parts.next()?);
        Timestamp::strptime("%Y-%m-%d %H:%M:%S%.f %z", text).ok()
    };
    id.parse().ok().or_else(spaced)
}

fn record(n: usize, line: &Transaction, undone: bool) -> Option<Record> {
    let list = line.operations.as_deref()?;
    let root = Path::new(&list.first()?.file.root_dir);
    let inside = |path: &str| Some(Path::new(path).strip_prefix(root).ok()?.to_str()?.replace('\\', "/"));
    let mut mode = Mode::Sort;
    let mut operations = Vec::new();
    for op in list {
        let kind = match op.op_type {
            0 => Kind::Move,
            1 => Kind::Rename,
            2 => Kind::Dedupe,
            _ => continue,
        };
        mode = match kind {
            Kind::Move | Kind::Trash | Kind::Tag => mode,
            Kind::Rename => Mode::Rename,
            Kind::Dedupe => Mode::Duplicates,
        };
        let (Some(source), Some(destination)) = (inside(&op.file.source_path), inside(&op.dest_path)) else {
            continue;
        };
        let size = u64::try_from(op.file.size).unwrap_or_default();
        operations.push(Operation {
            id: format!("{}_{}", line.id, operations.len()),
            kind,
            source,
            destination,
            size,
            fingerprint: Fingerprint { size, ..Fingerprint::default() },
            reason: String::new(),
            group_id: String::new(),
            with: String::new(),
            trashed: String::new(),
            run: String::new(),
            convert: String::new(),
            converted: None,
            original: None,
            copy: String::new(),
            zip: String::new(),
            created_zip: false,
            entry: String::new(),
            copied: None,
            optional: false,
            folder: false,
            tags: Vec::new(),
            untag: Vec::new(),
            rule: None,
        });
    }
    // Deleted files can't be put back, and v0.7.0 didn't always say what it had deleted.
    if line.irreversible || operations.is_empty() {
        return None;
    }
    Some(Record {
        id: line.id.clone(),
        root: root.to_str()?.to_owned(),
        root_fingerprint: Fingerprint::default(),
        mode,
        status: Status::Done,
        rules: Vec::new(),
        // v0.7.0 and before used the time as the id. Otherwise keep the order.
        created_at: time(&line.id).or_else(|| Timestamp::from_second(i64::try_from(n).unwrap_or_default()).ok())?,
        operations,
        created_folders: Vec::new(),
        skipped: Vec::new(),
        warnings: Vec::new(),
        undo_of: None,
        undone_by: undone.then(|| line.id.clone()),
        arrivals: false,
        dropped: false,
        into: String::new(),
        notes: Vec::new(),
        put_back: Vec::new(),
        seq: 0,
        batch: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_keeps_its_time_in_both_ways_of_writing_it() {
        let expected: Timestamp = "2025-03-04T09:30:00.5Z".parse().unwrap();
        for id in [
            "2025-03-04T09:30:00.5Z",
            "2025-03-04 15:00:00.5 +0530 IST m=+1.224496353",
            "2025-03-04 09:30:00.5 +0000 UTC",
        ] {
            assert_eq!(time(id), Some(expected), "{id}");
        }
        assert_eq!(time("a0e89284-6cd2"), None);
    }
}
