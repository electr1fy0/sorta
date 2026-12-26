//! The parts of the system the app touches besides files: opening at login,
//! the `sorta` command and the threads that look after folders.

use sorta_core::t;
use std::io::Write as _;
use std::io::ErrorKind;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::Thread;
use std::time::Duration;

use rune::login_item::{self, LoginItemOptions};
use sorta_core::{Error, Job, Sorta, Watch};

use crate::settings::InstalledCommand;
use crate::state::{Link, sentence};

/// Starts without a window. A Mac can't pass this at login, so there the window opens.
pub const BACKGROUND: &str = "--background";
pub const APP_ID: &str = "io.github.electr1fy0.sorta";
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn login_options() -> LoginItemOptions {
    LoginItemOptions::new().app_id(APP_ID).display_name("Sorta").arg(BACKGROUND)
}

pub fn opens_at_login() -> bool {
    login_item::status_with(&login_options()).is_enabled()
}

pub fn set_open_at_login(on: bool) -> Result<bool, String> {
    login_item::set_enabled_with(on, &login_options()).map_err(|e| t!("Couldn't change that: {error}", error = e))?;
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
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|local| local.starts_with(home));
        let local = local.unwrap_or_else(|| home.join("AppData/Local"));
        return local.join("Microsoft").join("WindowsApps");
    }
    home.join(".local").join("bin")
}

/// Whether agents can run the command, from this app or installed in another way.
pub fn has_command(home: &Path) -> bool {
    let dirs = [command_dir(home), home.join(".cargo").join("bin"), PathBuf::from("/usr/bin")];
    dirs.iter().any(|dir| dir.join(COMMAND).is_file())
}

/// Copies the command to a place where terminals find it.
pub fn install_command(home: &Path) -> Result<(InstalledCommand, String), String> {
    let source = bundled_command().ok_or(t!("This copy of the app didn't come with the command."))?;
    if source.starts_with("/usr/bin") {
        return Err(t!("It is already installed. Open a terminal and type: sorta guide").into());
    }
    let dir = command_dir(home);
    let command = copy_command(&source, &dir)?;
    let mut note =
        format!("{}\n{}", t!("Installed. Open a new terminal and type: sorta guide"), command.path.display());
    if cfg!(target_os = "macos") {
        // A Mac doesn't look in this folder until the shell is told to.
        let profile = home.join(".zprofile");
        if add_to_path(&profile)
            .map_err(|e| t!("Couldn't change {path}: {error}", path = profile.display(), error = e))?
        {
            note.push('\n');
            note += t!("Added that folder to your PATH in ~/.zprofile.");
        }
    }
    Ok((command, note))
}

/// Adds a line for `~/.local/bin` to the end of a shell's profile, and says whether it did. What is in the file
/// stays as it is, and a file that can't be read is left alone.
fn add_to_path(profile: &Path) -> std::io::Result<bool> {
    let text = match std::fs::read(profile) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        read => read?,
    };
    if text.windows(10).any(|part| part == b".local/bin") {
        return Ok(false);
    }
    let gap = if text.is_empty() || text.ends_with(b"\n") { "" } else { "\n" };
    let mut file = std::fs::File::options().append(true).create(true).open(profile)?;
    writeln!(file, "{gap}export PATH=\"$HOME/.local/bin:$PATH\"")?;
    Ok(true)
}

fn copy_command(source: &Path, dir: &Path) -> Result<InstalledCommand, String> {
    let path = dir.join(COMMAND);
    let failed = |e: std::io::Error| t!("Couldn't write {path}: {error}", path = path.display(), error = e);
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

/// Why new files in a watched folder aren't sorted now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    Missing,
    NotAllowed,
    Other(String),
}

impl Trouble {
    fn of(path: &Path, error: &Error) -> Self {
        match std::fs::read_dir(path).map_err(|e| e.kind()) {
            Err(ErrorKind::NotFound) => Trouble::Missing,
            Err(ErrorKind::PermissionDenied) => Trouble::NotAllowed,
            _ => Trouble::Other(sentence(error)),
        }
    }
}

/// Opens the system's page that lets apps read folders.
pub fn open_privacy_settings() -> Result<(), String> {
    const PAGE: &str = "x-apple.systempreferences:com.apple.preference.security?Privacy_FilesAndFolders";
    let opened = std::process::Command::new("/usr/bin/open").arg(PAGE).spawn();
    opened.map(drop).map_err(|e| t!("Couldn't open System Settings: {error}", error = e))
}

