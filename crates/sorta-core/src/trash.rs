//! The system's own Trash, or Recycle Bin.
//!
//! A file is only ever moved there. Where the system can't do that, such as on most network drives,
//! the file stays and the error says why.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use crate::config::TRASH;
use crate::{names, paths};

/// What a plan calls a file's place in the Trash. A plan has no two files with the same new path.
pub(crate) fn plan_path(rel: &str, taken: &mut BTreeSet<String>) -> String {
    let name = paths::name(rel);
    let (stem, ending) = names::split(name);
    let others = (2..).map(|n| format!("{TRASH}/{stem} {n}{ending}"));
    let mut paths = std::iter::once(format!("{TRASH}/{name}")).chain(others);
    paths.find(|path| taken.insert(path.clone())).unwrap_or_default()
}

/// Moves a file to the Trash and says where it is now, if the system tells.
#[cfg(not(test))]
pub(crate) use imp::put;
#[cfg(all(test, target_os = "macos"))]
pub(crate) use imp::put as put_on_disk;
#[cfg(test)]
pub(crate) use tests::put;

/// Moves a file out of the Trash. Fails with `AlreadyExists` if anything has the name.
pub(crate) fn take_back(trashed: &Path, to: &Path) -> io::Result<()> {
    crate::platform::rename_new(trashed, to)?;
    imp::forget(trashed);
    Ok(())
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2_foundation::{
        NSFileManager, NSFileNoSuchFileError, NSFileReadNoSuchFileError, NSSearchPathDirectory, NSSearchPathDomainMask,
        NSString, NSURL,
    };

    use super::*;

    pub fn put(path: &Path) -> io::Result<Option<PathBuf>> {
        let text = path.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(text), path.is_dir());
        let mut trashed = None;
        let manager = NSFileManager::defaultManager();
        if let Err(error) = manager.trashItemAtURL_resultingItemURL_error(&url, Some(&mut trashed)) {
            // Foundation decomposes accents even if given the exact name on FAT. Ask it for this
            // volume's Trash and move the file there without replacing anything.
            if error.domain().to_string() == "NSCocoaErrorDomain"
                && [NSFileNoSuchFileError, NSFileReadNoSuchFileError].contains(&error.code())
                && let Some(other) = crate::platform::other_spelling(path)
                && let Ok(bin) = manager.URLForDirectory_inDomain_appropriateForURL_create_error(
                    NSSearchPathDirectory::TrashDirectory,
                    NSSearchPathDomainMask::UserDomainMask,
                    Some(&url),
                    false,
                )
                && let Some(folder) = bin.path()
                && let Some(name) = other.file_name()
            {
                let dest = PathBuf::from(folder.to_string()).join(name);
                crate::platform::rename_new(&other, &dest)?;
                return Ok(Some(dest));
            }
            return Err(io::Error::other(error.localizedDescription().to_string()));
        }
        Ok(trashed.and_then(|url| url.path()).map(|path| PathBuf::from(path.to_string())))
    }

    pub fn forget(_: &Path) {}
}

#[cfg(windows)]
mod imp {
    use std::cell::OnceCell;
    use std::os::windows::ffi::OsStrExt;

    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};
    use windows::Win32::UI::Shell::{
        BHID_Transfer, FOLDERID_RecycleBinFolder, IShellItem, ITransferSource, KF_FLAG_DEFAULT,
        SHCreateItemFromParsingName, SHGetKnownFolderItem, SIGDN_FILESYSPATH, TSF_NORMAL,
    };
    use windows::core::PCWSTR;

    use super::*;

    /// Windows wants this once on each thread that talks to it.
    struct Com;

    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: `Com` is only made after a successful `CoInitializeEx` on this thread.
            unsafe { CoUninitialize() }
        }
    }

    thread_local!(static COM: OnceCell<Com> = const { OnceCell::new() });

    /// `RecycleItem` never deletes. `DeleteItem` would, where there is no Recycle Bin.
    pub fn put(path: &Path) -> io::Result<Option<PathBuf>> {
        COM.with(|com| {
            if com.get().is_none() {
                // SAFETY: undone by `Com` when the thread ends.
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
                let _ = com.set(Com);
            }
            Ok::<_, io::Error>(())
        })?;
        // Paths in a plan have `/`, which the shell doesn't take. Putting the parts together again gives `\`.
        let path: PathBuf = path.components().collect();
        let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `name` ends with a zero and lives until the end, and COM is ready on this thread.
        unsafe {
            let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None)?;
            let bin: IShellItem = SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
            let folder: ITransferSource = item.GetParent()?.BindToHandler(None, &BHID_Transfer)?;
            let trashed = folder.RecycleItem(&item, &bin, TSF_NORMAL.0 as u32)?;
            let Ok(text) = trashed.GetDisplayName(SIGDN_FILESYSPATH) else { return Ok(None) };
            let place = text.to_string().ok().map(PathBuf::from);
            CoTaskMemFree(Some(text.0.cast()));
            Ok(place)
        }
    }

    /// Next to `$RABC123.pdf` is `$IABC123.pdf`, which says where it was.
    pub fn forget(trashed: &Path) {
        if let Some(rest) = trashed.file_name().and_then(|name| name.to_str()?.strip_prefix("$R")) {
            let _ = std::fs::remove_file(trashed.with_file_name(format!("$I{rest}")));
        }
    }
}

