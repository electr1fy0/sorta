//! Unzipping an archive into a folder of its own. Whatever is in the archive, nothing is written outside that
//! folder and nothing that was there is changed.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::platform::rename_new;

/// More than this is taken for an archive that was made to fill the disk.
const MOST_BYTES: u64 = 20 << 30;
const MOST_FILES: usize = 100_000;

pub fn can_unzip(name: &str) -> bool {
    Path::new(name).extension().is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
}

/// Unzips `archive` into a new folder in `parent`, named after it, and returns that folder. The archive stays.
/// If anything is wrong, nothing is left behind.
pub fn unzip(archive: &Path, parent: &Path) -> Result<PathBuf, String> {
    let failed = |e: &dyn std::fmt::Display| format!("couldn't unzip: {e}");
    let mut zip = ZipArchive::new(File::open(archive).map_err(|e| failed(&e))?).map_err(|e| failed(&e))?;
    if zip.len() > MOST_FILES {
        return Err("couldn't unzip: it has too many files".into());
    }
    std::fs::create_dir_all(parent).map_err(|e| failed(&e))?;
    let name = archive.file_stem().and_then(|name| name.to_str()).filter(|name| !name.trim_matches('.').is_empty());
    let name = name.unwrap_or("Unzipped");
    // Hidden, so that it is never sorted while it fills.
    let staging = parent.join(format!(".sorta-unzip-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&staging).map_err(|e| failed(&e))?;
    let result = extract(&mut zip, &staging, Origin::of(archive), MOST_BYTES).and_then(|()| {
        // An archive of one folder with the archive's name would otherwise be a folder in a folder.
        let inner = staging.join(name);
        let only = std::fs::read_dir(&staging).map_err(|e| failed(&e))?.count() == 1;
        place(if only && inner.is_dir() { &inner } else { &staging }, parent, name).map_err(|e| failed(&e))
    });
    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result
}

fn extract(zip: &mut ZipArchive<File>, into: &Path, origin: Origin, mut left: u64) -> Result<(), String> {
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|e| format!("couldn't unzip: {e}"))?;
        let Some(name) = entry.enclosed_name() else {
            return Err("couldn't unzip: it has a file that would land outside its folder".into());
        };
        // A link could point anywhere, and what a Mac puts aside isn't one of the files.
        if entry.is_symlink() || name.starts_with("__MACOSX") {
            continue;
        }
        let path = into.join(&name);
        let failed = |e: io::Error| format!("couldn't unzip {}: {e}", name.display());
        if entry.is_dir() {
            std::fs::create_dir_all(&path).map_err(failed)?;
            continue;
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(failed)?;
        }
        let mut file = File::create_new(&path).map_err(failed)?;
        // The size that the archive states can't be trusted.
        let written = io::copy(&mut (&mut entry).take(left.saturating_add(1)), &mut file).map_err(failed)?;
        left = left.checked_sub(written).ok_or("couldn't unzip: it is too large")?;
        #[cfg(unix)]
        if entry.unix_mode().is_some_and(|mode| mode & 0o111 != 0) {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o755));
        }
        origin.mark(&path);
    }
    Ok(())
}

