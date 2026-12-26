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
    // Older records cannot prove ownership. Keep those files on undo.
    #[serde(default)]
    identity: crate::Fingerprint,
    bytes: u64,
    /// When it last changed, in nanoseconds since the Unix epoch.
    changed: i128,
}

impl Made {
    /// The file at `at`, which is called `path` in the plan.
    pub(crate) fn of(at: &Path, path: String) -> io::Result<Self> {
        let mut identity = crate::Fingerprint::from(&crate::platform::stat(at)?);
        identity.sha256 = crate::hash::hash_unchanged(at, &path, &identity, u64::MAX, &crate::Job::default())
            .map_err(|e| io::Error::other(e.to_string()))?;
        let meta = at.symlink_metadata()?;
        let changed = meta.modified()?.duration_since(std::time::UNIX_EPOCH);
        let changed = changed.map_or(0, |since| since.as_nanos().cast_signed());
        Ok(Made { identity, path, folders: Vec::new(), bytes: meta.len(), changed })
    }

    /// Only discard a backup during recovery if the original is back with the recorded content.
    pub(crate) fn original_matches(&self, at: &Path, op: &crate::Operation) -> bool {
        !self.identity.sha256.is_empty()
            && crate::hash::hash_unchanged(at, &op.source, &op.fingerprint, u64::MAX, &crate::Job::default())
                .is_ok_and(|hash| hash == self.identity.sha256)
    }

    /// Whether what is at `at` now is as it was made.
    pub(crate) fn untouched(&self, at: &Path) -> io::Result<bool> {
        let found = crate::platform::stat(at)?;
        if !found.is_file()
            || self.identity.sha256.is_empty()
            || !self.identity.same_metadata(&(&found).into())
            || !self.identity.same_identity(&(&found).into())
        {
            return Ok(false);
        }
        let now = Made::of(at, self.path.clone())?;
        Ok(self.identity.sha256 == now.identity.sha256 && (now.bytes, now.changed) == (self.bytes, self.changed))
    }
}
