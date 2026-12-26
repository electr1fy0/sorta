//! Running a rule's command on one file.

use crate::t;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Runs `command` in the file's folder and waits for it. The file is in `SORTA_FILE`, and on a Mac and Linux
/// also in `$1`. Its name is never put into the command itself, so a name can't run anything.
///
/// The error says what the command last wrote, to show to people.
pub fn run_command(command: &str, file: &Path, limit: Duration) -> Result<(), String> {
    let failed = |e: io::Error| t!("the command didn't run: {error}", error = e);
    // A file and not a pipe, which a program that stays behind would keep open.
    let log = std::env::temp_dir().join(format!("sorta-{}.log", uuid::Uuid::new_v4()));
    let mut options = File::options();
    // It can say things about the files that others on this computer shouldn't see.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let errors = options.read(true).write(true).create_new(true).open(&log).map_err(failed)?;
    let result = (|| {
        let mut shell = shell(command, file);
        shell.env("SORTA_FILE", file).stdin(Stdio::null()).stdout(Stdio::null());
        shell.stderr(errors.try_clone().map_err(failed)?);
        if let Some(folder) = file.parent() {
            shell.current_dir(folder);
        }
        wait(shell.spawn().map_err(failed)?, limit, &errors)
    })();
    let _ = std::fs::remove_file(&log);
    result
}

fn wait(mut child: Child, limit: Duration, errors: &File) -> Result<(), String> {
    let started = Instant::now();
    let mut pause = Duration::from_millis(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                let code =
                    status.code().map_or_else(|| t!("stopped").to_owned(), |code| t!("exit {code}", code = code));
                return Err(match last_line(errors) {
                    Some(line) => t!("the command failed ({code}): {line}", code = code, line = line),
                    None => t!("the command failed ({code})", code = code),
                });
            }
            Ok(None) if started.elapsed() < limit => {
                std::thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_millis(200));
            }
            Ok(None) => {
                stop(&mut child);
                return Err(t!("the command was stopped after {n} seconds", n = limit.as_secs()));
            }
            Err(e) => return Err(t!("the command didn't run: {error}", error = e)),
        }
    }
}

fn last_line(mut errors: &File) -> Option<String> {
    let mut end = Vec::new();
    let length = errors.seek(SeekFrom::End(0)).ok()?;
    errors.seek(SeekFrom::Start(length.saturating_sub(2000))).ok()?;
    errors.read_to_end(&mut end).ok()?;
    let text = String::from_utf8_lossy(&end);
    let line = text.lines().rev().map(str::trim).find(|line| !line.is_empty())?;
    Some(line.chars().take(200).collect())
}

#[cfg(unix)]
fn shell(command: &str, file: &Path) -> Command {
    use std::os::unix::process::CommandExt;

    let mut shell = Command::new("/bin/sh");
    shell.arg("-c").arg(command).arg("sorta").arg(file).process_group(0);
    // An app that was opened from the Dock doesn't know where Homebrew and the like put programs.
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    let mut folders: Vec<_> = std::env::split_paths(&path).collect();
    for folder in ["/opt/homebrew/bin", "/usr/local/bin"] {
        if !folders.iter().any(|known| known == Path::new(folder)) {
            folders.push(folder.into());
        }
    }
    if let Ok(path) = std::env::join_paths(folders) {
        shell.env("PATH", path);
    }
    shell
}

/// The command can have started other programs, which have to stop with it.
#[cfg(unix)]
fn stop(child: &mut Child) {
    if let Some(group) = rustix::process::Pid::from_raw(child.id().cast_signed()) {
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    let _ = child.wait();
}

#[cfg(windows)]
fn shell(command: &str, _: &Path) -> Command {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // PowerShell, because cmd reads a variable's value as part of the command.
    let mut shell = Command::new("powershell");
    shell.args(["-NoProfile", "-NonInteractive", "-Command", command]).creation_flags(CREATE_NO_WINDOW);
    shell
}

#[cfg(windows)]
fn stop(child: &mut Child) {
    let mut tree = Command::new("taskkill");
    tree.args(["/T", "/F", "/PID", &child.id().to_string()]);
    let _ = tree.stdout(Stdio::null()).stderr(Stdio::null()).status();
    let _ = child.wait();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    #[test]
    fn a_name_cannot_run_anything() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a'; touch hacked; '$(touch hacked2).txt");
        std::fs::write(&file, "x").unwrap();
        run_command(r#"cp "$1" one && cp "$SORTA_FILE" two"#, &file, LONG).unwrap();
        assert!(folder.path().join("one").exists() && folder.path().join("two").exists());
        assert!(!folder.path().join("hacked").exists() && !folder.path().join("hacked2").exists());
    }

    #[test]
    fn what_a_command_says_is_only_for_its_owner() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a");
        let command = r#"ls -l "${TMPDIR:-/tmp}"/sorta-*.log | cut -c1-10 > mode"#;
        run_command(command, &file, LONG).unwrap();
        let modes = std::fs::read_to_string(folder.path().join("mode")).unwrap();
        assert!(modes.lines().any(|mode| mode == "-rw-------"), "{modes}");
    }

    #[test]
    fn failures_say_why_and_slow_commands_stop() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a");
        let error = run_command("echo no good >&2; exit 3", &file, LONG).unwrap_err();
        assert_eq!(error, "the command failed (exit 3): no good");
        let started = Instant::now();
        let error = run_command("sleep 30 & sleep 30", &file, Duration::from_millis(200)).unwrap_err();
        assert!(error.contains("stopped"), "{error}");
        assert!(started.elapsed() < LONG);
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(60);

    #[test]
    fn a_name_cannot_run_anything_and_failures_are_told() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a'; ni hacked; $(ni hacked2) & echo.txt");
        std::fs::write(&file, "x").unwrap();
        run_command("Copy-Item -LiteralPath $env:SORTA_FILE one", &file, LONG).unwrap();
        assert!(folder.path().join("one").exists());
        assert!(!folder.path().join("hacked").exists() && !folder.path().join("hacked2").exists());
        let error = run_command("exit 3", &file, LONG).unwrap_err();
        assert!(error.contains("exit 3"), "{error}");
        let error = run_command("Start-Sleep 30", &file, Duration::from_millis(500)).unwrap_err();
        assert!(error.contains("stopped"), "{error}");
    }
}
