//! The skill that teaches the user's AI agents to use the `sorta` command.

use std::path::{Path, PathBuf};

use sorta_core::write_atomic;

/// It points to `sorta guide` for the details, so it stays right when the command changes.
const SKILL: &str = include_str!("skill.txt");

/// Agents, and the folder in the user's home that shows they are used here.
const AGENTS: [(&str, &str); 5] = [
    (CLAUDE_CODE, ".claude"),
    ("Codex", ".codex"),
    ("Cursor", ".cursor"),
    ("Gemini CLI", ".gemini"),
    ("OpenCode", ".config/opencode"),
];
/// Reads skills only from its own folder. The others share `.agents`.
const CLAUDE_CODE: &str = "Claude Code";

/// What someone pastes into an agent that Sorta doesn't know, which then adds the skill itself.
pub fn prompt() -> String {
    format!(
        "Add a skill to yourself for Sorta, an app on this computer that sorts and renames files. Save the \
         text between the lines below, unchanged, as `sorta/SKILL.md` where you keep your skills. If you \
         have no skills, add it to the instructions you read at the start of every session. Then tell me \
         where you put it.\n\n<skill>\n{SKILL}</skill>\n"
    )
}

/// The agents on this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Agents {
    pub names: Vec<&'static str>,
    /// All of them have the skill.
    pub ready: bool,
}

impl Agents {
    pub fn find(home: &Path) -> Self {
        let used = AGENTS.into_iter().filter(|(_, dir)| home.join(dir).is_dir());
        Agents { names: used.map(|(name, _)| name).collect(), ready: places(home).iter().all(|path| path.is_file()) }
    }

    /// Such as "Claude Code, Codex and Cursor".
    pub fn list(&self) -> String {
        match self.names.as_slice() {
            [] => "your AI agents".into(),
            [name] => (*name).into(),
            [names @ .., last] => format!("{} and {last}", names.join(", ")),
        }
    }
}

/// Where the skill belongs. With no agent here yet, that is the folder most of them share.
fn places(home: &Path) -> Vec<PathBuf> {
    let used =
        |claude: bool| AGENTS.iter().any(|(name, dir)| (*name == CLAUDE_CODE) == claude && home.join(dir).is_dir());
    let mut dirs = Vec::new();
    if used(true) {
        dirs.push(".claude");
    }
    if used(false) || dirs.is_empty() {
        dirs.push(".agents");
    }
    dirs.into_iter().map(|dir| home.join(dir).join("skills").join("sorta").join("SKILL.md")).collect()
}

/// Adds the skill where it is missing, and returns the folders it is in.
pub fn add(home: &Path) -> Result<Vec<PathBuf>, String> {
    let mut dirs = Vec::new();
    for path in places(home) {
        let dir = path.parent().unwrap_or(home).to_path_buf();
        if !path.is_file() {
            std::fs::create_dir_all(&dir)
                .and_then(|()| write_atomic(&path, SKILL.as_bytes()))
                .map_err(|e| format!("Couldn't write {}: {e}", path.display()))?;
        }
        dirs.push(dir);
    }
    Ok(dirs)
}

pub fn remove(home: &Path) -> Result<(), String> {
    for path in places(home).into_iter().filter(|path| path.is_file()) {
        std::fs::remove_file(&path).map_err(|e| format!("Couldn't delete {}: {e}", path.display()))?;
        // Stays if the user keeps something else in it.
        path.parent().map(std::fs::remove_dir);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_agent_gets_the_skill_where_it_looks() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let (claude, shared) = (home.join(".claude/skills/sorta"), home.join(".agents/skills/sorta"));
        std::fs::create_dir(home.join(".claude")).unwrap();
        assert_eq!(add(home).unwrap(), std::slice::from_ref(&claude));
        assert!(claude.join("SKILL.md").is_file() && !shared.exists());

        // An agent that came later doesn't have it yet.
        std::fs::create_dir(home.join(".codex")).unwrap();
        let agents = Agents::find(home);
        assert_eq!((agents.list().as_str(), agents.ready), ("Claude Code and Codex", false));

        // A skill the user changed is left as it is.
        std::fs::write(claude.join("SKILL.md"), "mine").unwrap();
        add(home).unwrap();
        assert_eq!(std::fs::read_to_string(claude.join("SKILL.md")).unwrap(), "mine");
        assert!(Agents::find(home).ready && shared.join("SKILL.md").is_file());

        std::fs::write(claude.join("notes.md"), "notes").unwrap();
        remove(home).unwrap();
        assert!(!Agents::find(home).ready && !shared.exists() && claude.join("notes.md").is_file());
    }

    #[test]
    fn agents_can_read_the_skill() {
        let (head, body) = SKILL.strip_prefix("---\n").unwrap().split_once("\n---\n").unwrap();
        let fields: Vec<_> = head.lines().filter_map(|line| line.split_once(": ")).collect();
        assert_eq!(fields.iter().map(|(name, _)| *name).collect::<Vec<_>>(), ["name", "description"]);
        assert_eq!(fields[0].1, "sorta");
        assert!(fields[1].1.len() < 1024 && !fields[1].1.contains(": "), "it must stay plain YAML");
        assert!(body.contains("sorta guide"));
    }
}
