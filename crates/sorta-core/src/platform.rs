//! What each system says about a file. Only this module and `trash` have system-specific code.

use crate::t;
use std::collections::HashSet;
use std::fs::{File, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileKind {
    File,
    Dir,
    Symlink,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stat {
    pub kind: FileKind,
    pub device: u64,
    pub inode: u64,
    pub size: u64,
    /// Nanoseconds since the Unix epoch.
    pub mod_time: i64,
    /// Changes whenever the file does, even if a program resets `mod_time`.
    pub change_time: i64,
    /// 0 if the system doesn't say.
    pub created: i64,
    /// The system hides it, apart from names that start with a dot.
    pub hidden: bool,
}

impl Stat {
    pub fn is_dir(&self) -> bool {
        self.kind == FileKind::Dir
    }

    pub fn is_file(&self) -> bool {
        self.kind == FileKind::File
    }

    fn new(meta: &Metadata, device: u64, inode: u64, change_time: i64, hidden: bool) -> Self {
        let file_type = meta.file_type();
        let kind = if file_type.is_symlink() {
            FileKind::Symlink
        } else if file_type.is_dir() {
            FileKind::Dir
        } else if file_type.is_file() {
            FileKind::File
        } else {
            FileKind::Other
        };
        let mod_time = meta.modified().map_or(0, nanoseconds);
        let created = meta.created().map_or(0, nanoseconds);
        Stat { kind, device, inode, size: meta.len(), mod_time, change_time, created, hidden }
    }
}

#[cfg(unix)]
pub(crate) use imp::copy_notes;
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn by_inode(root: &Path, inode: u64) -> io::Result<Option<Stat>> {
    Ok(imp::by_inode(root, inode))
}
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) use imp::numbers_below;
pub(crate) use imp::{downloaded_from, is_in_use, stat, stat_open, unsupported};

/// Ask once per batch, only for files that would otherwise move. The system reports device and
/// inode so aliases, accents and newlines in a name don't affect the answer.
#[cfg(target_os = "macos")]
pub(crate) fn written_now<'a>(paths: impl Iterator<Item = &'a Path>) -> HashSet<PathBuf> {
    let files: Vec<_> = paths.filter(|path| path.is_file()).collect();
    let mut written = HashSet::new();
    // Even 128 paths of PATH_MAX bytes leave room for the environment.
    for batch in files.chunks(128) {
        let Ok(output) = std::process::Command::new("/usr/sbin/lsof").args(["-nP", "-FaiD", "--"]).args(batch).output()
        else {
            continue;
        };
        // lsof can exit with 1 when only some of the files are open.
        let text = String::from_utf8_lossy(&output.stdout);
        let mut busy = HashSet::new();
        for record in text.split("\nf").skip(1) {
            let field = |prefix: &str| record.lines().find_map(|line| line.strip_prefix(prefix));
            if matches!(field("a"), Some("w" | "u"))
                && let Some(device) = field("D0x").and_then(|hex| u64::from_str_radix(hex, 16).ok())
                && let Some(inode) = field("i").and_then(|number| number.parse::<u64>().ok())
            {
                busy.insert((device, inode));
            }
        }
        for &path in batch {
            if stat(path).is_ok_and(|file| busy.contains(&(file.device, file.inode))) {
                written.insert(path.to_owned());
            }
        }
    }
    written
}

/// Linux can tell for the programs of this user. Windows says so file by file, see [`is_in_use`].
#[cfg(not(target_os = "macos"))]
pub(crate) fn written_now<'a>(paths: impl Iterator<Item = &'a Path>) -> HashSet<PathBuf> {
    let mut written = HashSet::new();
    if !cfg!(target_os = "linux") {
        return written;
    }
    let wanted: HashSet<&Path> = paths.collect();
    if wanted.is_empty() {
        return written;
    }
    for process in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        for open in std::fs::read_dir(process.path().join("fd")).into_iter().flatten().flatten() {
            let Ok(path) = std::fs::read_link(open.path()) else { continue };
            if !wanted.contains(path.as_path()) {
                continue;
            }
            // The last digit of `flags`, in octal: 0 reads, 1 writes, 2 does both.
            let info =
                std::fs::read_to_string(process.path().join("fdinfo").join(open.file_name())).unwrap_or_default();
            let flags = info.lines().find_map(|line| u32::from_str_radix(line.strip_prefix("flags:")?.trim(), 8).ok());
            if flags.is_some_and(|flags| flags & 3 != 0) {
                written.insert(path);
            }
        }
    }
    written
}

/// Whether the system noted that this file came from the internet, also through an archive that did.
pub(crate) fn is_download(path: &Path) -> bool {
    #[cfg(windows)]
    {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let text = std::fs::read(stream).unwrap_or_default();
        let zone = |line: &str| line.trim().strip_prefix("ZoneId=").is_some_and(|zone| matches!(zone, "3" | "4"));
        if String::from_utf8_lossy(&text).lines().any(zone) {
            return true;
        }
    }
    #[cfg(target_os = "macos")]
    {
        // `0083;5f1c…;Safari;…`. The first bit is for downloads. Text editors quarantine what they save without it.
        let quarantine = xattr::get(path, "com.apple.quarantine").ok().flatten().unwrap_or_default();
        let flags = String::from_utf8_lossy(&quarantine);
        if u32::from_str_radix(flags.split(';').next().unwrap_or_default(), 16).is_ok_and(|flags| flags & 1 != 0) {
            return true;
        }
    }
    !downloaded_from(path).is_empty()
}

