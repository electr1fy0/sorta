//! A rule that turns pictures into another kind. The new file is where the rule sends the old one, and the old
//! one goes to the system's Trash, so that undo can bring it back exactly.

use std::fs;
use std::io;
use std::path::Path;

use sorta_convert::{Format, has_frames};

use crate::compile::Candidate;
use crate::platform::rename_new;
use crate::{Kind, Skipped, paths};

/// Gives the files that a rule converts the ending of their new kind. One that can't be converted on this computer
/// stays where it is, and says why.
pub(crate) fn plan(
    candidates: &mut Vec<Candidate>,
    format_of: impl Fn(usize) -> Option<Format>,
    skipped: &mut Vec<Skipped>,
) {
    candidates.retain_mut(|item| {
        item.convert = None;
        let Some(format) = item.rule.and_then(&format_of) else { return true };
        if !applies(item) || !sorta_convert::applies(&item.file.rel, format) || has_frames(&item.file.path) {
            return true;
        }
        if let Some(reason) = sorta_convert::missing(&item.file.rel) {
            skipped.push(Skipped { path: item.file.rel.clone(), reason: reason.to_owned() });
            return false;
        }
        let (stem, _) = paths::split_extension(paths::name(&item.destination));
        let name = format!("{stem}.{}", format.ending());
        item.destination = paths::join(paths::parent(&item.destination), &name);
        if item.kind == Kind::Tag {
            item.kind = Kind::Rename;
        }
        item.convert = Some(format);
        true
    });
}

/// Whether this is a file that a rule chose, which is staying or moving.
fn applies(item: &Candidate) -> bool {
    item.with.is_empty() && item.file.folder.is_none() && matches!(item.kind, Kind::Move | Kind::Rename | Kind::Tag)
}

/// Writes the picture at `from` as a new file at `to`, which must be free. It keeps the time that the picture was
/// last changed, and what the system noted about it, such as where it was downloaded from.
pub(crate) fn write(
    from: &Path,
    to: &Path,
    format: Format,
    temp_name: &str,
    before_publish: impl FnOnce(&Path) -> io::Result<super::Made>,
) -> Result<super::Made, Error> {
    let temp = to.with_file_name(format!("{temp_name}.{}", format.ending()));
    #[cfg(unix)]
    drop(super::create_private(&temp).map_err(Error::Disk)?);
    let written = sorta_convert::convert(from, &temp, format).map_err(Error::Unreadable).and_then(|()| {
        keep_details(from, &temp);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // External encoders can replace the temporary file.
            let mode = from.metadata().map_err(Error::Disk)?.permissions().mode() & 0o600;
            fs::set_permissions(&temp, fs::Permissions::from_mode(mode)).map_err(Error::Disk)?;
        }
        let made = before_publish(&temp).map_err(Error::Disk)?;
        rename_new(&temp, to).map_err(Error::Disk)?;
        Ok(made)
    });
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

pub(crate) enum Error {
    /// The picture couldn't be read or saved, in the system's words.
    Unreadable(String),
    Disk(io::Error),
}

fn keep_details(from: &Path, to: &Path) {
    #[cfg(target_os = "macos")]
    for name in xattr::list(from).into_iter().flatten() {
        if let Ok(Some(value)) = xattr::get(from, &name) {
            let _ = xattr::set(to, &name, &value);
        }
    }
    let changed = from.metadata().and_then(|meta| meta.modified());
    let file = fs::File::options().write(true).open(to);
    if let (Ok(changed), Ok(file)) = (changed, file) {
        let _ = file.set_modified(changed);
    }
}
