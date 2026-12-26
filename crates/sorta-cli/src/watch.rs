//! `sorta watch`. The app watches folders, so this asks the app to, and then reads its settings to see that it did.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sorta_core::{Error, Result, Sorta};
use sorta_update::App;

use crate::Global;
use crate::output::Output;

/// What the app is started with, see `sorta-app`.
const WATCH: &str = "--watch";
const UNWATCH: &str = "--unwatch";
const BACKGROUND: &str = "--background";

const PATIENCE: Duration = Duration::from_secs(20);

/// The part of the app's settings that matters here.
#[derive(Default)]
pub struct Settings {
    pub folders: Vec<(PathBuf, bool)>,
    /// The language that someone chose for the app.
    pub language: Option<String>,
    paused: bool,
    program: Option<PathBuf>,
}

impl Settings {
    pub fn read(sorta: &Sorta) -> Self {
        let data = std::fs::read(sorta.data_dir().join("app.json")).ok();
        let value: Value = data.and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        let folder = |folder: &Value| Some((PathBuf::from(folder["path"].as_str()?), folder["automatic"] == true));
        Settings {
            folders: value["folders"].as_array().into_iter().flatten().filter_map(folder).collect(),
            language: value["language"].as_str().map(str::to_owned),
            paused: value["paused"] == true,
            program: value["program"].as_str().map(PathBuf::from),
        }
    }

    fn watches(&self, path: &Path) -> bool {
        !self.paused && self.automatic(path)
    }

    fn automatic(&self, path: &Path) -> bool {
        self.folders.iter().any(|(folder, automatic)| *automatic && folder == path)
    }
}

/// Says that a folder has rules now, so that the app shows it, and returns whether it watches it. The app reads
/// and removes this list, so that only it writes its settings.
pub fn has_rules(sorta: &Sorta, dir: &Path) -> Result<bool> {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let dir = real(dir);
    let settings = Settings::read(sorta);
    let listed = settings.folders.iter().map(|(path, _)| path).find(|path| real(path) == dir);
    if let Some(path) = listed {
        return Ok(settings.watches(path));
    }
    let list = sorta.data_dir().join("added");
    let failed = |e| Error::io(&list, &e);
    std::fs::create_dir_all(sorta.data_dir()).map_err(failed)?;
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&list).map_err(failed)?;
    writeln!(file, "{}", plain(dir).display()).map_err(failed)?;
    Ok(false)
}

pub fn list(sorta: &Sorta, output: &Output) {
    let settings = Settings::read(sorta);
    let folders: Vec<Value> = settings
        .folders
        .iter()
        .map(|(path, automatic)| json!({"path": path, "watching": *automatic && !settings.paused}))
        .collect();
    output.result(json!({"folders": folders, "paused": settings.paused}), || {
        if settings.folders.is_empty() {
            return "Sorta has no folders yet. To watch one: sorta watch DIR".into();
        }
        let state = |on: bool| match (on, settings.paused) {
            (true, false) => "watching",
            (true, true) => "paused",
            (false, _) => "off",
        };
        settings.folders.iter().map(|(path, on)| format!("{:<8}  {}\n", state(*on), path.display())).collect()
    });
}

pub fn set(dir: &Path, on: bool, sorta: &Sorta, global: &Global, output: &Output) -> Result<()> {
    let real = |path: &Path| path.canonicalize().ok();
    let full = real(dir).filter(|path| path.is_dir());
    let full = full.ok_or_else(|| Error::new("invalid_root", format!("{} is not a folder", dir.display())))?;
    let settings = Settings::read(sorta);
    // The app knows a folder by the path it was added with.
    let listed = settings.folders.iter().map(|(path, _)| path).find(|path| real(path).as_ref() == Some(&full));
    let path = listed.cloned().unwrap_or_else(|| plain(full));
    if on {
        match sorta.check_folder(&path) {
            Err(error) if error.code == "protected_folder" && global.anyway => {
                if !global.dry_run {
                    sorta.allow(&path, true)?;
                }
            }
            result => result?,
        }
    }
    // A pause hides activity without disabling individual folders.
    let needs_change = |settings: &Settings| if on { !settings.watches(&path) } else { settings.automatic(&path) };
    let changed = !global.dry_run && needs_change(&settings);
    if changed {
        start(&settings, &path, if on { WATCH } else { UNWATCH })?;
        let asked = Instant::now();
        while needs_change(&Settings::read(sorta)) {
            if asked.elapsed() > PATIENCE {
                let message = "the Sorta app didn't answer. Open it and switch watching on there";
                return Err(Error::new("app_not_responding", message));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    let value = json!({"path": path, "watching": on, "changed": changed});
    output.result(value, || {
        let shown = path.display();
        match (global.dry_run, on) {
            (true, true) => format!("Would watch {shown}"),
            (true, false) => format!("Would stop watching {shown}"),
            (false, true) => format!("Watching {shown}. Files that arrive from now on are sorted by its rules."),
            (false, false) => format!("No longer watching {shown}"),
        }
    });
    Ok(())
}

/// Without the `\\?\` that Windows puts in front of a full path.
pub fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

/// The app's program: the one that ran last, or else the one that this command came with.
fn program(settings: &Settings) -> Option<PathBuf> {
    let beside = || {
        let command = std::env::current_exe().ok()?.canonicalize().ok()?;
        let beside = command.with_file_name(format!("sorta-app{}", std::env::consts::EXE_SUFFIX));
        let around = || App::of_command(&command).map(|app| app.program());
        Some(beside).filter(|path| path.is_file()).or_else(around)
    };
    settings.program.clone().filter(|path| path.is_file()).or_else(beside).filter(|path| path.is_file())
}

/// Starts the app, or tells the one that runs. It goes on after this command ends.
fn start(settings: &Settings, dir: &Path, flag: &str) -> Result<()> {
    let program = program(settings).ok_or_else(|| {
        Error::new("app_not_found", "watching needs the Sorta app. Install it, open it once and try again")
    })?;
    // A Mac has to open the app itself, or it would get the permissions of the terminal.
    let bundle = program.ancestors().find(|dir| dir.extension().is_some_and(|extension| extension == "app"));
    let mut command = match bundle.filter(|_| cfg!(target_os = "macos")) {
        Some(bundle) => {
            let mut command = Command::new("/usr/bin/open");
            command.args(["-g", "-n", "-a"]).arg(bundle).arg("--args");
            command
        }
        None => Command::new(&program),
    };
    command.arg(BACKGROUND).arg(flag).arg(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Ctrl-C in this terminal is not for the app.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command.spawn().map_err(|e| Error::new("app_not_found", format!("cannot start {}: {e}", program.display())))?;
    Ok(())
}