/// Whether this is a file whose content is on this computer. Reading one that is only in the cloud would
/// download it.
pub fn is_here(path: &Path) -> bool {
    stat(path).is_ok_and(|stat| stat.is_file()) && matches!(unsupported(path), Ok(None))
}

/// When a file got to where it is, or last changed if that was later, in nanoseconds since the Unix
/// epoch. A download or a file from an archive can say it last changed years ago.
pub(crate) fn arrived(path: &Path, mod_time: i64) -> i64 {
    here(path).map_or(mod_time, |here| here.max(mod_time))
}

/// The same for a single file, at the time `now`. It can also say it last changed years from now, which would
/// keep it new for as long.
pub(crate) fn arrived_by(path: &Path, mod_time: i64, now: i64) -> i64 {
    match here(path) {
        Some(here) if mod_time > now => here,
        _ => arrived(path, mod_time),
    }
}

/// When a file got to where it is, if the system notes that.
fn here(path: &Path) -> Option<i64> {
    let created = path.symlink_metadata().and_then(|meta| meta.created()).ok().map(nanoseconds);
    created.max(imp::added(path))
}

fn nanoseconds(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |n| -n),
    }
}

/// When people last opened files, as far as the system notes it. Reading a file doesn't count, so neither
/// does anything that Sorta or a search index does.
///
/// A Mac notes it on the file when someone opens it. Windows keeps a shortcut to each file that was opened,
/// and Linux desktops keep a list. Programs that don't tell the system are missed, and so is everything while
/// someone turned the list off.
#[derive(Default)]
pub(crate) struct Opened {
    #[cfg(all(unix, not(target_os = "macos")))]
    list: std::sync::OnceLock<std::collections::HashMap<std::path::PathBuf, i64>>,
}

impl Opened {
    #[cfg(target_os = "macos")]
    pub fn at(&self, path: &Path) -> Option<i64> {
        let data = xattr::get(path, "com.apple.lastuseddate#PS").ok()??;
        let number = |at: usize| Some(i64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?));
        number(0)?.checked_mul(1_000_000_000)?.checked_add(number(8)?)
    }

    /// Shortcuts are named after the file alone, so a file of that name elsewhere counts too. While Windows hides
    /// endings, as it does unless someone asks, they don't have it either, and `a.pdf` counts for `a.docx`.
    #[cfg(windows)]
    pub fn at(&self, path: &Path) -> Option<i64> {
        let recent = std::path::PathBuf::from(std::env::var_os("APPDATA")?).join("Microsoft/Windows/Recent");
        let used = |name: &std::ffi::OsStr| {
            let mut name = name.to_owned();
            name.push(".lnk");
            recent.join(name).metadata().and_then(|meta| meta.modified()).ok().map(nanoseconds)
        };
        [path.file_name(), path.file_stem()].into_iter().flatten().filter_map(used).max()
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    pub fn at(&self, path: &Path) -> Option<i64> {
        let list = self.list.get_or_init(|| {
            let home = || std::env::var_os("HOME").map(|home| Path::new(&home).join(".local/share"));
            let data = std::env::var_os("XDG_DATA_HOME").map(std::path::PathBuf::from).filter(|dir| dir.is_absolute());
            let list = data.or_else(home).and_then(|dir| std::fs::read_to_string(dir.join("recently-used.xbel")).ok());
            list.map(|list| recently_used(&list)).unwrap_or_default()
        });
        list.get(path).copied()
    }
}

/// The files in the list of a Linux desktop, and when each was last used.
#[cfg(all(unix, not(target_os = "macos")))]
fn recently_used(list: &str) -> std::collections::HashMap<std::path::PathBuf, i64> {
    use std::os::unix::ffi::OsStringExt;

    let value = |tag: &str, name: &str| -> Option<String> {
        let (_, rest) = tag.split_once(&format!(" {name}=\""))?;
        Some(rest.split_once('"')?.0.replace("&apos;", "'").replace("&amp;", "&"))
    };
    let entry = |tag: &str| {
        let tag = tag.split_once('>')?.0;
        let address = value(tag, "href")?;
        let mut parts = address.strip_prefix("file://")?.split('%');
        let mut path = parts.next()?.as_bytes().to_vec();
        for part in parts {
            path.push(u8::from_str_radix(part.get(..2)?, 16).ok()?);
            path.extend_from_slice(&part.as_bytes()[2..]);
        }
        let times = ["added", "modified", "visited"].into_iter().filter_map(|name| {
            let time: jiff::Timestamp = value(tag, name)?.parse().ok()?;
            i64::try_from(time.as_nanosecond()).ok()
        });
        Some((std::path::PathBuf::from(std::ffi::OsString::from_vec(path)), times.max()?))
    };
    list.split("<bookmark").skip(1).filter_map(entry).collect()
}

