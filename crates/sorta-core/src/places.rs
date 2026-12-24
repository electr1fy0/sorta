//! Folders whose contents run by themselves or are trusted, such as the one for programs that start at login or the
//! one with SSH keys. Sorta puts nothing into them: a rule that someone else wrote, or a slip, could otherwise turn
//! a download into a program that runs, or into a key that lets someone in.

use std::path::{Component, Path, PathBuf};

use crate::config::Rule;
use crate::{paths, t};

/// From the home folder.
const AT_HOME: [&str; 21] = [
    ".ssh",
    ".gnupg",
    ".aws",
    ".kube",
    ".docker",
    ".config/autostart",
    ".config/systemd",
    ".config/fish",
    ".config/environment.d",
    ".local/bin",
    ".local/share/systemd",
    ".local/share/applications",
    "bin",
    "library/launchagents",
    "library/launchdaemons",
    "library/services",
    "appdata/roaming/microsoft/windows/start menu",
    "documents/powershell",
    "documents/windowspowershell",
    "onedrive/documents/powershell",
    "onedrive/documents/windowspowershell",
];

fn home() -> Option<PathBuf> {
    std::env::home_dir().and_then(|home| dunce::canonicalize(home).ok())
}

fn parts(path: &Path) -> Vec<String> {
    let names = path.components().filter_map(|part| match part {
        Component::Normal(name) => Some(paths::collision_key(&name.to_string_lossy())),
        _ => None,
    });
    names.collect()
}

/// Follows the links on the way, as far as the folders are there.
fn resolved(path: &Path) -> PathBuf {
    let mut missing = Vec::new();
    let mut there = path;
    loop {
        if let Ok(real) = dunce::canonicalize(there) {
            return missing.iter().rev().fold(real, |path, name| path.join(name));
        }
        let (Some(parent), Some(name)) = (there.parent(), there.file_name()) else { return path.to_owned() };
        missing.push(name);
        there = parent;
    }
}

fn is_inside(path: &[String], home: &[String]) -> bool {
    // The hooks of a git repository run by themselves, wherever it is.
    if path.iter().any(|part| part == ".git") {
        return true;
    }
    let Some(rest) = path.strip_prefix(home).filter(|_| !home.is_empty()) else { return false };
    AT_HOME.iter().any(|folder| {
        let mut rest = rest.iter();
        folder.split('/').all(|wanted| rest.next().is_some_and(|part| part == wanted))
    })
}

/// Whether this path is, or is in, one of these folders.
pub(crate) fn is_trusted(path: &Path) -> bool {
    let home = home().map(|home| parts(&home)).unwrap_or_default();
    is_inside(&parts(path), &home) || is_inside(&parts(&resolved(path)), &home)
}

/// Why nothing may go there.
pub(crate) fn reason(folder: &str) -> String {
    t!("{folder} runs or trusts what is in it, so Sorta puts nothing there", folder = folder)
}

/// Why a rule of the folder `root` can't send files to `folder`, as someone wrote it. Without a `root`, such as for
/// a template, a folder inside the sorted one can only be judged by its own name.
pub fn refused_folder(root: Option<&Path>, folder: &str) -> Option<String> {
    let folder = folder.trim();
    if folder.is_empty() {
        return None;
    }
    let path = match folder.strip_prefix('~') {
        Some(rest) => home()?.join(rest.trim_start_matches(['/', '\\'])),
        None if crate::is_elsewhere(folder) => PathBuf::from(folder),
        None => match root {
            Some(root) => root.join(folder),
            None => PathBuf::from(folder),
        },
    };
    // `..` can't be part of a rule's folder, so it needs no thought here.
    is_trusted(&path).then(|| reason(folder))
}

/// Why a rule can't do what it says, because of where it sends files or copies.
pub fn refused_rule(root: Option<&Path>, rule: &Rule) -> Option<String> {
    let moves = (!rule.trash && !rule.stay).then_some(rule.folder.as_str());
    moves.into_iter().chain(rule.also.copy_to.as_deref()).find_map(|folder| refused_folder(root, folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_that_run_or_trust_their_files_are_known() {
        let home = parts(Path::new("/home/dana"));
        let inside = |path: &str| is_inside(&parts(Path::new(path)), &home);
        for path in [
            "/home/dana/.ssh",
            "/home/dana/.SSH/keys",
            "/home/dana/.config/autostart/a.desktop",
            "/home/dana/Library/LaunchAgents",
            "/home/dana/AppData/Roaming/Microsoft/Windows/Start Menu/Programs/Startup",
            "/home/dana/code/app/.git/hooks",
        ] {
            assert!(inside(path), "{path}");
        }
        for path in ["/home/dana/.config", "/home/dana/Documents/ssh", "/home/dana/code/bin", "/srv/.ssh-notes"] {
            assert!(!inside(path), "{path}");
        }
    }
}
