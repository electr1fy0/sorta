//! Text in pictures and scanned pages, read on this computer. Nothing is sent anywhere.
//!
//! A Mac reads with Vision and Windows with its own text recognition. Linux has none, so there Sorta
//! asks Tesseract, if someone installed it.

#![cfg_attr(not(any(windows, target_os = "macos")), forbid(unsafe_code))]

use std::path::Path;

#[cfg(target_os = "macos")]
mod other;

#[cfg_attr(target_os = "macos", path = "mac.rs")]
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(not(any(windows, target_os = "macos")), path = "other.rs")]
mod system;

/// The text in a picture. `None` if it can't be read here.
pub fn picture(path: &Path) -> Option<String> {
    system::picture(path)
}

/// The text on the first `pages` of a PDF, read from how they look. For scans.
pub fn pages(path: &Path, pages: u32) -> Option<String> {
    system::pages(path, pages)
}

/// What someone has to do before pictures can be read here, if anything.
pub fn missing() -> Option<&'static str> {
    system::missing()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without Tesseract, a Linux computer has nothing to test.
    #[test]
    fn pictures_and_scans_are_read() {
        if let Some(missing) = missing() {
            assert_eq!(std::env::consts::OS, "linux", "{missing}");
            return;
        }
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata");
        for name in ["scan.png", "scan.pdf"] {
            if name.ends_with(".pdf") && !pdftoppm() {
                continue;
            }
            let start = std::time::Instant::now();
            let path = data.join(name);
            let read = if name.ends_with(".pdf") { pages(&path, 3) } else { picture(&path) };
            eprintln!("{name} took {:?}", start.elapsed());
            let text = read.unwrap_or_else(|| panic!("failed to read {name}")).to_lowercase();
            for word in ["acme", "invoice", "204157", "march"] {
                assert!(text.contains(word), "{name}: {word} isn't in {text:?}");
            }
        }
    }

    /// Linux draws the pages of a PDF with another program.
    fn pdftoppm() -> bool {
        !cfg!(target_os = "linux") || std::process::Command::new("pdftoppm").arg("-v").output().is_ok()
    }
}