/// Whether this system has Finder tags. Tests give Linux a stand-in, so that they run everywhere.
pub const HAS_TAGS: bool = cfg!(any(target_os = "macos", all(test, target_os = "linux")));

/// A Mac shows the disk that people's files are on in two places: at the top, and again below this.
const DATA_VOLUME: &str = "/System/Volumes/Data";

/// The usual spelling of a path below [`DATA_VOLUME`], going by its text. Other paths stay as they are.
pub(crate) fn usual_spelling(path: &Path) -> PathBuf {
    match path.strip_prefix(DATA_VOLUME) {
        Ok(rest) if cfg!(target_os = "macos") => Path::new("/").join(rest),
        _ => path.to_owned(),
    }
}

/// The one spelling of a path that is there: links are followed, and on a Mac a path through [`DATA_VOLUME`] is
/// written the usual way. So rules, history and the checks of what is protected see one folder, not two.
pub(crate) fn canonical(path: &Path) -> io::Result<PathBuf> {
    let real = dunce::canonicalize(path)?;
    let usual = usual_spelling(&real);
    let same = |a: &Stat, b: &Stat| (a.device, a.inode) == (b.device, b.inode);
    let is_same = usual != real && matches!((stat(&real), stat(&usual)), (Ok(a), Ok(b)) if same(&a, &b));
    Ok(if is_same { usual } else { real })
}

/// Whether the file is locked, which keeps it from being moved, renamed or removed. Only a Mac says so here.
#[cfg(unix)]
pub(crate) use imp::{is_locked, unlock};

/// The names of the Finder tags on a file or folder.
pub(crate) fn tags(path: &Path) -> Vec<String> {
    let noted = imp::noted_tags(path).ok().flatten().and_then(|data| texts_in_plist(&data)).unwrap_or_default();
    // A color can follow the name, on a line of its own.
    noted.iter().filter_map(|tag| tag.split('\n').next()).filter(|name| !name.is_empty()).map(str::to_owned).collect()
}

/// Tags with the same key are the same tag, whatever the case and however an accented letter is written.
pub(crate) fn tag_key(name: &str) -> String {
    crate::paths::collision_key(name)
}

/// Puts tags on a file, or takes them off. The others stay, with their colors. Returns those that changed.
pub(crate) fn change_tags(path: &Path, names: &[String], add: bool) -> io::Result<Vec<String>> {
    if !HAS_TAGS {
        return Err(io::Error::other(t!("only a Mac has Finder tags")));
    }
    // Tags that can't be read must not be taken for none, as new ones would be written over them.
    let data = imp::noted_tags(path)?;
    let mut noted = match &data {
        Some(data) => texts_in_plist(data).ok_or_else(|| io::Error::other(t!("its tags can't be read")))?,
        None => Vec::new(),
    };
    let name_of = |tag: &str| tag_key(tag.split('\n').next().unwrap_or_default());
    let mut keys: HashSet<_> = noted.iter().map(|tag| name_of(tag)).collect();
    let mut changed = Vec::new();
    for name in names {
        let key = tag_key(name);
        let different = if add { keys.insert(key) } else { keys.remove(&key) };
        if different {
            if add {
                // Finder's own colors go by these names.
                const COLORS: [&str; 7] = ["gray", "green", "purple", "blue", "yellow", "red", "orange"];
                let color = COLORS.iter().position(|color| *color == name.to_lowercase());
                noted.push(color.map_or_else(|| name.clone(), |color| format!("{name}\n{}", color + 1)));
            }
            changed.push(name.clone());
        }
    }
    if !changed.is_empty() {
        if !add {
            noted.retain(|tag| keys.contains(&name_of(tag)));
        }
        imp::note_tags(path, &plist_of_texts(&noted))?;
    }
    Ok(changed)
}

/// A binary property list with a list of texts, which is what Finder reads.
fn plist_of_texts(texts: &[String]) -> Vec<u8> {
    // An object starts with its type and length. A length of 15 or more follows as a number of its own.
    fn head(out: &mut Vec<u8>, kind: u8, length: usize) {
        if length < 15 {
            out.push(kind << 4 | length as u8);
        } else {
            out.extend([kind << 4 | 15, 0x12]);
            out.extend((length as u32).to_be_bytes());
        }
    }
    let mut out = b"bplist00".to_vec();
    let mut offsets = vec![out.len()];
    head(&mut out, 0xA, texts.len());
    for n in 0..texts.len() {
        out.extend((n as u16 + 1).to_be_bytes());
    }
    for text in texts {
        offsets.push(out.len());
        if text.is_ascii() {
            head(&mut out, 5, text.len());
            out.extend(text.as_bytes());
        } else {
            let units: Vec<u16> = text.encode_utf16().collect();
            head(&mut out, 6, units.len());
            out.extend(units.iter().flat_map(|unit| unit.to_be_bytes()));
        }
    }
    let table = out.len();
    for offset in &offsets {
        out.extend((*offset as u32).to_be_bytes());
    }
    // Sizes of an offset and of a reference, then the number of objects, the first one and the table.
    out.extend([0, 0, 0, 0, 0, 0, 4, 2]);
    for number in [offsets.len(), 0, table] {
        out.extend((number as u64).to_be_bytes());
    }
    out
}

