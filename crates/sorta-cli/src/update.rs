//! Replaces this program with the latest release from GitHub.

use std::io::{Cursor, Read};
use std::path::Path;

use semver::Version;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sorta_core::{Error, Result};

use crate::output::Output;

const LATEST: &str = "https://api.github.com/repos/electr1fy0/sorta/releases/latest";
const UPDATE_APP: &str = if cfg!(windows) {
    "this command came with the Sorta app. To update both, run in PowerShell: irm https://raw.githubusercontent.com/electr1fy0/sorta/main/install.ps1 | iex"
} else {
    "this command came with the Sorta app. To update both, run: curl -fsSL https://raw.githubusercontent.com/electr1fy0/sorta/main/install.sh | sh"
};
const MAX_DOWNLOAD: u64 = 200 << 20;

fn failed(e: impl std::fmt::Display) -> Error {
    Error::new("update_failed", format!("could not update: {e}"))
}

pub fn run(output: &Output) -> Result<()> {
    let program = std::env::current_exe().and_then(|path| path.canonicalize()).map_err(failed)?;
    if let Some(reason) = managed_by(&program) {
        return Err(Error::new("managed_install", reason));
    }
    let release: Value = serde_json::from_slice(&download(LATEST)?).map_err(failed)?;
    let tag = release["tag_name"].as_str().unwrap_or_default();
    let latest = Version::parse(tag.trim_start_matches('v')).map_err(failed)?;
    let current = Version::parse(env!("CARGO_PKG_VERSION")).map_err(failed)?;
    if latest <= current {
        let value = json!({"updated": false, "version": current.to_string()});
        output.result(value, || format!("sorta {current} is the latest version."));
        return Ok(());
    }

    let archive = archive_name(std::env::consts::OS, std::env::consts::ARCH);
    let asset = |name: &str| {
        let assets = release["assets"].as_array().into_iter().flatten();
        let url = assets.clone().find(|asset| asset["name"] == name)?["browser_download_url"].as_str()?;
        Some(url.to_owned())
    };
    let missing = |name: &str| failed(format!("version {latest} has no {name}"));
    let sums = format!("sorta_{latest}_checksums.txt");
    let sums = String::from_utf8(download(&asset(&sums).ok_or_else(|| missing(&sums))?)?).map_err(failed)?;
    let data = download(&asset(&archive).ok_or_else(|| missing(&archive))?)?;
    verify(&sums, &archive, &data)?;

    let program_dir = program.parent().ok_or_else(|| failed("this program has no folder"))?;
    let fresh = program_dir.join(format!(".sorta-update-{}", std::process::id()));
    let result = std::fs::write(&fresh, unpack(&archive, &data)?).and_then(|()| {
        #[cfg(unix)]
        std::fs::set_permissions(&fresh, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
        self_replace::self_replace(&fresh)
    });
    let _ = std::fs::remove_file(&fresh);
    result.map_err(failed)?;
    output.result(json!({"updated": true, "version": latest.to_string()}), || format!("Updated to sorta {latest}."));
    Ok(())
}

/// Why something else has to update this copy, if so.
fn managed_by(program: &Path) -> Option<&'static str> {
    let text = program.to_string_lossy();
    let dir = program.parent()?;
    // Windows and AppImage packages keep the command in a folder next to the app.
    let app = if cfg!(windows) { "sorta-app.exe" } else { "sorta-app" };
    let with_app = dir.join(app).is_file() || dir.join("..").join(app).is_file();
    if text.contains(".app/Contents/") || text.contains("/share/sorta-app/") || with_app {
        Some(UPDATE_APP)
    } else if text.starts_with("/usr/bin/") || text.starts_with("/nix/") {
        Some("your package manager installed this command. Update it there instead")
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

fn download(url: &str) -> Result<Vec<u8>> {
    let mut response = ureq::get(url).header("User-Agent", "sorta").call().map_err(failed)?;
    response.body_mut().with_config().limit(MAX_DOWNLOAD).read_to_vec().map_err(failed)
}

fn verify(sums: &str, name: &str, data: &[u8]) -> Result<()> {
    let line = sums.lines().find_map(|line| line.split_once("  ").filter(|(_, file)| *file == name));
    let (expected, _) = line.ok_or_else(|| failed(format!("no checksum for {name}")))?;
    let actual: String = Sha256::digest(data).iter().map(|byte| format!("{byte:02x}")).collect();
    if actual == expected { Ok(()) } else { Err(failed("the download is damaged")) }
}

/// Finds the program in a downloaded archive.
fn unpack(name: &str, data: &[u8]) -> Result<Vec<u8>> {
    let mut program = Vec::new();
    if name.ends_with(".zip") {
        let mut archive = zip::ZipArchive::new(Cursor::new(data)).map_err(failed)?;
        let file = archive.by_name("sorta.exe").map_err(failed)?;
        file.take(MAX_DOWNLOAD).read_to_end(&mut program).map_err(failed)?;
    } else {
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(data));
        for entry in archive.entries().map_err(failed)? {
            let entry = entry.map_err(failed)?;
            if entry.path().is_ok_and(|path| path == Path::new("sorta")) {
                entry.take(MAX_DOWNLOAD).read_to_end(&mut program).map_err(failed)?;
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
    fn archives_keep_their_old_names() {
        assert_eq!(archive_name("macos", "aarch64"), "sorta_Darwin_arm64.tar.gz");
        assert_eq!(archive_name("linux", "x86_64"), "sorta_Linux_x86_64.tar.gz");
        assert_eq!(archive_name("windows", "x86_64"), "sorta_Windows_x86_64.zip");
    }

    #[test]
    fn a_download_is_checked_and_unpacked() {
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        for (name, text) in [("README.md", "hello"), ("sorta", "program")] {
            let mut header = tar::Header::new_gnu();
            header.set_size(text.len() as u64);
            header.set_cksum();
            builder.append_data(&mut header, name, text.as_bytes()).unwrap();
        }
        let data = builder.into_inner().unwrap().finish().unwrap();
        assert_eq!(unpack("a.tar.gz", &data).unwrap(), b"program");
        let sum: String = Sha256::digest(&data).iter().map(|byte| format!("{byte:02x}")).collect();
        let sums = format!("{}  other\n{sum}  a.tar.gz\n", "0".repeat(64));
        assert!(verify(&sums, "a.tar.gz", &data).is_ok());
        assert!(verify(&sums, "other", &data).is_err());
        assert!(verify(&sums, "missing", &data).is_err());
    }
}
