//! Hashing file contents, and remembering the results.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::platform::{Stat, stat, stat_open};
use crate::sorta::Job;
use crate::{Error, Fingerprint, Result};

pub(crate) fn hex(bytes: impl AsRef<[u8]>) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let bytes = bytes.as_ref();
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    out
}

pub(crate) fn sha256(bytes: impl AsRef<[u8]>) -> String {
    hex(Sha256::digest(bytes))
}

/// Hashes the first `limit` bytes of an open file.
pub(crate) fn hash_open(file: &mut File, limit: u64, job: &Job) -> Result<String> {
    let failed = |e: io::Error| Error::new("command_error", format!("cannot read file: {e}"));
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 128 * 1024];
    let mut left = limit;
    while left > 0 {
        job.check()?;
        let want = buffer.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let n = match file.read(&mut buffer[..want]) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(failed(e)),
        };
        hasher.update(&buffer[..n]);
        left -= n as u64;
    }
    Ok(hex(hasher.finalize()))
}

/// Hashes the first `limit` bytes of a file, or fails if it isn't the file the scan saw or
/// changes while being read.
pub(crate) fn hash_unchanged(path: &Path, rel: &str, expected: &Fingerprint, limit: u64, job: &Job) -> Result<String> {
    let failed = |e: io::Error| Error::io(path, &e);
    let check = |stat: &Stat| {
        if stat.is_file() && expected.same_metadata(&stat.into()) { Ok(()) } else { Err(Error::file_changed(rel)) }
    };
    check(&stat(path).map_err(failed)?)?;
    let mut file = File::open(path).map_err(failed)?;
    check(&stat_open(&file).map_err(failed)?)?;
    let hash = hash_open(&mut file, limit, job)?;
    check(&stat_open(&file).map_err(failed)?)?;
    check(&stat(path).map_err(failed)?)?;
    Ok(hash)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CacheKey {
    size: u64,
    mod_time: i64,
    inode: u64,
    device: u64,
    change_time: i64,
}

impl From<&Stat> for CacheKey {
    fn from(stat: &Stat) -> Self {
        CacheKey {
            size: stat.size,
            mod_time: stat.mod_time,
            inode: stat.inode,
            device: stat.device,
            change_time: stat.change_time,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheEntry {
    fingerprint: CacheKey,
    hash: String,
}

/// Content hashes from earlier scans. It only speeds up previews: files are hashed again before
/// they move.
pub(crate) struct HashCache {
    path: PathBuf,
    entries: BTreeMap<String, CacheEntry>,
    changed: bool,
}

impl HashCache {
    /// A missing or damaged cache is an empty one.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("hash-cache.json");
        let entries = std::fs::read(&path).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        HashCache { path, entries, changed: false }
    }

    pub fn get(&self, path: &Path, stat: &Stat) -> Option<&str> {
        let entry = self.entries.get(path.to_str()?)?;
        let valid = entry.hash.len() == 64 && entry.hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        (valid && entry.fingerprint == stat.into()).then_some(&entry.hash)
    }

    pub fn put(&mut self, path: &Path, stat: &Stat, hash: &str) {
        if let Some(path) = path.to_str() {
            self.entries.insert(path.to_owned(), CacheEntry { fingerprint: stat.into(), hash: hash.to_owned() });
            self.changed = true;
        }
    }

    pub fn save(&mut self) -> io::Result<()> {
        if self.changed {
            write_atomic(&self.path, &serde_json::to_vec(&self.entries)?)?;
            self.changed = false;
        }
        Ok(())
    }
}

/// Puts the names in a folder safely on disk, so that a power cut can't undo a rename into it. Where the system or
/// the disk can't, nothing happens. Windows has no such call for a folder.
pub(crate) fn sync_folder(folder: &Path) {
    #[cfg(unix)]
    if let Ok(folder) = File::open(folder) {
        let _ = folder.sync_all();
    }
    #[cfg(not(unix))]
    let _ = folder;
}

/// Replaces a file in one step, so a crash leaves the old one or the new one.
pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".sorta-{}.tmp", uuid::Uuid::new_v4().simple()));
    let write = || {
        let mut file = File::create_new(&temp)?;
        if let Ok(old) = path.metadata() {
            file.set_permissions(old.permissions())?;
        }
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}
