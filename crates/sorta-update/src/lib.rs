//! Finds, checks and installs new versions of Sorta: the app and the `sorta` command together.
//!
//! A new version is downloaded and unpacked next to the app first, so replacing the app is only a
//! rename. The app does that when it starts, before it has opened anything.

#![forbid(unsafe_code)]

mod place;
mod release;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use semver::Version;
use serde::{Deserialize, Serialize};
use sorta_core::{Error, Result, write_atomic};

pub use place::App;
pub use release::{Release, Step, latest};

/// What people can always do instead.
pub const INSTALL: &str = if cfg!(windows) {
    "irm https://raw.githubusercontent.com/electr1fy0/sorta/main/install.ps1 | iex"
} else {
    "curl -fsSL https://raw.githubusercontent.com/electr1fy0/sorta/main/install.sh | sh"
};

/// The version of this program.
pub fn current() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo checks it")
}

pub(crate) fn failed(e: impl std::fmt::Display) -> Error {
    Error::new("update_failed", format!("could not update: {e}"))
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Runs a program without a window and returns what it printed.
pub(crate) fn run(command: &mut Command) -> Result<String> {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, CREATE_NO_WINDOW);
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command.output().map_err(|e| failed(format!("{name}: {e}")))?;
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr);
        return Err(failed(format!("{name}: {} {}", output.status, why.trim())));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// What the app remembers about updates between launches.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    ready: Option<Ready>,
    /// The version that couldn't be installed, so it isn't downloaded again on every launch.
    failed: Option<Version>,
}

/// A version that only has to take the place of the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Ready {
    version: Version,
    app: PathBuf,
    new: PathBuf,
}

/// Updates the app this process runs from.
#[derive(Debug, Clone)]
pub struct Updater {
    app: App,
    data_dir: PathBuf,
}

impl Updater {
    /// `None` if this copy can't replace itself, such as one from a package manager.
    pub fn new(data_dir: &Path) -> Option<Self> {
        Some(Updater { app: App::running()?, data_dir: data_dir.to_path_buf() })
    }

    fn path(&self) -> PathBuf {
        self.data_dir.join("update.json")
    }

    fn load(&self) -> Saved {
        std::fs::read(self.path()).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
    }

    fn save(&self, saved: &Saved) -> Result<()> {
        let data = serde_json::to_vec_pretty(saved).map_err(failed)?;
        write_atomic(&self.path(), &data).map_err(|e| Error::io(&self.path(), &e))
    }

    /// Whether installing this version went wrong before.
    pub fn has_failed(&self, version: &Version) -> bool {
        self.load().failed.as_ref() == Some(version)
    }

    /// Downloads a version, so that the next start of the app switches to it.
    pub fn prepare(&self, release: &Release, progress: &mut dyn FnMut(Step)) -> Result<()> {
        if self.load().ready.is_some_and(|ready| ready.version == release.version && ready.new.exists()) {
            return Ok(());
        }
        // Forgotten first: its files are about to go.
        self.save(&Saved::default())?;
        // The command or the install script may have replaced the app while it was running.
        if self.app.version().is_some_and(|version| version >= release.version) {
            return Ok(());
        }
        let new = self.app.stage(release, &self.app.workspace("app"), progress)?;
        let ready = Ready { version: release.version.clone(), app: self.app.path().into(), new };
        self.save(&Saved { ready: Some(ready), failed: None })
    }

    /// Deletes what an earlier update left behind.
    pub fn clean(&self) {
        if self.load().ready.is_none() {
            std::fs::remove_dir_all(self.app.workspace("app")).ok();
        }
    }

    /// Switches to the version that is ready, if there is one, and starts it with `args`. Call this
    /// first thing. Returns whether this process should end. On Linux it becomes the new version
    /// instead of returning.
    pub fn switch(&self, args: Vec<OsString>) -> bool {
        if self.app.came_by_exec() {
            // If it can't be opened again, going on without an icon is better than not at all.
            return self.app.open_after_exit(&args).is_ok();
        }
        let Saved { ready: Some(ready), .. } = self.load() else { return false };
        // Forgotten first, so a problem can't come back on every start.
        if self.save(&Saved::default()).is_err() || ready.app != self.app.path() || ready.version <= current() {
            return false;
        }
        let switched = self.app.switch(&ready.new, &ready.version, args);
        if switched.is_err() {
            self.save(&Saved { ready: None, failed: Some(ready.version) }).ok();
        }
        switched.is_ok()
    }