/// The rules of freedesktop.org: files are in `files`, and `info` says where each one was.
#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use std::fs::{DirBuilder, File};
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};

    use super::*;
    use crate::platform::{rename_new, stat};
    use crate::t;

    /// The Trash in the home folder, or one at the top of the disk that the file is on.
    fn trash_for(path: &Path) -> io::Result<PathBuf> {
        let device = stat(path)?.device;
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|dir| dir.is_absolute());
        let data = data.or_else(|| Some(std::env::home_dir()?.join(".local/share")));
        if let Some(home) = data {
            std::fs::create_dir_all(&home)?;
            if home.metadata()?.dev() == device {
                return Ok(home.join("Trash"));
            }
        }
        let same_disk = |dir: &&Path| dir.metadata().is_ok_and(|meta| meta.dev() == device);
        let top = path.ancestors().skip(1).take_while(same_disk).last().ok_or(io::ErrorKind::NotFound)?;
        Ok(top.join(format!(".Trash-{}", rustix::process::getuid().as_raw())))
    }

    fn encoded(path: &Path) -> String {
        let plain = |b: u8| b.is_ascii_alphanumeric() || b"/-_.~".contains(&b);
        let bytes = path.as_os_str().as_bytes().iter();
        bytes.map(|b| if plain(*b) { char::from(*b).to_string() } else { format!("%{b:02X}") }).collect()
    }

    pub fn put(path: &Path) -> io::Result<Option<PathBuf>> {
        let trash = trash_for(path)?;
        for dir in ["files", "info"] {
            DirBuilder::new().recursive(true).mode(0o700).create(trash.join(dir))?;
        }
        if !stat(&trash)?.is_dir() {
            return Err(io::Error::other(t!("the Trash is not a normal folder")));
        }
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy();
        let (stem, ending) = crate::names::split(&name);
        let text = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            encoded(path),
            jiff::Zoned::now().strftime("%Y-%m-%dT%H:%M:%S")
        );
        for n in 1.. {
            // The note has the longer name of the two, so a long one gives up some of its end.
            let end = if n == 1 { ending.to_owned() } else { format!(" {n}{ending}") };
            let name = format!("{}{end}", crate::names::shortened(stem, &format!("{end}.trashinfo")));
            let info = trash.join("info").join(format!("{name}.trashinfo"));
            let mut file = match File::create_new(&info) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                file => file?,
            };
            let trashed = trash.join("files").join(&name);
            match file.write_all(text.as_bytes()).and_then(|()| rename_new(path, &trashed)) {
                Ok(()) => return Ok(Some(trashed)),
                Err(e) => {
                    let _ = std::fs::remove_file(&info);
                    if e.kind() != io::ErrorKind::AlreadyExists {
                        return Err(e);
                    }
                }
            }
        }
        unreachable!("there is always another number")
    }

    pub fn forget(trashed: &Path) {
        if let (Some(name), Some(trash)) = (trashed.file_name(), trashed.parent().and_then(Path::parent)) {
            let mut info = name.to_owned();
            info.push(".trashinfo");
            let _ = std::fs::remove_file(trash.join("info").join(info));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder next to the one being tested, so tests leave nothing in anyone's real Trash.
    pub fn put(path: &Path) -> io::Result<Option<PathBuf>> {
        let marked = path.ancestors().find(|dir| dir.ends_with("root") || dir.ends_with("inbox"));
        let root = marked.unwrap_or_else(|| path.parent().unwrap());
        let trash = root.with_file_name("trash").join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&trash)?;
        let trashed = trash.join(path.file_name().unwrap());
        crate::platform::rename_new(path, &trashed)?;
        Ok(Some(trashed))
    }

    #[test]
    fn a_file_goes_to_the_trash_and_comes_back() {
        // Not in the temporary folder, which can be on a disk without a Trash.
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let dir_path = dunce::canonicalize(dir.path()).unwrap();
        std::fs::create_dir(dir_path.join("sub")).unwrap();
        let path = dir_path.join("sub/sorta tést 100%.txt");
        let mut places = Vec::new();
        for text in ["one", "two"] {
            std::fs::write(&path, text).unwrap();
            places.push(imp::put(&path).unwrap().expect("the system says where it went"));
            assert!(!path.exists());
        }
        assert_ne!(places[0], places[1]);
        for (text, place) in ["one", "two"].iter().zip(&places) {
            take_back(place, &path).unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), *text);
            assert!(!place.exists());
            std::fs::remove_file(&path).unwrap();
        }
        assert!(imp::put(&dir_path.join("missing")).is_err());
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn a_file_with_a_very_long_name_goes_to_the_trash() {
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let path = dunce::canonicalize(dir.path()).unwrap().join(format!("{}.txt", "n".repeat(250)));
        std::fs::write(&path, "x").unwrap();
        let place = imp::put(&path).unwrap().expect("the system says where it went");
        take_back(&place, &path).unwrap();
        assert!(path.exists());
    }
}
