//! The folders that rules send files to. Most are inside the folder being sorted. One elsewhere is written in
//! full, such as `~/Pictures` or `/Volumes/Backup`, and the operations that go there have full paths too.

use crate::{Error, Fingerprint, Operation, t};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::{Component, Path, PathBuf};

use crate::hash::{sha256, sync_folder};
use crate::platform::{canonical, rename_new, stat};
#[cfg(unix)]
use crate::platform::{copy_notes, is_locked, unlock};
use crate::{guard, paths};

/// Whether a rule's folder, or a path in an operation, is written in full instead of from the sorted folder.
pub fn is_elsewhere(folder: &str) -> bool {
    folder == "~"
        || folder.starts_with("~/")
        || cfg!(windows) && folder.starts_with("~\\")
        || folder.starts_with('/')
        || Path::new(folder).is_absolute()
}

/// The tidy form of a folder somewhere else, or nothing if it can't be one.
pub(crate) fn tidy(folder: &str) -> Option<String> {
    let folder = if cfg!(windows) { folder.replace('\\', "/") } else { folder.to_owned() };
    if !is_elsewhere(&folder) || folder.contains('\0') {
        return None;
    }
    let start = if folder.starts_with("//") && cfg!(windows) { "//" } else { "" };
    let parts: Vec<&str> = folder[start.len()..].split('/').collect();
    if parts.contains(&"..") {
        return None;
    }
    let mut clean = String::from(start);
    for (i, part) in parts.iter().enumerate().filter(|(_, part)| **part != ".") {
        if i > 0 && part.is_empty() {
            continue;
        }
        if i > 0 {
            clean.push('/');
        }
        clean += part;
    }
    // The top of a disk keeps its slash.
    if clean.is_empty() || clean.ends_with(':') {
        clean.push('/');
    }
    Some(clean)
}

fn home() -> Option<PathBuf> {
    std::env::home_dir().and_then(|home| dunce::canonicalize(home).ok())
}

fn expand(folder: &str) -> Option<PathBuf> {
    match folder.strip_prefix('~') {
        Some(rest) => Some(home()?.join(rest.trim_start_matches('/'))),
        None => Some(PathBuf::from(folder)),
    }
}

/// A path the way people write it, with `~` for the home folder. Paths inside the sorted folder stay as
/// they are.
pub fn shown(path: &str) -> String {
    let short = home().and_then(|home| {
        let rest = Path::new(path).strip_prefix(&home).ok()?.to_str()?.replace('\\', "/");
        Some(if rest.is_empty() { "~".to_owned() } else { format!("~/{rest}") })
    });
    short.unwrap_or_else(|| path.to_owned())
}

/// The folder of a rule from `sorted`, if it is written in full but is inside it, and is there. Dates stay in it.
pub(crate) fn from_inside(sorted: &Path, template: &str) -> Option<String> {
    if !is_elsewhere(template) {
        return None;
    }
    let (fixed, dated): (Vec<&str>, Vec<&str>) = {
        let mut dated = false;
        template.split('/').partition(|part| {
            dated |= part.contains('{');
            !dated
        })
    };
    let real = canonical(&expand(&fixed.join("/"))?).ok()?;
    let inside = written(real.strip_prefix(sorted).ok()?)?;
    let folder = std::iter::once(inside.as_str()).chain(dated).filter(|part| !part.is_empty()).collect::<Vec<_>>();
    let folder = folder.join("/");
    (!folder.is_empty() && real.is_dir() && !paths::is_reserved(&folder)).then_some(folder)
}

fn written(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    Some(if cfg!(windows) { text.replace('\\', "/") } else { text.to_owned() })
}

