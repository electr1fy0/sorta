//! Previews kept on disk, so one command can show a plan and a later one can apply exactly that.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::hash::write_atomic;
use crate::{Error, Plan, Result, Sorta};

const KEEP_FOR: Duration = Duration::from_secs(24 * 60 * 60);

impl Sorta {
    /// Keeps a plan for a day and returns the token that finds it.
    pub fn save_preview(&self, plan: &Plan) -> Result<String> {
        let data = serde_json::to_vec(plan).map_err(|e| Error::new("command_error", e.to_string()))?;
        // Bind the exact snapshot, including operation IDs used by --only.
        let token = crate::hash::sha256(&data)[..32].to_owned();
        let path = self.preview_path(&token);
        write_atomic(&path, &data).map_err(|e| Error::io(&path, &e))?;
        let dir = path.parent().and_then(|dir| dir.read_dir().ok());
        for entry in dir.into_iter().flatten().flatten() {
            let age =
                entry.metadata().and_then(|meta| meta.modified()).map(|time| SystemTime::now().duration_since(time));
            if matches!(age, Ok(Ok(age)) if age > KEEP_FOR) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        Ok(token)
    }

    pub fn load_preview(&self, token: &str) -> Result<Plan> {
        let missing = || {
            Error::new("preview_not_found", format!("there is no preview {token:?}, or it is more than a day old"))
                .recovery("preview_again")
        };
        if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(missing());
        }
        let path = self.preview_path(token);
        let modified = path.metadata().and_then(|meta| meta.modified()).map_err(|_| missing())?;
        if modified.elapsed().is_ok_and(|age| age >= KEEP_FOR) {
            return Err(missing());
        }
        let data = std::fs::read(path).map_err(|_| missing())?;
        if &crate::hash::sha256(&data)[..32] != token {
            return Err(missing());
        }
        serde_json::from_slice(&data).map_err(|_| missing())
    }

    fn preview_path(&self, token: &str) -> PathBuf {
        self.data_dir.join("previews").join(format!("{token}.json"))
    }
}
