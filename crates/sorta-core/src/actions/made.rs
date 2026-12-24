use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// A copy that a rule made, as it was then, so that undo only takes it back untouched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    /// Below the plan's root, or in full.
    pub path: String,
    /// Folders that were made to hold it, parents first. Undo removes the empty ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
    bytes: u64,
    /// When it last changed, in nanoseconds since the Unix epoch.
    changed: i128,
}

impl Made {
    /// The file at `at`, which is called `path` in the plan.
    pub(crate) fn of(at: &Path, path: String) -> io::Result<Self> {
        let meta = at.symlink_metadata()?;
        let changed = meta.modified()?.duration_since(std::time::UNIX_EPOCH);
        let changed = changed.map_or(0, |since| since.as_nanos().cast_signed());
        Ok(Made { path, folders: Vec::new(), bytes: meta.len(), changed })
    }

    /// Whether what is at `at` now is as it was made.
    pub(crate) fn untouched(&self, at: &Path) -> io::Result<bool> {
        let now = Made::of(at, self.path.clone())?;
        Ok((now.bytes, now.changed) == (self.bytes, self.changed))
    }
}
