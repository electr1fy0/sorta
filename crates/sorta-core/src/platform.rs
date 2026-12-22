//! What each system says about a file. The only module with system-specific code.

use std::fs::{File, Metadata};
use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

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
        let mod_time = meta.modified().map_or(0, |time| match time.duration_since(UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
            Err(before) => i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |n| -n),
        });
        Stat { kind, device, inode, size: meta.len(), mod_time, change_time, hidden }
    }
}

pub(crate) use imp::{stat, stat_open, unsupported};

/// Moves a file and fails with `AlreadyExists` if anything has the new name.
pub(crate) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    match imp::rename_new(from, to) {
        // Some disks, such as exFAT on a Mac, can't do that in one step. Claiming the name with an
        // empty file first means the rename can only replace that empty file.
        Err(e) if matches!(e.kind(), io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput) => {
            File::create_new(to)?;
            std::fs::rename(from, to).inspect_err(|_| {
                let _ = std::fs::remove_file(to);
            })
        }
        result => result,
    }
}

#[cfg(unix)]
mod imp {
    use std::os::unix::fs::MetadataExt;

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
        Stat::new(meta, meta.dev(), meta.ino(), change_time, false)
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub fn rename_new(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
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
        let mut info = [0u8; 32];
        if let Ok(n) = rustix::fs::lgetxattr(path, "com.apple.FinderInfo", &mut info)
            && n >= 10
            && (u16::from_be_bytes([info[8], info[9]]) & ALIAS != 0 || info[..4].eq_ignore_ascii_case(b"alis"))
        {
            return Ok(Some("Finder alias"));
        }
        for name in ["com.apple.icloud", "com.apple.fileutil.PlaceholderData", "com.apple.fileprovider.fpfs#P"] {
            // A buffer with no room asks only for the size.
            if rustix::fs::lgetxattr(path, name, &mut [0u8; 0]).is_ok() {
                return Ok(Some("cloud placeholder"));
            }
        }
        Ok(None)
    }

    #[cfg(not(target_os = "macos"))]
    pub fn unsupported(_: &Path) -> io::Result<Option<&'static str>> {
        Ok(None)
    }
}

#[cfg(windows)]
mod imp {
    use std::fs::OpenOptions;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE,
        FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_SYSTEM, FILE_BASIC_INFO,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FileBasicInfo,
        GetFileInformationByHandle, GetFileInformationByHandleEx, MoveFileExW,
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

    pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
        let (from, to) = (wide(from), wide(to));
        // SAFETY: both strings end with a zero and live until the call returns.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// The `\\?\` prefix lets paths be longer than 260 characters.
    fn wide(path: &Path) -> Vec<u16> {
        let text = path.as_os_str();
        let long = text.len() > 240 && path.is_absolute() && !text.to_string_lossy().starts_with(r"\\");
        let prefix = if long { r"\\?\" } else { "" };
        let slashes = |c| if c == u16::from(b'/') { u16::from(b'\\') } else { c };
        prefix.encode_utf16().chain(text.encode_wide().map(slashes)).chain([0]).collect()
    }

    /// Why Sorta leaves this file alone, if it does.
    pub fn unsupported(path: &Path) -> io::Result<Option<&'static str>> {
        const CLOUD: u32 =
            FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN;
        Ok((path.symlink_metadata()?.file_attributes() & CLOUD != 0).then_some("cloud placeholder"))
    }
}