/// On FAT a Mac lists decomposed letters, but rename can require the spelling used to create the file.
/// Only try another spelling of the last component if both names still identify the same file.
#[cfg(target_os = "macos")]
pub(crate) fn other_spelling(path: &Path) -> Option<PathBuf> {
    use unicode_normalization::UnicodeNormalization;

    let name = path.file_name()?.to_str()?;
    let composed: String = name.nfc().collect();
    let other = path.with_file_name(if composed == name { name.nfd().collect::<String>() } else { composed });
    if other == path {
        return None;
    }
    let (a, b) = (stat(path).ok()?, stat(&other).ok()?);
    (a.inode != 0 && a.device == b.device && a.inode == b.inode).then_some(other)
}

/// Moves a file and fails with `AlreadyExists` if anything has the new name.
pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    match imp::rename_new(from, to) {
        // Some disks, such as exFAT on a Mac, can't do that in one step. Claiming the name with an
        // empty file first means the rename can only replace that empty file.
        Err(e) if matches!(e.kind(), io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput) => {
            // A folder can only replace an empty folder.
            let folder = from.symlink_metadata()?.is_dir();
            if folder {
                std::fs::create_dir(to)?;
            } else {
                File::create_new(to)?;
            }
            let moved = std::fs::rename(from, to);
            #[cfg(target_os = "macos")]
            let moved = moved.or_else(|error| {
                if error.kind() == io::ErrorKind::NotFound
                    && let Some(other) = other_spelling(from)
                {
                    return std::fs::rename(other, to);
                }
                Err(error)
            });
            moved.inspect_err(|_| {
                let _ = if folder { std::fs::remove_dir(to) } else { std::fs::remove_file(to) };
            })
        }
        result => result,
    }
}

#[cfg(unix)]
mod imp {
    use std::os::unix::fs::MetadataExt;

    /// A Mac copies what is noted on a file along with it.
    #[cfg(target_os = "macos")]
    pub fn copy_notes(_: &Path, _: &Path) {}

    /// Linux keeps notes apart from a file's data: where it was downloaded from, and the tags, rating and comment
    /// that a file manager gave it.
    #[cfg(not(target_os = "macos"))]
    pub fn copy_notes(from: &Path, to: &Path) {
        let mut names = vec![0; 1 << 16];
        let listed = rustix::fs::llistxattr(from, &mut names).ok().and_then(|size| names.get(..size));
        for name in listed.unwrap_or_default().split(|byte| *byte == 0) {
            // The other names are the system's own, such as a disk's labels and who may open the file.
            if let Ok(name) = str::from_utf8(name)
                && name.starts_with("user.")
                && let Some(value) = attribute(from, name)
            {
                // Some disks can't hold them.
                let _ = rustix::fs::setxattr(to, name, &value, rustix::fs::XattrFlags::empty());
            }
        }
    }

    use super::*;

    /// Reads a path without following a link at its end.
    pub fn stat(path: &Path) -> io::Result<Stat> {
        Ok(from_metadata(&path.symlink_metadata()?))
    }

    pub fn stat_open(file: &File) -> io::Result<Stat> {
        Ok(from_metadata(&file.metadata()?))
    }

    fn from_metadata(meta: &Metadata) -> Stat {
        let change_time = meta.ctime().saturating_mul(1_000_000_000).saturating_add(meta.ctime_nsec());
        Stat::new(meta, meta.dev(), meta.ino(), change_time, is_hidden(meta))
    }

    /// Finder hides it, such as the Library folder in every home folder.
    #[cfg(target_os = "macos")]
    fn is_hidden(meta: &Metadata) -> bool {
        const HIDDEN: u32 = 0x8000;
        std::os::macos::fs::MetadataExt::st_flags(meta) & HIDDEN != 0
    }

    #[cfg(not(target_os = "macos"))]
    fn is_hidden(_: &Metadata) -> bool {
        false
    }

    /// The flags of a locked file: it can't be changed, or only added to.
    #[cfg(target_os = "macos")]
    const LOCKS: u32 = libc::UF_IMMUTABLE | libc::UF_APPEND | libc::SF_IMMUTABLE | libc::SF_APPEND;

    #[cfg(target_os = "macos")]
    pub fn is_locked(path: &Path) -> bool {
        use std::os::macos::fs::MetadataExt;
        path.symlink_metadata().is_ok_and(|meta| meta.st_flags() & LOCKS != 0)
    }

