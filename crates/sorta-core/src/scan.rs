use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::ignore::Ignore;
use crate::platform::{FileKind, Stat, stat, unsupported};
use crate::sorta::Job;
use crate::{Error, Fingerprint, Progress, Result, Skipped, paths};

#[derive(Debug, Clone)]
pub(crate) struct FoundFile {
    pub rel: String,
    pub path: PathBuf,
    pub fingerprint: Fingerprint,
}

#[derive(Debug, Default)]
pub(crate) struct Scan {
    pub files: Vec<FoundFile>,
    pub skipped: Vec<Skipped>,
    /// Folders that were not looked into because of the depth limit.
    pub closed_folders: usize,
}

/// Folders that a Mac shows as a single file.
pub(crate) fn is_package(name: &str) -> bool {
    const PACKAGES: [&str; 17] = [
        ".app",
        ".photoslibrary",
        ".photolibrary",
        ".framework",
        ".bundle",
        ".pkg",
        ".xcodeproj",
        ".xcworkspace",
        ".xcassets",
        ".playground",
        ".rtfd",
        ".logicx",
        ".pages",
        ".numbers",
        ".key",
        ".sparsebundle",
        ".download",
    ];
    PACKAGES.contains(&paths::split_extension(name).1.to_lowercase().as_str())
}

fn is_placeholder(name: &str) -> bool {
    let name = name.to_lowercase();
    name.ends_with(".icloud") || name.ends_with(".download")
}

/// Finds the files that may be organized, in path order. `max_depth` 0 stays in the top folder.
pub(crate) fn scan(root: &Path, max_depth: usize, ignore: &Ignore, job: &Job) -> Result<Scan> {
    let top = stat(root).map_err(|e| Error::io(root, &e))?;
    let mut scanner =
        Scanner { device: top.device, max_depth, ignore, job, seen: HashSet::new(), found: Scan::default() };
    scanner.folder(root, None, &top, 0)?;
    let mut found = scanner.found;
    found.files.sort_by(|a, b| a.rel.cmp(&b.rel));
    let total = found.files.len();
    job.report(Progress { stage: "discovery", completed: total, total });
    Ok(found)
}

/// Finds the files directly in one folder below the root. A folder that is ignored has none.
pub(crate) fn scan_folder(root: &Path, rel: &str, ignore: &Ignore, job: &Job) -> Result<Vec<FoundFile>> {
    let Ok(top) = stat(root) else { return Ok(Vec::new()) };
    // Each folder on the way has to be a real one on the same disk.
    for ancestor in paths::ancestors(rel) {
        let found = stat(&paths::on_disk(root, ancestor));
        let open = found.is_ok_and(|found| found.is_dir() && !found.hidden && found.device == top.device);
        if !open || paths::name(ancestor).starts_with('.') || ignore.explain(ancestor, true).is_some() {
            return Ok(Vec::new());
        }
    }
    let path = paths::on_disk(root, rel);
    let mut scanner =
        Scanner { device: top.device, max_depth: 0, ignore, job, seen: HashSet::new(), found: Scan::default() };
    match stat(&path) {
        Ok(found) => scanner.folder(&path, Some(rel), &found, 0)?,
        Err(_) => return Ok(Vec::new()),
    }
    let mut files = scanner.found.files;
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(files)
}

struct Scanner<'a> {
    device: u64,
    max_depth: usize,
    ignore: &'a Ignore,
    job: &'a Job<'a>,
    /// Folders already visited, so a loop ends.
    seen: HashSet<(u64, u64)>,
    found: Scan,
}

impl Scanner<'_> {
    fn folder(&mut self, path: &Path, rel: Option<&str>, stat: &Stat, depth: usize) -> Result<()> {
        if stat.device != self.device {
            self.skip("on another disk", rel);
            return Ok(());
        }
        if !self.seen.insert((stat.device, stat.inode)) {
            self.skip("already visited", rel);
            return Ok(());
        }
        let entries = match std::fs::read_dir(path) {
            Ok(entries) => entries,
            Err(e) if rel.is_some() => {
                self.skip(&format!("cannot open this folder: {e}"), rel);
                return Ok(());
            }
            Err(e) => return Err(Error::io(path, &e)),
        };
        for entry in entries {
            self.job.check()?;
            let entry = entry.map_err(|e| Error::io(path, &e))?;
            self.entry(&entry.path(), &entry.file_name(), rel, depth)?;
        }
        Ok(())
    }

    fn entry(&mut self, path: &Path, name: &std::ffi::OsStr, parent: Option<&str>, depth: usize) -> Result<()> {
        let lossy = name.to_string_lossy();
        if lossy.starts_with('.') {
            return Ok(());
        }
        let rel = paths::join(parent, &lossy);
        // Plans store paths as text, so a name that can't round-trip can't be moved safely.
        if name.to_str().is_none() || lossy.contains('\\') {
            self.skip("unsupported name", Some(&rel));
            return Ok(());
        }
        let stat = match stat(path) {
            Ok(stat) => stat,
            // Deleted while scanning.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                self.skip(&format!("cannot read: {e}"), Some(&rel));
                return Ok(());
            }
        };
        if stat.kind == FileKind::Symlink {
            self.skip("symbolic link", Some(&rel));
            return Ok(());
        }
        if stat.hidden || self.ignore.explain(&rel, stat.is_dir()).is_some() {
            return Ok(());
        }
        if is_placeholder(&lossy) || stat.is_dir() && is_package(&lossy) {
            self.skip("app, package or cloud placeholder", Some(&rel));
            return Ok(());
        }
        if let Some(reason) = unsupported(path).map_err(|e| Error::io(path, &e))? {
            self.skip(reason, Some(&rel));
            return Ok(());
        }
        match stat.kind {
            FileKind::Dir if depth < self.max_depth => self.folder(path, Some(&rel), &stat, depth + 1)?,
            FileKind::Dir => self.found.closed_folders += 1,
            FileKind::File if stat.device == self.device => {
                self.found.files.push(FoundFile { rel, path: path.to_owned(), fingerprint: (&stat).into() });
                if self.found.files.len().is_multiple_of(250) {
                    self.job.report(Progress { stage: "discovery", completed: self.found.files.len(), total: 0 });
                }
            }
            FileKind::File => self.skip("on another disk", Some(&rel)),
            _ => self.skip("unsupported file type", Some(&rel)),
        }
        Ok(())
    }

    fn skip(&mut self, reason: &str, rel: Option<&str>) {
        self.found.skipped.push(Skipped { path: rel.unwrap_or(".").to_owned(), reason: reason.to_owned() });
    }
}
