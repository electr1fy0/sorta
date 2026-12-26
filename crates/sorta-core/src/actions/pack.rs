//! A rule that puts files into a zip. The file as it was goes to the system's Trash, so that undo can bring it
//! back exactly. If someone emptied the Trash, undo takes it out of the zip again.
//!
//! A zip is never changed in place: a new one is written next to it, read back, and then takes its name.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use jiff::tz::TimeZone;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::hash::{hex, sync_folder};
use crate::{is_elsewhere, paths};

/// The ending of what a rule packs files into.
pub(crate) const ENDING: &str = ".zip";

/// A file to put into a zip, under the name `entry`.
pub(crate) struct Packing {
    pub from: PathBuf,
    pub entry: String,
    pub sha256: String,
    /// Nanoseconds since the Unix epoch.
    pub mod_time: i64,
}

/// Where the zip of a rule's folder is.
pub(crate) fn zip_of(folder: &str) -> String {
    let folder = folder.trim_end_matches('/');
    let has_ending = folder.to_lowercase().ends_with(ENDING);
    if has_ending { folder.to_owned() } else { format!("{folder}{ENDING}") }
}

fn open(zip: &Path) -> io::Result<Option<ZipArchive<File>>> {
    match zip.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
        Ok(found) if !found.is_file() => Err(io::Error::other("not a file")),
        Ok(_) => ZipArchive::new(File::open(zip)?).map(Some).map_err(io::Error::from),
    }
}

/// The names in a zip, in lower case. There are none if there is no zip yet.
pub(crate) fn names(zip: &Path) -> io::Result<HashSet<String>> {
    let archive = open(zip)?;
    Ok(archive.iter().flat_map(ZipArchive::file_names).map(str::to_lowercase).collect())
}

/// `name`, or `name 2` and so on, that isn't taken yet. It is taken from now on.
pub(crate) fn free_name(taken: &mut HashSet<String>, name: &str) -> String {
    let (stem, ending) = paths::split_extension(name);
    let mut free = name.to_owned();
    let mut n = 1;
    while !taken.insert(free.to_lowercase()) {
        n += 1;
        free = format!("{stem} {n}{ending}");
    }
    free
}

fn digest(mut from: impl Read, mut to: impl Write) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        match from.read(&mut buffer)? {
            0 => return Ok(hex(hash.finalize())),
            read => {
                hash.update(&buffer[..read]);
                to.write_all(&buffer[..read])?;
            }
        }
    }
}

/// How to store a file. What is compressed already only takes longer to compress again.
fn options(name: &str, size: u64, mod_time: i64) -> SimpleFileOptions {
    const PACKED: [&str; 18] = [
        ".zip", ".gz", ".xz", ".zst", ".7z", ".rar", ".bz2", ".jpg", ".jpeg", ".heic", ".webp", ".mp4", ".mov", ".mkv",
        ".mp3", ".m4a", ".dmg", ".docx",
    ];
    let lower = name.to_lowercase();
    let method = match PACKED.iter().any(|ending| lower.ends_with(ending)) {
        true => CompressionMethod::Stored,
        false => CompressionMethod::Deflated,
    };
    let options = SimpleFileOptions::default().compression_method(method).large_file(size >= u64::from(u32::MAX));
    let time = Timestamp::from_nanosecond(i128::from(mod_time)).ok().map(|time| time.to_zoned(TimeZone::system()));
    let time = time.and_then(|time| {
        let part = |number: i8| number.unsigned_abs();
        let year = u16::try_from(time.year()).ok()?;
        let (month, day) = (part(time.month()), part(time.day()));
        zip::DateTime::from_date_and_time(year, month, day, part(time.hour()), part(time.minute()), part(time.second()))
            .ok()
    });
    time.map_or(options, |time| options.last_modified_time(time))
}

