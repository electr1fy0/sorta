//! `sips` comes with every Mac and reads every kind of picture that a Mac does. It keeps a photo's details.

use std::path::Path;
use std::process::Command;

use crate::Format;

pub fn missing(_heic: bool) -> Option<&'static str> {
    None
}

pub fn convert(from: &Path, to: &Path, format: Format) -> Result<(), String> {
    let mut sips = Command::new("/usr/bin/sips");
    match format {
        Format::Jpg => sips.args(["-s", "format", "jpeg", "-s", "formatOptions", "90"]),
        Format::Png => sips.args(["-s", "format", "png"]),
    };
    let done = sips.arg(from).arg("--out").arg(to).output().map_err(|e| e.to_string())?;
    // It can end well after it failed, so the file is what counts.
    if done.status.success() && to.metadata().is_ok_and(|file| file.len() > 0) {
        return Ok(());
    }
    let said = [done.stderr, done.stdout].concat();
    Err(String::from_utf8_lossy(&said).lines().next().unwrap_or("sips failed").to_owned())
}
