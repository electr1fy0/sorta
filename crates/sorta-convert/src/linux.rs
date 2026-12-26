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
    let said = String::from_utf8_lossy(&done.stderr);
    Err(said.lines().next().unwrap_or("it couldn't be read").to_owned())
}