fn place(folder: &Path, parent: &Path, name: &str) -> io::Result<PathBuf> {
    for n in 1..1000 {
        let to = parent.join(if n == 1 { name.to_owned() } else { format!("{name} {n}") });
        match rename_new(folder, &to) {
            Ok(()) => return Ok(to),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// A copy or an unzipped folder that a rule made, as it was then, so that undo only takes it back untouched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    /// Below the plan's root, or in full.
    pub path: String,
    /// Folders that were made to hold it, parents first. Undo removes the empty ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
    entries: u64,
    bytes: u64,
    /// The latest change to any of them, in nanoseconds since the Unix epoch.
    changed: i128,
}

impl Made {
    /// The file or folder at `at`, which is called `path` in the plan.
    pub(crate) fn of(at: &Path, path: String) -> io::Result<Self> {
        let mut made = Made { path, folders: Vec::new(), entries: 0, bytes: 0, changed: 0 };
        let meta = at.symlink_metadata()?;
        if meta.is_dir() {
            made.count(at)?;
        } else {
            made.add(&meta)?;
        }
        Ok(made)
    }

    /// Whether what is at `at` now is as it was made.
    pub(crate) fn untouched(&self, at: &Path) -> io::Result<bool> {
        let now = Made::of(at, self.path.clone())?;
        Ok((now.entries, now.bytes, now.changed) == (self.entries, self.bytes, self.changed))
    }

    fn add(&mut self, meta: &std::fs::Metadata) -> io::Result<()> {
        self.entries += 1;
        if !meta.is_dir() {
            self.bytes += meta.len();
            let changed = meta.modified()?.duration_since(std::time::UNIX_EPOCH);
            self.changed = self.changed.max(changed.map_or(0, |since| since.as_nanos().cast_signed()));
        }
        Ok(())
    }

    fn count(&mut self, folder: &Path) -> io::Result<()> {
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            // A Mac writes this into every folder that someone looks into.
            if entry.file_name() == ".DS_Store" {
                continue;
            }
            let meta = entry.metadata()?;
            self.add(&meta)?;
            if meta.is_dir() {
                self.count(&entry.path())?;
            }
        }
        Ok(())
    }
}

/// The note that the system keeps on a download. Without it on the unzipped files, a Mac and Windows would
/// open a downloaded program without asking.
struct Origin(Option<Vec<u8>>);

#[cfg(target_os = "macos")]
impl Origin {
    const NAME: &str = "com.apple.quarantine";

    fn of(archive: &Path) -> Self {
        Origin(xattr::get(archive, Self::NAME).ok().flatten())
    }

    fn mark(&self, file: &Path) {
        if let Some(note) = &self.0 {
            let _ = xattr::set(file, Self::NAME, note);
        }
    }
}

#[cfg(windows)]
impl Origin {
    fn stream(file: &Path) -> PathBuf {
        let mut path = file.as_os_str().to_owned();
        path.push(":Zone.Identifier");
        path.into()
    }

    fn of(archive: &Path) -> Self {
        Origin(std::fs::read(Self::stream(archive)).ok())
    }

    fn mark(&self, file: &Path) {
        if let Some(note) = &self.0 {
            let _ = std::fs::write(Self::stream(file), note);
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
impl Origin {
    fn of(_: &Path) -> Self {
        Origin(None)
    }

    fn mark(&self, _: &Path) {
        let _ = &self.0;
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::write::SimpleFileOptions;

    use super::*;

    fn make(path: &Path, files: &[(&str, &str)]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        for (name, content) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn a_new_folder_each_time_and_no_folder_in_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("trip.zip");
        make(&archive, &[("trip/a.txt", "a"), ("trip/more/b.txt", "b")]);
        let first = unzip(&archive, dir.path()).unwrap();
        assert_eq!(first, dir.path().join("trip"));
        assert_eq!(std::fs::read_to_string(first.join("more/b.txt")).unwrap(), "b");
        assert_eq!(unzip(&archive, dir.path()).unwrap(), dir.path().join("trip 2"));
        assert!(archive.exists());
    }

    #[test]
    fn nothing_lands_outside_and_a_bad_archive_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("in");
        std::fs::create_dir(&inner).unwrap();
        let archive = inner.join("bad.zip");
        make(&archive, &[("ok.txt", "a"), ("../../out.txt", "b")]);
        assert!(unzip(&archive, &inner).is_err());
        assert!(!dir.path().join("out.txt").exists());
        assert_eq!(std::fs::read_dir(&inner).unwrap().count(), 1, "only the archive");

        std::fs::write(&archive, "not a zip").unwrap();
        assert!(unzip(&archive, &inner).is_err());
    }

    #[test]
    fn an_archive_that_is_too_large_stops() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("big.zip");
        make(&archive, &[("a", "12345"), ("b", "67890")]);
        let mut zip = ZipArchive::new(File::open(&archive).unwrap()).unwrap();
        assert!(extract(&mut zip, dir.path(), Origin::of(&archive), 8).is_err());
    }
}