/// Where `folder` really is, for a rule of the folder `sorted`.
///
/// `template` is the rule's folder before dates were put into it. Outside the home folder, the part before the
/// first date must be there already, so that nothing is made where a disk that isn't connected would be.
///
/// The answer is from `sorted` if the folder is inside it, and a full path if not. It fails with the reason for
/// the file to stay.
pub(crate) fn find(sorted: &Path, data_dir: &Path, template: &str, folder: &str) -> Result<String, String> {
    let gone = |what: &str| t!("{folder} isn't there. Make the folder, or connect its disk", folder = what);
    let fixed: Vec<&str> = template.split('/').take_while(|part| !part.contains('{')).collect();
    let base = fixed.join("/");
    let base = if base.is_empty() { "/".to_owned() } else { base };
    let wanted = expand(folder).ok_or_else(|| t!("cannot find your home folder").to_owned())?;
    let at_home = |path: &Path| home().is_some_and(|home| path.starts_with(home));
    if !expand(&base).is_some_and(|path| path.is_dir() || at_home(&path)) {
        return Err(gone(&base));
    }

    // Links on the way are followed now, so that the checks below see where the files would really go.
    let mut missing = Vec::new();
    let mut there = wanted.as_path();
    let real = loop {
        match canonical(there) {
            Ok(real) => break real,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let (Some(parent), Some(name)) = (there.parent(), there.file_name()) else {
                    return Err(gone(folder));
                };
                missing.push(name);
                there = parent;
            }
            Err(e) => return Err(format!("{folder}: {e}")),
        }
    };
    if !stat(&real).is_ok_and(|found| found.is_dir()) {
        return Err(t!("{path} is not a folder", path = there.display()));
    }
    let real = missing.iter().rev().fold(real, |path, name| path.join(name));

    if let Ok(inside) = real.strip_prefix(sorted) {
        let inside = written(inside).ok_or_else(|| t!("{path} has an unsupported name", path = folder))?;
        if paths::is_reserved(&inside) {
            return Err(t!("{folder} is Sorta's own folder", folder = folder));
        }
        return Ok(inside);
    }
    let data_dir = dunce::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_owned());
    let names = || {
        real.components().filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_string_lossy()),
            _ => None,
        })
    };
    if real.starts_with(&data_dir) || names().any(|name| paths::is_reserved(&name)) {
        Err(t!("{folder} is Sorta's own folder", folder = folder))
    } else if guard::is_system(&real, home().as_deref()) {
        Err(t!("{folder} belongs to the system", folder = folder))
    } else if names().any(|name| guard::is_package(&name.to_lowercase())) {
        Err(t!("{folder} is inside an app or a library", folder = folder))
    } else {
        written(&real).ok_or_else(|| t!("{path} has an unsupported name", path = folder))
    }
}

