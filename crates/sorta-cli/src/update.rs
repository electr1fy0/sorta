//! Installs the latest release: the app if this command came with it, or else only this program.

use std::io::{IsTerminal, Read, Write};
use std::path::Path;
use std::process::Command;

use serde_json::json;
use sorta_core::{Error, Result};
use sorta_update::{App, Release, Step};

use crate::output::{Output, size};

const MAX_PROGRAM: u64 = 200 << 20;

fn failed(e: impl std::fmt::Display) -> Error {
    Error::new("update_failed", format!("could not update: {e}"))
}

pub fn run(output: &Output) -> Result<()> {
    let program = std::env::current_exe().and_then(|path| path.canonicalize()).map_err(failed)?;
    let app = App::of_command(&program);
    if app.is_none()
        && let Some(reason) = managed_by(&program)
    {
        return Err(Error::new("managed_install", reason));
    }
    let release = sorta_update::latest()?;
    let latest = &release.version;
    // The app may have been updated since this copy of the command was made, or the other way round.
    let current = sorta_update::current();
    let app_is_old = app.as_ref().and_then(App::version).is_some_and(|version| version < *latest);
    if *latest <= current && !app_is_old {
        let value = json!({"updated": false, "version": current.to_string()});
        output.result(value, || format!("sorta {current} is the latest version."));
        return Ok(());
    }
    let mut bar = Bar::new(output, latest.to_string());
    let note = match &app {
        Some(app) => update_with_app(&program, app, &release, &mut bar),
        None => update_alone(&release, &mut bar).map(|()| ""),
    };
    bar.clear();
    let note = note?;
    output.result(json!({"updated": true, "version": latest.to_string()}), || {
        format!("Updated to sorta {latest}.{note}")
    });
    Ok(())
}

/// The line that says how far the update is. Only for a person at a terminal.
struct Bar {
    version: String,
    on: bool,
    shown: String,
}

impl Bar {
    fn new(output: &Output, version: String) -> Self {
        Bar { version, on: !output.json && std::io::stderr().is_terminal(), shown: String::new() }
    }

    fn show(&mut self, step: Step) {
        let line = describe(&self.version, step);
        if self.on && line != self.shown {
            // Spaces cover the end of a longer line before it.
            let width = self.shown.chars().count();
            eprint!("\r{line:<width$}");
            std::io::stderr().flush().ok();
            self.shown = line;
        }
    }

    fn clear(&mut self) {
        if !self.shown.is_empty() {
            eprint!("\r{:width$}\r", "", width = self.shown.chars().count());
            self.shown.clear();
        }
    }
}

fn describe(version: &str, step: Step) -> String {
    match step {
        Step::Downloading { done, total: Some(total) } if total > 0 => {
            let percent = (done.saturating_mul(100) / total).min(100);
            format!("Downloading sorta {version}… {percent}% of {}", size(total))
        }
        Step::Downloading { done, .. } => format!("Downloading sorta {version}… {}", size(done)),
        Step::Installing => format!("Installing sorta {version}…"),
    }
}

fn update_with_app(program: &Path, app: &App, release: &Release, bar: &mut Bar) -> Result<&'static str> {
    let is_copy = !program.starts_with(app.path().canonicalize().map_err(failed)?);
    if cfg!(windows) && !is_copy {
        let why = format!("Windows can't replace a program that runs. In PowerShell, run: {}", sorta_update::INSTALL);
        return Err(Error::new("managed_install", why));
    }
    let was_open = cfg!(windows) && windows_app_is_open();
    sorta_update::update_app(app, release, &mut |step| bar.show(step))?;
    let copied = match app.command() {
        Some(command) if is_copy => self_replace::self_replace(command).map_err(failed),
        _ => Ok(()),
    };
    // The setup closed it. It opens again also when this copy of the command couldn't be replaced.
    if was_open {
        Command::new(app.program()).arg("--background").spawn().map_err(failed)?;
    }
    copied?;
    Ok(if cfg!(windows) { "" } else { " If the app is open, quit it and open it again." })
}

fn windows_app_is_open() -> bool {
    let list = Command::new("tasklist").args(["/NH", "/FI", "IMAGENAME eq sorta-app.exe"]).output();
    list.is_ok_and(|list| String::from_utf8_lossy(&list.stdout).contains("sorta-app.exe"))
}

