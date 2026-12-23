//! What a rule can do with a file besides moving it: unzip it, or run a command on it.

mod command;
mod unzip;

use std::collections::BTreeSet;

pub use command::run_command;
pub(crate) use unzip::Made;
pub use unzip::{can_unzip, unzip};

use crate::{Error, Result, Sorta, write_atomic};

/// What a rule does with a file besides moving it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extras {
    /// Also put a copy into this folder. It is written like the rule's own folder.
    pub copy_to: Option<String>,
    /// Unzip it into a folder next to where it ends up. Only for `.zip`.
    pub unzip: bool,
    /// Then run this on it. Only once [`Sorta::allow_command`] was told to.
    pub run: Option<String>,
}

impl Sorta {
    fn commands_path(&self) -> std::path::PathBuf {
        self.data_dir().join("commands.json")
    }

    /// The commands that someone allowed to run on this computer. It is kept here and not with the rules,
    /// because a rules file can come from anywhere.
    fn allowed_commands(&self) -> BTreeSet<String> {
        std::fs::read(self.commands_path()).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
    }

    /// Whether this exact command may run.
    pub fn command_allowed(&self, command: &str) -> bool {
        self.allowed_commands().contains(command)
    }

    /// Lets this exact command run from now on, or no longer. A command that changes needs this again.
    pub fn allow_command(&self, command: &str, yes: bool) -> Result<()> {
        let mut allowed = self.allowed_commands();
        if yes && allowed.insert(command.to_owned()) || !yes && allowed.remove(command) {
            let path = self.commands_path();
            let data = serde_json::to_vec(&allowed).map_err(|e| Error::new("save_failed", e.to_string()))?;
            write_atomic(&path, &data).map_err(|e| Error::io(&path, &e))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_command_is_allowed() {
        let data = tempfile::tempdir().unwrap();
        let sorta = Sorta::new(data.path());
        assert!(!sorta.command_allowed("echo hi"));
        sorta.allow_command("echo hi", true).unwrap();
        assert!(sorta.command_allowed("echo hi"));
        assert!(!sorta.command_allowed("echo hi; rm -rf ~"));
        sorta.allow_command("echo hi", false).unwrap();
        assert!(!sorta.command_allowed("echo hi"));
    }
}