/// Bind the nearest existing parent, even if a rule will add dated subfolders.
pub(crate) fn destination_folders(operations: &[Operation]) -> crate::Result<BTreeMap<String, Fingerprint>> {
    let mut destination_folders = BTreeMap::new();
    for op in operations {
        for target in [&op.destination, &op.copy, &op.zip].into_iter().filter(|path| crate::is_elsewhere(path)) {
            for parent in Path::new(target).ancestors().skip(1) {
                let key = parent.to_string_lossy();
                if destination_folders.contains_key(key.as_ref()) {
                    break;
                }
                match stat(parent) {
                    Ok(found) if found.is_dir() => {
                        destination_folders.insert(key.into_owned(), (&found).into());
                        break;
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    _ => {
                        return Err(Error::new("stale_plan", t!("the folder was replaced after the preview"))
                            .recovery("preview_again"));
                    }
                }
            }
        }
    }
    Ok(destination_folders)
}

pub(crate) fn check_destination(folders: &BTreeMap<String, Fingerprint>, target: &str) -> crate::Result<()> {
    if !folders.is_empty() && is_elsewhere(target) {
        for parent in Path::new(target).ancestors().skip(1) {
            let Some(expected) = folders.get(parent.to_string_lossy().as_ref()) else { continue };
            if !stat(parent).is_ok_and(|found| found.is_dir() && expected.same_identity(&(&found).into())) {
                return Err(
                    Error::new("stale_plan", t!("the folder was replaced after the preview")).recovery("preview_again")
                );
            }
            break;
        }
    }
    Ok(())
}

/// The first parent of a full path that exists but isn't a folder.
pub(crate) fn blocked_parent(path: &str) -> Option<String> {
    let mut parents: Vec<&Path> = Path::new(path).ancestors().skip(1).collect();
    parents.reverse();
    let blocked = parents
        .into_iter()
        .filter(|parent| !parent.as_os_str().is_empty())
        .find(|parent| stat(parent).map_or_else(|e| e.kind() != io::ErrorKind::NotFound, |found| !found.is_dir()));
    blocked.map(|parent| parent.display().to_string())
}

/// Where the copy is written before it takes its name.
fn part(to: &Path) -> PathBuf {
    let name = sha256(to.to_string_lossy().as_bytes());
    to.with_file_name(format!(".sorta-moving-{}", &name[..16]))
}

/// Moves a file to another disk. The original goes only when the copy is complete.
pub(crate) fn move_across(
    from: &Path,
    to: &Path,
    before_publish: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let original = crate::Fingerprint::from(&stat(from)?);
    // A locked file can be read, but not taken away, so a copy of it would only be left over.
    #[cfg(unix)]
    if is_locked(from) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    copy_new(from, to, before_publish)?;
    let published = crate::Fingerprint::from(&stat(to)?);
    // The new name has to be on disk before the original goes, and so do the folders that were made for it.
    let disk = stat(to)?.device;
    to.ancestors()
        .skip(1)
        .take_while(|folder| stat(folder).is_ok_and(|found| found.device == disk))
        .for_each(sync_folder);
    // The copy is complete and stays if the original can't go, so the reason has to say where it is.
    finish_move(from, to, &original, &published).map_err(|e| {
        // Who shows the reason has a text of their own for this, which wouldn't name the copy.
        match e.kind() {
            io::ErrorKind::PermissionDenied => {
                io::Error::other(format!("{} ({})", t!("you don't have permission to move it"), to.display()))
            }
            kind => io::Error::new(kind, format!("{e} ({})", to.display())),
        }
    })
}

// Claim the old name before checking its contents. A replacement at the original
// path after this point belongs to someone else and must never be unlinked.
fn holding(from: &Path, to: &Path) -> PathBuf {
    let name = sha256(format!("{}\0{}", from.display(), to.display()).as_bytes());
    from.with_file_name(format!(".sorta-source-{}", &name[..24]))
}

fn finish_move(
    from: &Path,
    to: &Path,
    original: &crate::Fingerprint,
    published: &crate::Fingerprint,
) -> io::Result<()> {
    let held = holding(from, to);
    let unchanged = |path: &Path, expected: &crate::Fingerprint| {
        stat(path).is_ok_and(|s| s.is_file() && expected.same_metadata(&(&s).into()))
    };
    let changed = || io::Error::other(t!("it changed while it was being copied"));
    if !unchanged(from, original) || !unchanged(to, published) {
        return Err(changed());
    }
    rename_new(from, &held)?;
    let remove = || {
        if !unchanged(&held, original)
            || !same_content(&held, to)?
            || !unchanged(&held, original)
            || !unchanged(to, published)
        {
            return Err(changed());
        }
        std::fs::remove_file(&held)
    };
    remove().map_err(|error| {
        // Keep the published copy even if restoration fails.
        match rename_new(&held, from) {
            Ok(()) => error,
            Err(e) => io::Error::other(format!("{error} ({}: {e})", held.display())),
        }
    })
}

/// Copies a file to a name that nothing has. It has that name only once it is complete.
pub(crate) fn copy_new<T>(
    from: &Path,
    to: &Path,
    before_publish: impl FnOnce(&Path) -> io::Result<T>,
) -> io::Result<T> {
    let before = stat(from)?;
    if !before.is_file() {
        return Err(io::Error::other(t!("it is not a file")));
    }
    if stat(to).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let part = part(to);
    remove_part(&part);
    let copy = || {
        std::fs::copy(from, &part)?;
        #[cfg(unix)]
        unlock(&part);
        keep_times(from, &part)?;
        let now = stat(from)?;
        if (now.size, now.mod_time) != (before.size, before.mod_time) || stat(&part)?.size != before.size {
            return Err(io::Error::other(t!("it changed while it was being copied")));
        }
        let result = before_publish(&part)?;
        rename_new(&part, to)?;
        Ok(result)
    };
    copy().inspect_err(|_| remove_part(&part))
}

/// A copy of a file also keeps when it was changed, and what browsers noted on it.
#[cfg(unix)]
fn keep_times(from: &Path, to: &Path) -> io::Result<()> {
    let modified = from.metadata()?.modified()?;
    copy_notes(from, to);
    let file = File::open(to)?;
    file.set_times(std::fs::FileTimes::new().set_modified(modified))?;
    file.sync_all()
}

/// Windows copies the times and notes along.
#[cfg(not(unix))]
fn keep_times(_: &Path, to: &Path) -> io::Result<()> {
    if let Ok(file) = File::options().write(true).open(to) {
        file.sync_all()?;
    }
    Ok(())
}

/// Clears a half-written copy.
pub(crate) fn clear_part(to: &Path) {
    remove_part(&part(to));
}

fn remove_part(part: &Path) {
    // One that an earlier version left may be locked.
    #[cfg(unix)]
    unlock(part);
    let _ = std::fs::remove_file(part);
}

#[cfg(test)]
pub(crate) fn leave_half_copy(to: &Path) {
    std::fs::write(part(to), "half").expect("write");
}

/// Restore a source caught between its final verification and removal.
/// A second copy without proof of ownership is safer left for review.
pub(crate) fn recover_source(from: &Path, to: &Path, original: &crate::Fingerprint) -> io::Result<()> {
    clear_part(to);
    let held = holding(from, to);
    if let Ok(found) = stat(&held)
        && original.same_object(&(&found).into())
    {
        rename_new(&held, from)?;
    }
    if let (Ok(a), Ok(b)) = (stat(from), stat(to))
        && a.device != b.device
    {
        return Err(io::Error::other(format!("{}: {}", to.display(), t!("it changed, so it stays"))));
    }
    Ok(())
}

pub(crate) fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (BufReader::new(File::open(a)?), BufReader::new(File::open(b)?));
    loop {
        let (left, right) = (a.fill_buf()?, b.fill_buf()?);
        let length = left.len().min(right.len());
        if length == 0 {
            return Ok(left.len() == right.len());
        }
        if left[..length] != right[..length] {
            return Ok(false);
        }
        a.consume(length);
        b.consume(length);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_copy_keeps_the_tags_and_comments_on_a_file() {
        let temp = tempfile::tempdir().unwrap();
        let (from, to) = (temp.path().join("a"), temp.path().join("b"));
        std::fs::write(&from, "one").unwrap();
        // Some disks have no notes on files.
        if rustix::fs::setxattr(&from, "user.xdg.tags", b"Work", rustix::fs::XattrFlags::empty()).is_err() {
            return;
        }
        super::copy_new(&from, &to, |_| Ok(())).unwrap();
        let mut value = [0; 8];
        let size = rustix::fs::getxattr(&to, "user.xdg.tags", &mut value).unwrap();
        assert_eq!(&value[..size], b"Work");
    }

    #[test]
    fn changed_files_survive_cross_device_cleanup() {
        for change in ["replace", "write", "remove", "destination", "none"] {
            let temp = tempfile::tempdir().unwrap();
            let from = temp.path().join("a");
            let to = temp.path().join("b");
            std::fs::write(&from, "one").unwrap();
            let original = crate::Fingerprint::from(&super::stat(&from).unwrap());
            super::copy_new(&from, &to, |_| Ok(())).unwrap();
            let published = crate::Fingerprint::from(&super::stat(&to).unwrap());
            match change {
                "replace" => {
                    std::fs::rename(&from, temp.path().join("saved")).unwrap();
                    std::fs::write(&from, "two").unwrap();
                }
                "write" => std::fs::write(&from, "two").unwrap(),
                "remove" => std::fs::remove_file(&from).unwrap(),
                "destination" => std::fs::write(&to, "two").unwrap(),
                _ => {}
            }
            let done = super::finish_move(&from, &to, &original, &published);
            assert_eq!(done.is_ok(), change == "none");
            assert_eq!(from.exists(), !matches!(change, "none" | "remove"));
            assert!(to.exists());
            assert!(!super::holding(&from, &to).exists());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_locked_file_leaves_nothing_on_the_other_disk() {
        let temp = tempfile::tempdir().unwrap();
        let (from, to, copy) = (temp.path().join("a"), temp.path().join("b"), temp.path().join("c"));
        std::fs::write(&from, "one").unwrap();
        let lock = |how: &str| {
            assert!(std::process::Command::new("chflags").arg(how).arg(&from).status().unwrap().success());
        };
        lock("uchg");
        assert_eq!(
            super::move_across(&from, &to, |_| Ok(())).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
        // A copy of it is fine, and isn't locked.
        super::copy_new(&from, &copy, |_| Ok(())).unwrap();
        assert!(!super::is_locked(&copy));
        lock("nouchg");
        let mut left: Vec<_> = std::fs::read_dir(temp.path()).unwrap().map(|one| one.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["a", "c"]);
    }

    #[test]
    fn the_reason_names_a_copy_that_stays() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().unwrap();
        let (kept, to) = (temp.path().join("kept"), temp.path().join("copy"));
        std::fs::create_dir(&kept).unwrap();
        std::fs::write(kept.join("a"), "one").unwrap();
        let mode = |mode| std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(mode)).unwrap();
        mode(0o555);
        let moved = super::move_across(&kept.join("a"), &to, |_| Ok(()));
        mode(0o755);
        // Root may move it anyway.
        if let Err(e) = moved {
            assert!(e.to_string().ends_with(&format!("({})", to.display())), "{e}");
            assert!(to.exists() && kept.join("a").exists());
        }
    }

    #[test]
    fn folders_elsewhere_are_tidied() {
        assert_eq!(tidy("~/Pictures//Shots/").as_deref(), Some("~/Pictures/Shots"));
        assert_eq!(tidy("/Volumes/./Backup").as_deref(), Some("/Volumes/Backup"));
        assert_eq!(tidy("/").as_deref(), Some("/"));
        assert_eq!(tidy("~").as_deref(), Some("~"));
        assert_eq!(tidy("~/a/../b"), None);
        assert_eq!(tidy("Pictures"), None);
        assert_eq!(tidy("~work"), None);
    }
}
