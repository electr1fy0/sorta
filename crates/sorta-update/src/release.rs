//! The releases on GitHub.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use semver::Version;
use sha2::{Digest, Sha256};
use sorta_core::Result;
use ureq::ResponseExt;
use ureq::http::Response;

use crate::failed;

/// Set when building to try updates out. A program that people get always asks GitHub.
const RELEASES: &str = match option_env!("SORTA_RELEASES") {
    Some(url) => url,
    None => "https://github.com/electr1fy0/sorta/releases",
};
const MAX_DOWNLOAD: u64 = 300 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
}

/// How far an update is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// In bytes. `total` is `None` if the server didn't say.
    Downloading { done: u64, total: Option<u64> },
    /// Everything after the download, which can't tell how far it is.
    Installing,
}

fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        // Also after a redirect, so nobody on the way can change the download or its checksum.
        .https_only(RELEASES.starts_with("https://"))
        .user_agent("sorta")
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_recv_body(Some(Duration::from_secs(30 * 60)));
    config.build().into()
}

/// Asks for the latest release. GitHub answers with a redirect to its page.
pub fn latest() -> Result<Release> {
    let response = agent().head(format!("{RELEASES}/latest")).call().map_err(failed)?;
    let page = response.get_uri().path().to_owned();
    let version = page.rsplit_once("/tag/v").and_then(|(_, version)| Version::parse(version).ok());
    Ok(Release { version: version.ok_or_else(|| failed("there is no latest version"))? })
}

impl Release {
    fn get(&self, file: &str) -> Result<Response<ureq::Body>> {
        agent().get(format!("{RELEASES}/download/v{}/{file}", self.version)).call().map_err(failed)
    }

    /// Downloads a file of this release and compares it with the checksum in the release.
    pub fn download(&self, file: &str, to: &Path, progress: &mut dyn FnMut(Step)) -> Result<()> {
        let sums = self.get(&format!("sorta_{}_checksums.txt", self.version))?;
        let sums = sums.into_body().read_to_string().map_err(failed)?;
        let expected = checksum(&sums, file).ok_or_else(|| failed(format!("no checksum for {file}")))?;
        let body = self.get(file)?.into_body();
        let total = body.content_length();
        progress(Step::Downloading { done: 0, total });
        let body = body.into_with_config().limit(MAX_DOWNLOAD).reader();
        let result = write(body, to, |done| progress(Step::Downloading { done, total }))
            .and_then(|actual| if actual == expected { Ok(()) } else { Err(failed("the download is damaged")) });
        if result.is_err() {
            std::fs::remove_file(to).ok();
        }
        result
    }
}

fn checksum<'a>(sums: &'a str, file: &str) -> Option<&'a str> {
    let mut lines = sums.lines().filter_map(|line| line.split_once("  "));
    lines.find(|(_, name)| *name == file).map(|(sum, _)| sum)
}

/// Writes the file and returns its checksum.
fn write(mut from: impl Read, to: &Path, mut written: impl FnMut(u64)) -> Result<String> {
    let mut file = File::create(to).map_err(failed)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    let mut done = 0;
    loop {
        let count = from.read(&mut buffer).map_err(failed)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
        file.write_all(&buffer[..count]).map_err(failed)?;
        done += count as u64;
        written(done);
    }
    file.sync_all().map_err(failed)?;
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checksum_belongs_to_one_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut done = 0;
        let sum = write(&b"program"[..], &dir.path().join("file"), |bytes| done = bytes).unwrap();
        assert_eq!(done, 7);
        let sums = format!("{}  not-app.dmg\n{sum}  app.dmg\n", "0".repeat(64));
        assert_eq!(checksum(&sums, "app.dmg"), Some(sum.as_str()));
        assert_ne!(checksum(&sums, "not-app.dmg"), Some(sum.as_str()));
        assert_eq!(checksum(&sums, "missing"), None);
    }
}
