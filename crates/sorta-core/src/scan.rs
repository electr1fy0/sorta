use crate::i18n::tr;
use crate::t;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::folders::Inside;
use crate::guard::{Names, is_housekeeping, is_package, is_system, whole};
use crate::ignore::{Ignore, OWN_RULES};
use crate::platform::{FileKind, Stat, stat, unsupported};
use crate::sorta::Job;
use crate::{Error, Fingerprint, Progress, Result, Skipped, paths};

#[derive(Debug, Clone)]
pub(crate) struct FoundFile {
    pub rel: String,
    pub path: PathBuf,
    /// For a folder, the size of all that is in it, and the last time that something in it changed.
    pub fingerprint: Fingerprint,
    /// It is a folder, and this is what is in it.
    pub folder: Option<Arc<Inside>>,
}

#[derive(Debug, Default)]
pub(crate) struct Scan {
    pub files: Vec<FoundFile>,
    pub skipped: Vec<Skipped>,
    /// Web pages with a folder of pictures next to them, which they only find there.
    pub pages: HashSet<String>,
    /// Folders that were not looked into because of the depth limit.
    pub closed_folders: usize,
    /// The folders in `skipped` that the system didn't let us read.
    pub unread: HashSet<String>,
}

fn is_placeholder(name: &str) -> bool {
    let name = name.to_lowercase();
    name.ends_with(".icloud") || name.ends_with(".download")
}

/// Finds the files that may be organized, in path order. `max_depth` 0 stays in the top folder. With `open`, it
/// also looks into projects and other folders that are one thing, for lists that change nothing.
pub(crate) fn scan(root: &Path, max_depth: usize, open: bool, ignore: &Ignore, job: &Job) -> Result<Scan> {
    let top = stat(root).map_err(|e| Error::io(root, &e))?;
    let mut scanner = Scanner::new(&top, max_depth, open, ignore, job);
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
        let theirs = ignore.has_own_rules(&paths::on_disk(root, ancestor));
        if !open || theirs || paths::name(ancestor).starts_with('.') || ignore.explain(ancestor, true).is_some() {
            return Ok(Vec::new());
        }
    }
    // Rules fill this folder with all kinds of files, so a hint of a project isn't enough.
    if crate::guard::closed_above(root, rel, true).is_some() {
        return Ok(Vec::new());
    }
    let path = paths::on_disk(root, rel);
    let mut scanner = Scanner::new(&top, 0, true, ignore, job);
    match stat(&path) {
        Ok(found) => scanner.folder(&path, Some(rel), &found, 0)?,
        Err(_) => return Ok(Vec::new()),
    }
    let mut files = scanner.found.files;
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(files)
}

/// Finds the files directly in one folder, which `rel` stands for in their paths. `device` is the disk that they
/// have to be on.
pub(crate) fn scan_files(path: &Path, rel: Option<&str>, device: u64, ignore: &Ignore, job: &Job) -> Result<Scan> {
    let top = stat(path).map_err(|e| Error::io(path, &e))?;
    let mut scanner = Scanner::new(&top, 0, true, ignore, job);
    scanner.device = device;
    scanner.folder(path, rel, &top, 0)?;
    Ok(scanner.found)
}

struct Scanner<'a> {
    device: u64,
    max_depth: usize,
    open: bool,
    home: Option<PathBuf>,
    ignore: &'a Ignore,
    job: &'a Job<'a>,
    /// Folders already visited, so a loop ends.
    seen: HashSet<(u64, u64)>,
    found: Scan,
}

impl<'a> Scanner<'a> {
    fn new(top: &Stat, max_depth: usize, open: bool, ignore: &'a Ignore, job: &'a Job<'a>) -> Self {
        let home = std::env::home_dir().and_then(|home| dunce::canonicalize(home).ok());
        let device = top.device;
        Scanner { device, max_depth, open, home, ignore, job, seen: HashSet::new(), found: Scan::default() }
    }