fn update_alone(release: &Release, bar: &mut Bar) -> Result<()> {
    let name = archive_name(std::env::consts::OS, std::env::consts::ARCH);
    let dir = tempfile::tempdir().map_err(failed)?;
    let archive = dir.path().join(&name);
    release.download(&name, &archive, &mut |step| bar.show(step))?;
    bar.show(Step::Installing);
    let fresh = dir.path().join("sorta-new");
    std::fs::write(&fresh, unpack(&archive)?).map_err(failed)?;
    #[cfg(unix)]
    std::fs::set_permissions(&fresh, std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(failed)?;
    self_replace::self_replace(&fresh).map_err(failed)
}

/// Why something else has to update this copy, if so.
fn managed_by(program: &Path) -> Option<String> {
    let text = program.to_string_lossy();
    let dir = program.parent()?;
    // Windows and AppImage packages keep the command in a folder next to the app.
    let app = if cfg!(windows) { "sorta-app.exe" } else { "sorta-app" };
    let with_app = dir.join(app).is_file() || dir.join("..").join(app).is_file();
    if text.starts_with("/usr/bin/") || text.starts_with("/nix/") {
        Some("your package manager installed this command. Update it there instead".into())
    } else if text.contains(".app/Contents/") || text.contains("/share/sorta-app/") || with_app {
        Some(format!("this command came with the Sorta app. To update both, run: {}", sorta_update::INSTALL))
    } else {
        None
    }
}

/// The names the releases have used since the Go version, so old copies can still update.
fn archive_name(os: &str, arch: &str) -> String {
    let (os, extension) = match os {
        "macos" => ("Darwin", "tar.gz"),
        "windows" => ("Windows", "zip"),
        _ => ("Linux", "tar.gz"),
    };
    let arch = if arch == "aarch64" { "arm64" } else { arch };
    format!("sorta_{os}_{arch}.{extension}")
}

/// Finds the program in a downloaded archive.
fn unpack(path: &Path) -> Result<Vec<u8>> {
    let file = std::fs::File::open(path).map_err(failed)?;
    let mut program = Vec::new();
    if path.extension().is_some_and(|extension| extension == "zip") {
        let mut archive = zip::ZipArchive::new(file).map_err(failed)?;
        let file = archive.by_name("sorta.exe").map_err(failed)?;
        file.take(MAX_PROGRAM).read_to_end(&mut program).map_err(failed)?;
    } else {
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
        for entry in archive.entries().map_err(failed)? {
            let entry = entry.map_err(failed)?;
            if entry.path().is_ok_and(|path| path == Path::new("sorta")) {
                entry.take(MAX_PROGRAM).read_to_end(&mut program).map_err(failed)?;
                break;
            }
        }
    }
    if program.is_empty() { Err(failed("the download has no program in it")) } else { Ok(program) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_says_how_far_it_is() {
        let half = Step::Downloading { done: 6_000_000, total: Some(12_000_000) };
        assert_eq!(describe("1.2.3", half), "Downloading sorta 1.2.3… 50% of 12 MB");
        let unknown = Step::Downloading { done: 6_000_000, total: None };
        assert_eq!(describe("1.2.3", unknown), "Downloading sorta 1.2.3… 6.0 MB");
    }

    #[test]
    fn archives_keep_their_old_names() {
        assert_eq!(archive_name("macos", "aarch64"), "sorta_Darwin_arm64.tar.gz");
        assert_eq!(archive_name("linux", "x86_64"), "sorta_Linux_x86_64.tar.gz");
        assert_eq!(archive_name("windows", "x86_64"), "sorta_Windows_x86_64.zip");
    }

    #[test]
    fn the_program_is_found_in_an_archive() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.tar.gz");
        let file = std::fs::File::create(&path).unwrap();
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(file, flate2::Compression::fast()));
        for (name, text) in [("README.md", "hello"), ("sorta", "program")] {
            let mut header = tar::Header::new_gnu();
            header.set_size(text.len() as u64);
            header.set_cksum();
            builder.append_data(&mut header, name, text.as_bytes()).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap();
        assert_eq!(unpack(&path).unwrap(), b"program");
    }
}
