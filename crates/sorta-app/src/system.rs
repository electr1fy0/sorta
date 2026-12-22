//! The parts of the system the app touches besides files: the credential store, opening at login,
//! the `sorta` command and the thread that looks after folders.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::credentials::Credentials;
use rune::login_item::{self, LoginItemOptions};
use sorta_core::ai::{Model, Server};
use sorta_core::{Job, Sorta, Watch};

use crate::settings::InstalledCommand;
use crate::state::Link;

/// Starts without a window. A Mac can't pass this at login, so there the window opens.
pub const BACKGROUND: &str = "--background";
pub const APP_ID: &str = "io.github.electr1fy0.sorta";
const KEY_SERVICE: &str = "io.github.electr1fy0.sorta.ai";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The AI server with the saved key, or the one from the environment. This can wait for a prompt.
pub fn ai_server() -> sorta_core::Result<Arc<dyn Model>> {
    let saved = Credentials::system().read(KEY_SERVICE).ok().flatten();
    let key = saved.and_then(|saved| String::from_utf8(saved.secret().to_vec()).ok());
    let server = match key {
        Some(key) => Server::new(&key, std::env::var("GROQ_BASE_URL").ok().as_deref(), None),
        None => Server::from_env(None),
    };
    server.map(|server| Arc::new(server) as Arc<dyn Model>)
}

pub fn save_key(key: Option<&str>) -> Result<(), String> {
    let store = Credentials::system();
    let result = match key {
        Some(key) => store.write(KEY_SERVICE, "groq", key.as_bytes()),
        None => store.delete(KEY_SERVICE).map(|_| ()),
    };
    result.map_err(|e| format!("Your system's password store said: {e}"))
}

fn login_options() -> LoginItemOptions {
    LoginItemOptions::new().app_id(APP_ID).display_name("Sorta").arg(BACKGROUND)
}

pub fn opens_at_login() -> bool {
    login_item::status_with(&login_options()).is_enabled()
}

pub fn set_open_at_login(on: bool) -> Result<bool, String> {
    login_item::set_enabled_with(on, &login_options()).map_err(|e| format!("Couldn't change that: {e}"))?;
    Ok(opens_at_login())
}

const COMMAND: &str = if cfg!(windows) { "sorta.exe" } else { "sorta" };

/// The command that came with the app.
fn bundled_command() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?.canonicalize().ok()?;
    let dir = program.parent()?;
    // Next to the app after a Linux package, or in Windows, Mac and AppImage bundles.
    let places = ["", "bin", "../Resources/bin", "../share/sorta-app/bin"].map(|place| dir.join(place).join(COMMAND));
    // `sorta` and `Sorta` are the same file on disks that ignore case.
    places.into_iter().find(|path| path.is_file() && path.canonicalize().is_ok_and(|path| path != program))
}

fn command_dir(home: &Path) -> PathBuf {
    if cfg!(windows) {
        // Windows puts this folder on every user's PATH.
        let local = std::env::var_os("LOCALAPPDATA").map_or_else(|| home.join("AppData/Local"), PathBuf::from);
        return local.join("Microsoft").join("WindowsApps");
    }
    home.join(".local").join("bin")
}

/// Copies the command to a place where terminals find it.
pub fn install_command() -> Result<(InstalledCommand, String), String> {
    let source = bundled_command().ok_or("This copy of the app didn't come with the command.")?;
    if source.starts_with("/usr/bin") {
        return Err("It is already installed. Open a terminal and type: sorta guide".into());
    }
    let home = std::env::home_dir().ok_or("Couldn't find your home folder.")?;
    let dir = command_dir(&home);
    let command = copy_command(&source, &dir)?;
    let mut note = format!("Installed. Open a new terminal and type: sorta guide\n{}", command.path.display());
    if cfg!(target_os = "macos") {
        // A Mac doesn't look in this folder until the shell is told to.
        let profile = home.join(".zprofile");
        let text = std::fs::read_to_string(&profile).unwrap_or_default();
        if !text.contains(".local/bin") {
            let gap = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
            let line = format!("{text}{gap}export PATH=\"$HOME/.local/bin:$PATH\"\n");
            std::fs::write(&profile, line).map_err(|e| format!("Couldn't change {}: {e}", profile.display()))?;
            note += "\nAdded that folder to your PATH in ~/.zprofile.";
        }
    }
    Ok((command, note))
}

fn copy_command(source: &Path, dir: &Path) -> Result<InstalledCommand, String> {
    let path = dir.join(COMMAND);
    let failed = |e: std::io::Error| format!("Couldn't write {}: {e}", path.display());
    std::fs::create_dir_all(dir).map_err(failed)?;
    let new = dir.join(format!(".{COMMAND}.new"));
    let copy = || {
        std::fs::copy(source, &new)?;
        // Some packages don't keep this permission.
        #[cfg(unix)]
        std::fs::set_permissions(&new, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
        std::fs::rename(&new, &path)
    };
    copy().map_err(|e| {
        std::fs::remove_file(&new).ok();
        failed(e)
    })?;
    Ok(InstalledCommand { path, version: VERSION.into() })
}

/// Brings an installed command up to date after the app was updated.
pub fn refresh_command(installed: Option<InstalledCommand>, link: Link) {
    let Some(installed) = installed.filter(|command| command.version != VERSION && command.path.is_file()) else {
        return;
    };
    let work = move || {
        let dir = installed.path.parent();
        let copied = bundled_command().zip(dir).and_then(|(source, dir)| copy_command(&source, dir).ok());
        if let Some(command) = copied {
            link.send(move |app| {
                app.settings.command = Some(command);
                app.settings.save(app.sorta.data_dir()).ok();
            });
        }
    };
    rune::task::spawn("sorta-command", work).ok();
}

/// Looks after folders for as long as the app runs, also while its window is closed.
pub fn look_after(sorta: Sorta, folders: Arc<Mutex<Vec<PathBuf>>>, link: Link) {
    let work = move || {
        let mut watches: HashMap<PathBuf, Watch> = HashMap::new();
        loop {
            let wanted = folders.lock().map(|folders| folders.clone()).unwrap_or_default();
            watches.retain(|path, _| {
                let keep = wanted.contains(path);
                if !keep {
                    sorta.stop_watching(path);
                }
                keep
            });
            for path in wanted {
                if !watches.contains_key(&path) {
                    // The folder may be on a disk that comes back later.
                    let Ok(watch) = sorta.watch(&path) else { continue };
                    watches.insert(path.clone(), watch);
                }
                let Some(watch) = watches.get_mut(&path) else { continue };
                if let Ok(Some(record)) = sorta.sort_arrivals(watch, &Job::default()) {
                    link.send(move |app| app.arrived(record));
                }
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    };
    std::thread::Builder::new().name("sorta-watch".into()).spawn(work).ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installing_the_command_replaces_an_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("new");
        std::fs::write(&source, "new").unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        std::fs::write(bin.join(COMMAND), "old").unwrap();
        let installed = copy_command(&source, &bin).unwrap();
        assert_eq!(std::fs::read_to_string(&installed.path).unwrap(), "new");
        assert_eq!(std::fs::read_dir(&bin).unwrap().count(), 1);
    }
}