    /// Makes the app start again once this process has ended. Returns `false` where Rune does that well.
    pub fn restarts_after_exit(&self) -> bool {
        match self.app {
            App::Windows(_) => self.switch(Vec::new()),
            App::Mac(_) => false,
            App::Unpacked(_) | App::AppImage(_) => self.app.start_after_exit().is_ok(),
        }
    }
}

/// The rest of [`Updater::switch`] on Windows, in a program of its own, because the setup program
/// can't replace a program that runs.
pub fn finish(data_dir: &Path, root: &Path, setup: &Path, version: &Version, args: &[OsString]) -> Result<()> {
    let app = App::Windows(root.to_path_buf());
    let installed = app.replace(setup, version);
    if installed.is_err() {
        let updater = Updater { app: app.clone(), data_dir: data_dir.to_path_buf() };
        updater.save(&Saved { ready: None, failed: Some(version.clone()) }).ok();
    }
    // If that failed, the old version still works.
    place::start(Command::new(app.program()).args(args))?;
    installed
}

/// Updates an app for the `sorta` command, whether the app is open or not.
pub fn update_app(app: &App, release: &Release, progress: &mut dyn FnMut(Step)) -> Result<()> {
    let workspace = app.workspace("command");
    let result = app.stage(release, &workspace, progress).and_then(|new| app.replace(&new, &release.version));
    std::fs::remove_dir_all(&workspace).ok();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn updater(dir: &Path) -> Updater {
        let app = App::Unpacked(dir.join("sorta-app"));
        std::fs::create_dir_all(app.program().parent().unwrap()).unwrap();
        std::fs::write(app.program(), "old").unwrap();
        Updater { app, data_dir: dir.to_path_buf() }
    }

    fn ready(updater: &Updater, version: &str) -> Ready {
        let new = updater.app.workspace("app").join("new");
        std::fs::create_dir_all(new.join("usr/bin")).unwrap();
        std::fs::write(new.join("usr/bin/sorta-app"), "new").unwrap();
        Ready { version: Version::parse(version).unwrap(), app: updater.app.path().into(), new }
    }

    #[test]
    fn a_ready_version_takes_the_place_of_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let updater = updater(dir.path());
        let ready = ready(&updater, "99.0.0");
        updater.app.replace(&ready.new, &ready.version).unwrap();
        assert_eq!(std::fs::read_to_string(updater.app.program()).unwrap(), "new");
        updater.clean();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "nothing is left behind");
    }

    #[test]
    fn only_a_mac_app_that_left_the_old_one_behind_came_by_exec() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::Mac(dir.path().join("Sorta.app"));
        assert!(!app.came_by_exec());
        let old = app.workspace("app").join("old");
        std::fs::create_dir_all(&old).unwrap();
        assert!(!App::Unpacked(dir.path().join("Sorta.app")).came_by_exec());
        assert!(app.came_by_exec());
        assert!(!app.came_by_exec(), "it never starts over twice");
    }

    #[test]
    fn a_failed_switch_keeps_the_app_and_isnt_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let updater = updater(dir.path());
        let ready = ready(&updater, "99.0.0");
        let version = ready.version.clone();
        std::fs::remove_dir_all(&ready.new).unwrap();
        updater.save(&Saved { ready: Some(ready), failed: None }).unwrap();
        assert!(!updater.switch(Vec::new()));
        assert_eq!(std::fs::read_to_string(updater.app.program()).unwrap(), "old");
        assert!(updater.has_failed(&version));
        assert!(!updater.switch(Vec::new()));
    }

    #[test]
    fn an_older_version_or_another_app_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let updater = updater(dir.path());
        let old = ready(&updater, "0.1.0");
        let other = Ready { app: dir.path().join("other"), ..ready(&updater, "99.0.0") };
        for ready in [old, other] {
            updater.save(&Saved { ready: Some(ready), failed: None }).unwrap();
            assert!(!updater.switch(Vec::new()));
            assert_eq!(std::fs::read_to_string(updater.app.program()).unwrap(), "old");
        }
    }
}