/// Writes a new zip at `temp` with what `fill` puts into it, checks it, and gives it the name `zip`.
fn rewrite(
    zip: &Path,
    temp: &Path,
    added: &[Packing],
    before_publish: impl FnOnce(&Path) -> io::Result<()>,
    fill: impl FnOnce(&mut ZipWriter<File>) -> io::Result<()>,
    check: impl FnOnce(&mut ZipArchive<File>) -> io::Result<()>,
) -> io::Result<()> {
    let before = zip.metadata().ok().map(|found| (found.len(), found.modified().ok()));
    let output = super::create_private(temp)?;
    let written = (|| {
        let mut writer = ZipWriter::new(output);
        fill(&mut writer)?;
        let output = writer.finish()?;
        check(&mut ZipArchive::new(File::open(temp)?)?)?;
        // Keep the temporary archive private until it has been checked. Appending
        // private files to a shared archive must not make them shared as well.
        #[cfg(unix)]
        if before.is_some() {
            use std::os::unix::fs::PermissionsExt;
            let mut mode = zip.metadata()?.permissions().mode() & 0o666;
            for file in added {
                mode &= file.from.metadata()?.permissions().mode();
            }
            output.set_permissions(fs::Permissions::from_mode(mode))?;
        }
        #[cfg(not(unix))]
        let _ = added;
        output.sync_all()?;
        drop(output);
        before_publish(temp)?;
        // Someone else may have changed it while this was written.
        if zip.metadata().ok().map(|found| (found.len(), found.modified().ok())) != before {
            return Err(io::Error::other("it changed"));
        }
        if before.is_none() { crate::platform::rename_new(temp, zip) } else { fs::rename(temp, zip) }
    })();
    if written.is_err() {
        let _ = fs::remove_file(temp);
    } else if let Some(folder) = zip.parent() {
        sync_folder(folder);
    }
    written
}

/// Puts files into a zip, which is made if it isn't there. Their names have to be free in it.
pub(crate) fn add(
    zip: &Path,
    files: &[Packing],
    temp: &Path,
    created: bool,
    before_publish: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let mut old = open(zip)?;
    if old.is_none() != created {
        return Err(io::Error::other("the archive changed after preview"));
    }
    let fill = |writer: &mut ZipWriter<File>| {
        if let Some(old) = &mut old {
            writer.set_raw_comment(old.comment().into())?;
            // As they are: copying them one by one would lose that some are encrypted or links.
            writer.merge_archive(ZipArchive::new(File::open(zip)?)?)?;
        }
        for file in files {
            let from = File::open(&file.from)?;
            let size = from.metadata()?.len();
            let options = options(&file.entry, size, file.mod_time);
            #[cfg(unix)]
            let options = {
                use std::os::unix::fs::PermissionsExt;
                options.unix_permissions(from.metadata()?.permissions().mode() & 0o777)
            };
            writer.start_file(file.entry.as_str(), options)?;
            if digest(from, &mut *writer)? != file.sha256 {
                return Err(io::Error::other("a file changed"));
            }
        }
        Ok(())
    };
    let check = |new: &mut ZipArchive<File>| {
        for file in files {
            if digest(new.by_name(&file.entry)?, io::sink())? != file.sha256 {
                return Err(io::Error::other("the zip doesn't read back"));
            }
        }
        Ok(())
    };
    rewrite(zip, temp, files, before_publish, fill, check)
}

/// Whether the zip has this very file under this name. No more than its size is unpacked, so that an entry that
/// someone swapped for an endless one can't keep this busy.
pub(crate) fn holds(zip: &Path, entry: &str, sha256: &str, size: u64) -> bool {
    let Ok(Some(mut archive)) = open(zip) else { return false };
    let Ok(file) = archive.by_name(entry) else { return false };
    digest(file.take(size.saturating_add(1)), io::sink()).is_ok_and(|found| found == sha256)
}