/// One thread for each watched folder, so a folder that is stuck doesn't hold up the others. They run
/// for as long as the app does, also while its window is closed.
#[derive(Default)]
pub struct Watched {
    folders: Vec<(PathBuf, Arc<Watcher>)>,
    /// What Settings says about renamed files, for every thread.
    sort_renamed: Arc<AtomicBool>,
    /// What the threads need. Without it the folders are only remembered.
    tools: Option<(Sorta, Link)>,
}

#[derive(Default)]
struct Watcher {
    stopped: AtomicBool,
    /// The user doesn't want to wait for the next try.
    now: AtomicBool,
    thread: OnceLock<Thread>,
}

impl Watcher {
    fn wake(&self) {
        if let Some(thread) = self.thread.get() {
            thread.unpark();
        }
    }
}

impl Watched {
    pub fn start(&mut self, sorta: Sorta, link: Link) {
        self.tools = Some((sorta, link));
        for (path, watcher) in &self.folders {
            self.spawn(path, watcher);
        }
    }

    pub fn set(&mut self, wanted: Vec<PathBuf>) {
        self.folders.retain(|(path, watcher)| {
            let keep = wanted.contains(path);
            if !keep {
                watcher.stopped.store(true, Ordering::Relaxed);
                watcher.wake();
            }
            keep
        });
        for path in wanted {
            if !self.contains(&path) {
                let watcher = Arc::new(Watcher::default());
                self.spawn(&path, &watcher);
                self.folders.push((path, watcher));
            }
        }
    }

    pub fn sort_renamed(&self, on: bool) {
        self.sort_renamed.store(on, Ordering::Relaxed);
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.folders.iter().any(|(watched, _)| watched == path)
    }

    /// Looks at a folder now instead of in a while.
    pub fn look_now(&self, path: &Path) {
        for (_, watcher) in self.folders.iter().filter(|(watched, _)| watched == path) {
            watcher.now.store(true, Ordering::Relaxed);
            watcher.wake();
        }
    }

    fn spawn(&self, path: &Path, watcher: &Arc<Watcher>) {
        let Some((sorta, link)) = self.tools.clone() else { return };
        let (folder, own, renamed) = (path.to_owned(), watcher.clone(), self.sort_renamed.clone());
        let work = move || look_after(&sorta, &folder, &own, &renamed, &link);
        match std::thread::Builder::new().name("sorta-watch".into()).spawn(work) {
            Ok(thread) => {
                watcher.thread.set(thread.thread().clone()).ok();
            }
            Err(e) => {
                if let Some((_, link)) = &self.tools {
                    let (path, trouble) =
                        (path.to_owned(), Trouble::Other(t!("Couldn't start watching: {error}", error = e)));
                    link.send(move |app| app.watching_went(path, Some(trouble)));
                }
            }
        }
    }
}

fn look_after(sorta: &Sorta, path: &Path, watcher: &Watcher, renamed: &AtomicBool, link: &Link) {
    const TRY_AGAIN: Duration = Duration::from_secs(3);
    let mut watch: Option<Watch> = None;
    let mut told = None;
    while !watcher.stopped.load(Ordering::Relaxed) {
        // A file that Sorta can't cope with must not end watching.
        let result = catch_unwind(AssertUnwindSafe(|| {
            let watch = match &mut watch {
                Some(watch) => watch,
                // The folder may be on a disk that comes back later.
                none => none.insert(sorta.watch(path)?),
            };
            watch.sort_renamed(renamed.load(Ordering::Relaxed));
            if watcher.now.swap(false, Ordering::Relaxed) {
                watch.look_now();
            }
            sorta.sort_arrivals(watch, &Job { cancelled: Some(&watcher.stopped), progress: None })
        }));
        let crashed = result.is_err();
        let trouble = match result {
            Ok(Ok(record)) => {
                if let Some(record) = record {
                    link.send(move |app| app.arrived(record));
                }
                None
            }
            Ok(Err(e)) if e.code == "cancelled" => continue,
            Ok(Err(e)) => Some(Trouble::of(path, &e)),
            Err(_) => Some(Trouble::Other(t!("Sorta stumbled over a file here. It keeps trying.").into())),
        };
        if trouble != told {
            let (path, trouble) = (path.to_owned(), trouble.clone());
            link.send(move |app| app.watching_went(path, trouble));
        }
        told = trouble;
        let rest = watch.as_ref().map_or(TRY_AGAIN, Watch::rest);
        std::thread::park_timeout(if crashed { rest.max(TRY_AGAIN) } else { rest });
    }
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
