//! Linux reads no HEIC itself, so Sorta asks libheif's own tool or ImageMagick.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::Format;

/// The tools that can, best first, and what asks each one whether it is there.
const TOOLS: [(&str, &str); 4] =
    [("heif-dec", "--version"), ("heif-convert", "--version"), ("magick", "-version"), ("convert", "-version")];

fn tool() -> Option<&'static str> {
    TOOLS.iter().find_map(|(tool, ask)| {
        let found = Command::new(tool).arg(ask).stdout(Stdio::null()).stderr(Stdio::null()).status();
        found.is_ok().then_some(*tool)
    })
}

pub fn missing() -> Option<&'static str> {
    tool().is_none().then_some("To convert HEIC pictures, install libheif (libheif-examples) or ImageMagick")
}

pub fn convert(from: &Path, to: &Path, format: Format) -> Result<(), String> {
    let tool = tool().ok_or_else(|| missing().unwrap_or_default().to_owned())?;
    let mut run = Command::new(tool);
    if format == Format::Jpg {
        match tool {
            "heif-dec" | "heif-convert" => run.args(["-q", "90"]),
            _ => &mut run,
        };
    }
    run.arg(from);
    if tool.ends_with("convert") && tool != "heif-convert" || tool == "magick" {
        run.args(["-auto-orient", "-quality", "90"]);
    }
    let done = run.arg(to).output().map_err(|e| e.to_string())?;
    if done.status.success() && to.metadata().is_ok_and(|file| file.len() > 0) {
        return Ok(());
    }
    remove_numbered(to);
    let said = String::from_utf8_lossy(&done.stderr);
    Err(said.lines().next().unwrap_or("it couldn't be read").to_owned())
}

/// A file with several pictures comes out as `name-1.jpg`, `name-2.jpg` and so on, or from 0, and not as `to`. Those
/// go again. `to` is a name that only Sorta uses, so they are what the tool just wrote.
fn remove_numbered(to: &Path) {
    let (Some(stem), Some(ending)) = (to.file_stem(), to.extension()) else { return };
    for number in 0.. {
        let mut name = stem.to_owned();
        name.push(format!("-{number}."));
        name.push(ending);
        if std::fs::remove_file(to.with_file_name(name)).is_err() && number > 0 {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without libheif's tools there is nothing to test.
    #[test]
    fn a_file_with_two_pictures_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let picture = dir.path().join("one.png");
        image::RgbImage::new(64, 64).save(&picture).unwrap();
        let both = dir.path().join("two.heic");
        let made = Command::new("heif-enc").arg(&picture).arg(&picture).arg("-o").arg(&both).output();
        if !made.is_ok_and(|made| made.status.success()) || missing().is_some() {
            return;
        }
        assert!(convert(&both, &dir.path().join("out.jpg"), Format::Jpg).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2, "only the two that were there");
    }
}