    /// Takes the lock off a copy that Sorta made, which the system copied along with the rest.
    #[cfg(target_os = "macos")]
    pub fn unlock(path: &Path) {
        use std::os::macos::fs::MetadataExt;
        use std::os::unix::ffi::OsStrExt;

        let Ok(flags) = path.symlink_metadata().map(|meta| meta.st_flags()) else { return };
        let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return };
        if flags & LOCKS != 0 {
            // SAFETY: the path ends with a zero and lives until the call returns.
            unsafe { libc::lchflags(path.as_ptr(), flags & !LOCKS) };
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn is_locked(_: &Path) -> bool {
        false
    }

    #[cfg(not(target_os = "macos"))]
    pub fn unlock(_: &Path) {}

    /// Only Windows says so. Elsewhere a file can move while a program writes it, and stays whole.
    pub fn is_in_use(_: &Path) -> bool {
        false
    }

    /// Finds a file on the disk of `root` by its number, wherever it is now.
    #[cfg(target_os = "macos")]
    pub fn by_inode(root: &Path, inode: u64) -> Option<Stat> {
        let device = stat(root).ok()?.device;
        stat(Path::new(&format!("/.vol/{device}/{inode}"))).ok()
    }

    /// The files and folders below `root`, by number, and whether that is all of them. Linux can't look one up by its
    /// number, so this looks through `root`, but not for long.
    #[cfg(not(target_os = "macos"))]
    pub fn numbers_below(root: &Path) -> (std::collections::HashMap<u64, PathBuf>, bool) {
        use std::collections::HashMap;
        use std::os::unix::fs::DirEntryExt;

        let mut numbers = HashMap::new();
        let mut folders = vec![root.to_owned()];
        let mut left = 50_000;
        while let Some(folder) = folders.pop() {
            let Ok(entries) = std::fs::read_dir(folder) else { return (numbers, false) };
            for entry in entries {
                let Ok(entry) = entry else { return (numbers, false) };
                left -= 1;
                if left == 0 {
                    return (numbers, false);
                }
                let Ok(kind) = entry.file_type() else { return (numbers, false) };
                numbers.entry(entry.ino()).or_insert_with(|| entry.path());
                if kind.is_dir() {
                    folders.push(entry.path());
                }
            }
        }
        (numbers, true)
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        use rustix::io::Errno;

        renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(|e| {
            // Rust has no kind for what a Mac says about exFAT and network drives.
            let unsupported = [Errno::NOTSUP, Errno::OPNOTSUPP, Errno::NOSYS, Errno::INVAL].contains(&e);
            if unsupported { io::ErrorKind::Unsupported.into() } else { e.into() }
        })
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub fn rename_new(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Something that a program noted on a file. Nothing if there is none, or the disk keeps none.
    fn read_attribute(path: &Path, name: &str) -> io::Result<Option<Vec<u8>>> {
        use rustix::io::Errno;

        #[cfg(target_os = "macos")]
        const MISSING: Errno = Errno::NOATTR;
        #[cfg(not(target_os = "macos"))]
        const MISSING: Errno = Errno::NODATA;

        // Most are short. A longer one is asked for its length first.
        let mut data = vec![0; 1 << 12];
        loop {
            match rustix::fs::lgetxattr(path, name, &mut data) {
                Ok(size) => {
                    data.truncate(size);
                    return Ok(Some(data));
                }
                Err(Errno::RANGE) => data.resize(rustix::fs::lgetxattr_query(path, name)? + 1, 0),
                Err(e) if e == MISSING || e == Errno::NOTSUP => return Ok(None),
                Err(e) => return Err(e.into()),
            }
        }
    }

    fn attribute(path: &Path, name: &str) -> Option<Vec<u8>> {
        read_attribute(path, name).ok().flatten()
    }

    /// The addresses that a browser noted when it downloaded this file. Mail and AirDrop note the sender.
    #[cfg(target_os = "macos")]
    pub fn downloaded_from(path: &Path) -> Vec<String> {
        let list = attribute(path, "com.apple.metadata:kMDItemWhereFroms");
        list.and_then(|data| texts_in_plist(&data)).unwrap_or_default()
    }

    /// The addresses that a browser noted when it downloaded this file.
    #[cfg(not(target_os = "macos"))]
    pub fn downloaded_from(path: &Path) -> Vec<String> {
        let notes = ["user.xdg.origin.url", "user.xdg.referrer.url"].into_iter();
        notes.filter_map(|name| String::from_utf8(attribute(path, name)?).ok()).collect()
    }

    #[cfg(target_os = "macos")]
    const TAGS: &str = "com.apple.metadata:_kMDItemUserTags";
    #[cfg(all(test, target_os = "linux"))]
    const TAGS: &str = "user.sorta.test.tags";

    #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
    pub fn noted_tags(path: &Path) -> io::Result<Option<Vec<u8>>> {
        read_attribute(path, TAGS)
    }

    #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
    pub fn note_tags(path: &Path, data: &[u8]) -> io::Result<()> {
        Ok(rustix::fs::lsetxattr(path, TAGS, data, rustix::fs::XattrFlags::empty())?)
    }

    #[cfg(not(any(target_os = "macos", all(test, target_os = "linux"))))]
    pub fn noted_tags(_: &Path) -> io::Result<Option<Vec<u8>>> {
        Ok(None)
    }

    #[cfg(not(any(target_os = "macos", all(test, target_os = "linux"))))]
    pub fn note_tags(_: &Path, _: &[u8]) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// When a file was put in its folder, which Finder calls Date Added.
    #[cfg(target_os = "macos")]
    pub fn added(path: &Path) -> Option<i64> {
        use std::os::unix::ffi::OsStrExt;

        let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        // SAFETY: all zeros is a valid value of this struct of numbers.
        let mut wanted: libc::attrlist = unsafe { std::mem::zeroed() };
        wanted.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
        wanted.commonattr = libc::ATTR_CMN_RETURNED_ATTRS | libc::ATTR_CMN_ADDEDTIME;
        // The size, which attributes follow (5 numbers), then seconds and nanoseconds.
        let mut found = [0u8; 4 + 20 + 16];
        // SAFETY: the path ends with a zero, and the size given is the size of the buffer.
        let result = unsafe {
            libc::getattrlist(
                path.as_ptr(),
                (&raw mut wanted).cast(),
                found.as_mut_ptr().cast(),
                found.len(),
                libc::FSOPT_NOFOLLOW,
            )
        };
        let number = |at: usize| Some(i64::from_ne_bytes(found[at..at + 8].try_into().ok()?));
        let returned = u32::from_ne_bytes(found[4..8].try_into().ok()?);
        if result != 0 || returned & libc::ATTR_CMN_ADDEDTIME == 0 {
            return None;
        }
        number(24)?.checked_mul(1_000_000_000)?.checked_add(number(32)?)
    }

    #[cfg(not(target_os = "macos"))]
    pub fn added(_: &Path) -> Option<i64> {
        None
    }

    /// Why Sorta leaves this file alone, if it does.
    #[cfg(target_os = "macos")]
    pub fn unsupported(path: &Path) -> io::Result<Option<&'static str>> {
        use std::os::macos::fs::MetadataExt;

        const DATALESS: u32 = 0x4000_0000;
        const ALIAS: u16 = 0x8000;

        if path.symlink_metadata()?.st_flags() & DATALESS != 0 {
            return Ok(Some("cloud placeholder"));
        }
        // Asking a file which notes it has costs a fraction of asking for one, and most have neither of these. If
        // the names don't fit or can't be listed, both are asked for.
        let mut names = [0u8; 1024];
        let listed = rustix::fs::llistxattr(path, &mut names).ok().and_then(|n| names.get(..n));
        let has =
            |wanted: &str| listed.is_none_or(|list| list.split(|byte| *byte == 0).any(|n| n == wanted.as_bytes()));
        let mut info = [0u8; 32];
        if has("com.apple.FinderInfo")
            && let Ok(n) = rustix::fs::lgetxattr(path, "com.apple.FinderInfo", &mut info)
            && n >= 10
            && (u16::from_be_bytes([info[8], info[9]]) & ALIAS != 0 || info[..4].eq_ignore_ascii_case(b"alis"))
        {
            return Ok(Some("Finder alias"));
        }
        // Dropbox did it this way before macOS had a flag for it. Files that are here have other notes from
        // iCloud, so those say nothing. A buffer with no room asks only for the size.
        let old = has("com.apple.fileutil.PlaceholderData")
            && rustix::fs::lgetxattr(path, "com.apple.fileutil.PlaceholderData", &mut [0u8; 0]).is_ok();
        Ok(old.then_some("cloud placeholder"))
    }

    #[cfg(not(target_os = "macos"))]
    pub fn unsupported(_: &Path) -> io::Result<Option<&'static str>> {
        Ok(None)
    }
}

#[cfg(windows)]
mod imp {
    pub fn noted_tags(_: &Path) -> io::Result<Option<Vec<u8>>> {
        Ok(None)
    }