/// Takes files out of a zip again, if it still has them as they were. A zip that has nothing left goes.
pub(crate) fn remove(zip: &Path, files: &[(&str, &str, u64)], temp: &Path, created: bool) -> io::Result<()> {
    let gone: HashSet<&str> = files
        .iter()
        .filter(|(entry, sha256, size)| holds(zip, entry, sha256, *size))
        .map(|(entry, ..)| *entry)
        .collect();
    let Some(mut old) = open(zip)?.filter(|_| !gone.is_empty()) else { return Ok(()) };
    if created && gone.len() == old.len() && old.comment().is_empty() {
        return fs::remove_file(zip);
    }
    // Entries can only be copied one by one as plain files: an encrypted one would no longer open, and a link
    // would turn into a file. Such a zip stays as it is, with a spare copy of what was to be taken out.
    for i in 0..old.len() {
        let file = old.by_index_raw(i)?;
        if !gone.contains(file.name()) && (file.encrypted() || file.is_symlink()) {
            return Ok(());
        }
    }
    let fill = |writer: &mut ZipWriter<File>| {
        writer.set_raw_comment(old.comment().into())?;
        for i in 0..old.len() {
            let file = old.by_index_raw(i)?;
            if !gone.contains(file.name()) {
                writer.raw_copy_file(file)?;
            }
        }
        Ok(())
    };
    rewrite(zip, temp, &[], |_| Ok(()), fill, |_| Ok(()))
}

/// Writes a file of the zip back to `to`, where nothing may be.
pub(crate) fn extract(
    zip: &Path,
    entry: &str,
    to: &Path,
    (sha256, size): (&str, u64),
    mod_time: i64,
) -> io::Result<()> {
    let mut archive = open(zip)?.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let file = archive.by_name(entry)?;
    // Older archives contain default permissions. Never grant wider access
    // or execution rights based on archive metadata alone.
    #[cfg(unix)]
    let mode = file.unix_mode();
    let mut new = super::create_private(to)?;
    // It can't fill the disk with more than the file was.
    let written = digest(file.take(size.saturating_add(1)), &mut new).and_then(|found| {
        if found != sha256 {
            return Err(io::Error::other("the zip doesn't read back"));
        }
        let nanos = u64::try_from(mod_time).unwrap_or_default();
        new.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_nanos(nanos))?;
        #[cfg(unix)]
        if let Some(mode) = mode {
            use std::os::unix::fs::PermissionsExt;
            new.set_permissions(fs::Permissions::from_mode(mode & 0o600))?;
        }
        new.sync_all()
    });
    if written.is_err() {
        let _ = fs::remove_file(to);
    }
    written
}

/// Whether this can be where a record put something.
pub(crate) fn is_fine(zip: &str) -> bool {
    is_elsewhere(zip) || paths::validate(zip).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Some programs read a zip from its start, by what it says before each entry.
    #[test]
    fn a_zip_that_lost_an_entry_still_says_how_long_the_others_are() {
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("a.zip");
        let mut writer = ZipWriter::new(File::create(&zip).unwrap());
        for name in ["a", "b"] {
            writer.start_file(name, SimpleFileOptions::default()).unwrap();
            writer.write_all(name.repeat(1000).as_bytes()).unwrap();
        }
        writer.finish().unwrap();
        let gone = digest("a".repeat(1000).as_bytes(), io::sink()).unwrap();
        remove(&zip, &[("a", &gone, 1000)], &dir.path().join("temp"), false).unwrap();
        let data = fs::read(&zip).unwrap();
        let number = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
        assert_eq!(number(0), 0x0403_4b50);
        assert_eq!(data[6] & 8, 0, "it promises the length after the entry, where there is none");
        assert_eq!(number(22), 1000);
    }

    #[test]
    fn an_entry_that_grew_is_not_unpacked_past_the_size_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let (zip, out) = (dir.path().join("a.zip"), dir.path().join("out"));
        let mut writer = ZipWriter::new(File::create(&zip).unwrap());
        writer.start_file("a", SimpleFileOptions::default()).unwrap();
        writer.write_all(&vec![0; 1 << 20]).unwrap();
        writer.finish().unwrap();
        let whole = digest(&vec![0; 1 << 20][..], io::sink()).unwrap();
        assert!(holds(&zip, "a", &whole, 1 << 20));
        assert!(!holds(&zip, "a", &whole, 10));
        assert!(extract(&zip, "a", &out, (&whole, 10), 0).is_err() && !out.exists());
    }
}
