//! The skill that teaches the user's AI agents to use the `sorta` command. The agent saves it itself, from
//! what `sorta skill` prints, so Sorta writes nothing into an agent's folders.

use sorta_core::t;
use std::path::{Path, PathBuf};

/// What someone pastes into an agent, which then adds the skill itself.
pub fn prompt() -> String {
    let command = if cfg!(windows) { "" } else { " (if it isn't found, try `~/.local/bin/sorta skill`)" };
    format!(
        "Add a skill for Sorta, an app on this computer that sorts and renames files. Run `sorta skill`{command} \
         and save exactly what it prints as `sorta/SKILL.md` where you keep your skills. If you have no skills, \
         add it to the instructions you read at the start of every session. Don't sort or change any files yet. \
         Tell me where you put it, and that from now on I can just ask you for what I want, such as sorting a \
         folder or changing a rule."
    )
}

/// Where agents keep skills, and where an earlier Sorta put this one.
const FOLDERS: [&str; 2] = [".claude/skills/sorta", ".agents/skills/sorta"];

/// The folders that have the skill.
pub fn find(home: &Path) -> Vec<PathBuf> {
    FOLDERS.iter().map(|folder| home.join(folder)).filter(|folder| folder.join("SKILL.md").is_file()).collect()
}

pub fn remove(home: &Path) -> Result<(), String> {
    for folder in find(home) {
        let path = folder.join("SKILL.md");
        std::fs::remove_file(&path)
            .map_err(|e| t!("Couldn't delete {path}: {error}", path = path.display(), error = e))?;
        // Stays if the user keeps something else in it.
        std::fs::remove_dir(folder).ok();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skill_is_found_and_removed_wherever_it_is() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        assert!(find(home).is_empty());
        let [claude, shared] = FOLDERS.map(|folder| home.join(folder));
        for folder in [&claude, &shared] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("SKILL.md"), "the skill").unwrap();
        }
        std::fs::write(claude.join("notes.md"), "notes").unwrap();
        assert_eq!(find(home), [claude.clone(), shared.clone()]);
        remove(home).unwrap();
        assert!(find(home).is_empty() && !shared.exists() && claude.join("notes.md").is_file());
    }
}