    pub fn note_tags(_: &Path, _: &[u8]) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    use std::fs::OpenOptions;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};

    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE,
        FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_SYSTEM, FILE_BASIC_INFO,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0,
        FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileBasicInfo, FileIdType,
        GetFileInformationByHandle, GetFileInformationByHandleEx, MoveFileExW, OpenFileById,
    };

    use super::*;

    /// Reads a path without following a link at its end.
    pub fn stat(path: &Path) -> io::Result<Stat> {
        // Reading attributes alone never downloads a cloud file.
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        stat_open(&file)
    }

    pub fn stat_open(file: &File) -> io::Result<Stat> {
        let handle = file.as_raw_handle();
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is open for the whole call and `info` is a valid place to write.
        if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut basic = FILE_BASIC_INFO::default();
        // SAFETY: as above, and the size passed is the size of the struct `FileBasicInfo` fills.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                handle,
                FileBasicInfo,
                (&raw mut basic).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let meta = file.metadata()?;
        let hidden = meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0;
        let index = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
        Ok(Stat::new(&meta, info.dwVolumeSerialNumber.into(), index, basic.ChangeTime, hidden))
    }

    /// Finds a file on the disk of `root` by its number, wherever it is now.
    pub fn by_inode(root: &Path, inode: u64) -> Option<Stat> {
        let disk = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(root)
            .ok()?;
        let id = FILE_ID_DESCRIPTOR {
            dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
            Type: FileIdType,
            Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: inode.cast_signed() },
        };
        // SAFETY: `disk` is open and `id` lives for the whole call, and the handle that comes back is owned
        // by nothing else.
        let file = unsafe {
            let handle = OpenFileById(
                disk.as_raw_handle(),
                &id,
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            );
            if handle == INVALID_HANDLE_VALUE {
                return None;
            }
            File::from_raw_handle(handle)
        };
        stat_open(&file).ok()
    }

    /// Whether a program has the file open to write to it, or keeps others out of it.
    pub fn is_in_use(path: &Path) -> bool {
        const SHARING_VIOLATION: i32 = 32;
        let alone = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE).open(path);
        alone.is_err_and(|e| e.raw_os_error() == Some(SHARING_VIOLATION))
    }

    pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
        let (from, to) = (wide(from), wide(to));
        // SAFETY: both strings end with a zero and live until the call returns.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// The addresses that a browser noted when it downloaded this file, in a stream next to its data.
    pub fn downloaded_from(path: &Path) -> Vec<String> {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let text = std::fs::read(stream).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let value = |line: &str| {
            let (name, value) = line.split_once('=')?;
            ["HostUrl", "ReferrerUrl"].contains(&name.trim()).then(|| value.trim().to_owned())
        };
        text.lines().filter_map(value).collect()
    }

    /// Windows has nothing more to say than when the file was created.
    pub fn added(_: &Path) -> Option<i64> {
        None
    }

    /// The `\\?\` prefix lets paths be longer than 260 characters.
    fn wide(path: &Path) -> Vec<u16> {
        let text = path.as_os_str();
        // A rule can write a network folder as `//server/share`.
        let start = text.to_string_lossy().replace('/', "\\");
        let (prefix, skip) = match start.as_str() {
            _ if text.len() <= 240 || !path.is_absolute() => ("", 0),
            start if start.starts_with(r"\\?\") || start.starts_with(r"\\.\") => ("", 0),
            // A network drive.
            start if start.starts_with(r"\\") => (r"\\?\UNC\", 2),
            _ => (r"\\?\", 0),
        };
        let slashes = |c| if c == u16::from(b'/') { u16::from(b'\\') } else { c };
        prefix.encode_utf16().chain(text.encode_wide().skip(skip).map(slashes)).chain([0]).collect()
    }

    /// Why Sorta leaves this file alone, if it does.
    pub fn unsupported(path: &Path) -> io::Result<Option<&'static str>> {
        const CLOUD: u32 =
            FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN;
        Ok((path.symlink_metadata()?.file_attributes() & CLOUD != 0).then_some("cloud placeholder"))
    }
}

/// Reads the texts in a binary property list, which is how a Mac stores a list of them.
fn texts_in_plist(data: &[u8]) -> Option<Vec<String>> {
    let number = |at: usize, size: usize| {
        let bytes = data.get(at..at.checked_add(size)?).filter(|_| size <= 8)?;
        usize::try_from(bytes.iter().fold(0u64, |n, b| n << 8 | u64::from(*b))).ok()
    };
    data.strip_prefix(b"bplist")?;
    let end = data.len().checked_sub(32)?;
    let (offset_size, count, table) = (usize::from(data[end + 6]), number(end + 8, 8)?, number(end + 24, 8)?);
    let mut texts = Vec::new();
    // Every object takes at least a byte, so a broken file can't ask for more than that.
    for n in 0..count.min(data.len()) {
        let at = number(table.checked_add(n * offset_size)?, offset_size)?;
        let kind = *data.get(at)?;
        // A length of 15 or more is in a number of its own.
        let (length, start) = match usize::from(kind & 15) {
            15 => {
                let size = 1 << (data.get(at + 1)? & 15).min(4);
                (number(at + 2, size)?, at + 2 + size)
            }
            length => (length, at + 1),
        };
        let bytes = |size: usize| data.get(start..start.checked_add(length.checked_mul(size)?)?);
        match kind >> 4 {
            5 => texts.push(String::from_utf8_lossy(bytes(1)?).into_owned()),
            6 => {
                let units: Vec<u16> = bytes(2)?.chunks(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).collect();
                texts.push(String::from_utf16_lossy(&units));
            }
            _ => {}
        }
    }
    Some(texts)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Notes on a file that it was downloaded, as a browser does. False if this disk can't.
    pub fn mark_download(path: &Path, url: &str) -> bool {
        #[cfg(target_os = "macos")]
        return rustix::fs::setxattr(
            path,
            "com.apple.metadata:kMDItemWhereFroms",
            &plist(&[url]),
            rustix::fs::XattrFlags::empty(),
        )
        .is_ok();
        #[cfg(all(unix, not(target_os = "macos")))]
        return rustix::fs::setxattr(path, "user.xdg.origin.url", url.as_bytes(), rustix::fs::XattrFlags::empty())
            .is_ok();
        #[cfg(windows)]
        {
            let mut stream = path.as_os_str().to_owned();
            stream.push(":Zone.Identifier");
            std::fs::write(stream, format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={url}\r\n")).is_ok()
        }
    }

    fn plist(texts: &[&str]) -> Vec<u8> {
        let mut data = b"bplist00".to_vec();
        let mut offsets = vec![data.len()];
        data.push(0xA0 | texts.len() as u8);
        data.extend(1..=texts.len() as u8);
        for text in texts {
            offsets.push(data.len());
            let units: Vec<u16> = text.encode_utf16().collect();
            let kind = if text.is_ascii() { 0x50 } else { 0x60 };
            match units.len() {
                length @ 0..15 => data.push(kind | length as u8),
                length => data.extend([kind | 15, 0x11, (length >> 8) as u8, length as u8]),
            }
            match text.is_ascii() {
                true => data.extend(text.bytes()),
                false => data.extend(units.iter().flat_map(|unit| unit.to_be_bytes())),
            }
        }
        let table = data.len() as u64;
        data.extend(offsets.iter().flat_map(|offset| (*offset as u16).to_be_bytes()));
        data.extend([0, 0, 0, 0, 0, 0, 2, 1]);
        data.extend((offsets.len() as u64).to_be_bytes());
        data.extend(0u64.to_be_bytes());
        data.extend(table.to_be_bytes());
        data
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_list_of_recent_files_is_read() {
        let list = r#"<xbel>
  <bookmark href="file:///home/a/My%20notes%20%26%20more.pdf" added="2026-01-01T10:00:00Z" modified="2026-02-01T10:00:00Z" visited="2026-03-01T10:00:00.5Z">
  </bookmark>
  <bookmark href="https://example.com/x" added="2026-01-01T10:00:00Z">
  </bookmark>
</xbel>"#;
        let files = recently_used(list);
        assert_eq!(files.len(), 1);
        let visited: jiff::Timestamp = "2026-03-01T10:00:00.5Z".parse().unwrap();
        let found = files[Path::new("/home/a/My notes & more.pdf")];
        assert_eq!(i128::from(found), visited.as_nanosecond());
    }

    #[test]
    fn a_list_of_sources_is_read() {
        let texts = ["https://github.com/a/releases/download/1.0/a.dmg", "short", "Zoë"];
        let data = plist(&texts);
        assert_eq!(texts_in_plist(&data).unwrap(), texts);
        for end in 0..data.len() {
            let _ = texts_in_plist(&data[..end]);
        }
        for at in 0..data.len() {
            let mut broken = data.clone();
            broken[at] = 0xFF;
            let _ = texts_in_plist(&broken);
        }
        assert_eq!(texts_in_plist(b"bplist00"), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_path_through_the_data_volume_is_the_usual_one() {
        let dir = tempfile::tempdir().unwrap();
        let real = canonical(dir.path()).unwrap();
        let below = Path::new("/System/Volumes/Data").join(real.strip_prefix("/").unwrap());
        assert_eq!(canonical(&below).unwrap(), real);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn more_tags_than_usual_are_all_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a");
        std::fs::write(&path, "a").unwrap();
        let many: Vec<String> = (0..1500).map(|n| format!("tag {n} {}", "x".repeat(50))).collect();
        assert_eq!(change_tags(&path, &many, true).unwrap().len(), many.len());
        change_tags(&path, &["Red".into()], true).unwrap();
        assert_eq!(tags(&path).len(), many.len() + 1);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn aliases_and_old_cloud_placeholders_are_known_by_their_notes() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, name).unwrap();
            path
        };
        let note = |path: &std::path::Path, name: &str, value: &[u8]| {
            rustix::fs::setxattr(path, name, value, rustix::fs::XattrFlags::empty()).unwrap();
        };
        let (plain, other, alias, cloud) = (file("plain"), file("other"), file("alias"), file("cloud"));
        note(&other, "user.note", b"x");
        let mut info = [0u8; 32];
        info[8] = 0x80;
        note(&alias, "com.apple.FinderInfo", &info);
        note(&cloud, "com.apple.fileutil.PlaceholderData", b"x");
        // More names than the list has room for.
        let many = file("many");
        for n in 0..40 {
            note(&many, &format!("user.a-rather-long-name-of-a-note-{n}"), b"x");
        }
        note(&many, "com.apple.FinderInfo", &info);
        assert_eq!(unsupported(&plain).unwrap(), None);
        assert_eq!(unsupported(&other).unwrap(), None);
        assert_eq!(unsupported(&alias).unwrap(), Some("Finder alias"));
        assert_eq!(unsupported(&cloud).unwrap(), Some("cloud placeholder"));
        assert_eq!(unsupported(&many).unwrap(), Some("Finder alias"));
    }

    #[test]
    fn the_system_knows_a_download_and_when_it_arrived() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.zip");
        std::fs::write(&path, "a").unwrap();
        assert!(downloaded_from(&path).is_empty());
        if mark_download(&path, "https://example.com/a.zip") {
            assert_eq!(downloaded_from(&path), ["https://example.com/a.zip"]);
        }
        // An old file that was just put here is new here.
        let old = SystemTime::now() - std::time::Duration::from_secs(1000 * 24 * 60 * 60);
        File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
        let age = nanoseconds(SystemTime::now()) - arrived(&path, nanoseconds(old));
        assert!(age < 60 * 1_000_000_000, "{age}");
    }
}