    fn folder(&mut self, path: &Path, rel: Option<&str>, stat: &Stat, depth: usize) -> Result<()> {
        if stat.device != self.device {
            self.skip(t!("on another disk"), rel);
            return Ok(());
        }
        if !self.seen.insert((stat.device, stat.inode)) {
            self.skip(t!("already visited"), rel);
            return Ok(());
        }
        let entries = match std::fs::read_dir(path) {
            Ok(entries) => entries,
            Err(e) if rel.is_some() => {
                self.skip(&t!("cannot open this folder: {error}", error = e), rel);
                self.found.unread.extend(rel.map(str::to_owned));
                return Ok(());
            }
            Err(e) => return Err(Error::io(path, &e)),
        };
        let mut names = Names::default();
        let mut found = Vec::new();
        for entry in entries {
            self.job.check()?;
            match entry {
                Ok(entry) => {
                    names.add(&entry.file_name().to_string_lossy());
                    found.push(entry);
                }
                Err(e) => {
                    self.skip(&t!("cannot read all of this folder: {error}", error = e), rel);
                    self.found.unread.extend(rel.map(str::to_owned));
                    break;
                }
            }
        }
        if !self.open
            && rel.is_some()
            && let Some(kind) = whole(path, &names, false)
        {
            self.skip(kind, rel);
            return Ok(());
        }
        for entry in found {
            self.job.check()?;
            self.entry(&entry.path(), &entry.file_name(), &names, rel, depth)?;
        }
        Ok(())
    }

    fn entry(
        &mut self,
        path: &Path,
        name: &std::ffi::OsStr,
        siblings: &Names,
        parent: Option<&str>,
        depth: usize,
    ) -> Result<()> {
        let lossy = name.to_string_lossy();
        if lossy.starts_with('.') || is_housekeeping(&lossy) {
            return Ok(());
        }
        let rel = paths::join(parent, &lossy);
        // Plans store paths as text, so a name that can't round-trip can't be moved safely.
        if name.to_str().is_none() || paths::validate(&rel).is_err() {
            self.skip(t!("unsupported name"), Some(&rel));
            return Ok(());
        }
        let stat = match stat(path) {
            Ok(stat) => stat,
            // Deleted while scanning.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                self.skip(&t!("cannot read: {error}", error = e), Some(&rel));
                return Ok(());
            }
        };
        if stat.kind == FileKind::Symlink {
            self.skip(t!("symbolic link"), Some(&rel));
            return Ok(());
        }
        if stat.hidden || self.ignore.explain(&rel, stat.is_dir()).is_some() {
            return Ok(());
        }
        if is_placeholder(&lossy) || stat.is_dir() && is_package(&lossy) {
            self.skip(t!("app, package or cloud placeholder"), Some(&rel));
            return Ok(());
        }
        if siblings.unfinished(&lossy) {
            self.skip(t!("still downloading"), Some(&rel));
            return Ok(());
        }
        if stat.is_dir() && self.max_depth > 0 {
            if is_system(path, self.home.as_deref()) {
                self.skip(t!("belongs to the system"), Some(&rel));
                return Ok(());
            }
            if let Some(page) = siblings.page_of(&lossy).filter(|_| !self.open) {
                self.skip(&t!("part of the saved page {page}", page = page), Some(&rel));
                return Ok(());
            }
        }
        match unsupported(path) {
            Ok(None) => {}
            Ok(Some(reason)) => {
                self.skip(reason, Some(&rel));
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                self.skip(&t!("cannot read: {error}", error = e), Some(&rel));
                return Ok(());
            }
        }
        if stat.is_dir() && depth < self.max_depth && self.ignore.has_own_rules(path) {
            self.skip(tr(OWN_RULES), Some(&rel));
            return Ok(());
        }
        match stat.kind {
            FileKind::Dir if depth < self.max_depth => self.folder(path, Some(&rel), &stat, depth + 1)?,
            FileKind::Dir => self.found.closed_folders += 1,
            FileKind::File if stat.device == self.device => {
                if siblings.folder_of(&lossy) {
                    self.found.pages.insert(rel.clone());
                }
                self.found.files.push(FoundFile {
                    rel,
                    path: path.to_owned(),
                    fingerprint: (&stat).into(),
                    folder: None,
                });
                if self.found.files.len().is_multiple_of(250) {
                    self.job.report(Progress { stage: "discovery", completed: self.found.files.len(), total: 0 });
                }
            }
            FileKind::File => self.skip(t!("on another disk"), Some(&rel)),
            _ => self.skip(t!("unsupported file type"), Some(&rel)),
        }
        Ok(())
    }

    fn skip(&mut self, reason: &str, rel: Option<&str>) {
        self.found.skipped.push(Skipped { path: rel.unwrap_or(".").to_owned(), reason: reason.to_owned() });
    }
}
