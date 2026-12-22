//! The picture that Finder or Explorer would show for a file.
//!
//! On a Mac, Quick Look draws it in a process of its own, so a broken file can't harm this one. Windows
//! does the same for most kinds of files, and keeps the pictures it made. Linux has no such service.
//!
//! Reading a file that is only in the cloud downloads it. Callers have to check that first.

#![cfg_attr(not(any(windows, target_os = "macos")), forbid(unsafe_code))]

#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod imp;
#[cfg(windows)]
#[path = "windows.rs"]
mod imp;

/// Rows of red, green, blue and alpha, from the top. Colours aren't multiplied by alpha.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Draws a file so that its longer side has at most `side` pixels. This takes a moment, and at most a few
/// seconds on a Mac. Returns `None` if the system has no picture for it, only an icon.
#[cfg(any(windows, target_os = "macos"))]
pub fn thumbnail(path: &std::path::Path, side: u32) -> Option<Thumbnail> {
    imp::thumbnail(path, side)
}

/// Turns colours that were multiplied by alpha back into plain ones.
#[cfg(any(windows, target_os = "macos"))]
fn unmultiply(rgba: &mut [u8]) {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let [red, green, blue, alpha] = pixel;
        if *alpha > 0 && *alpha < 255 {
            for colour in [red, green, blue] {
                *colour = (u32::from(*colour) * 255 / u32::from(*alpha)).min(255) as u8;
            }
        }
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::*;

    /// 40 x 20 pixels, all orange.
    const ORANGE: &[u8] = include_bytes!("orange.png");

    #[test]
    fn a_picture_is_drawn_and_a_broken_one_is_not() {
        let dir = std::env::temp_dir().join(format!("sorta-thumbnail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, data: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, data).unwrap();
            path
        };
        let picture = thumbnail(&file("orange é.png", ORANGE), 32).expect("a picture");
        assert_eq!(picture.rgba.len(), (picture.width * picture.height * 4) as usize);
        assert!(picture.width <= 64 && picture.width > picture.height, "{} x {}", picture.width, picture.height);
        let middle = ((picture.height / 2 * picture.width + picture.width / 2) * 4) as usize;
        let [red, green, blue, alpha] = picture.rgba[middle..middle + 4] else { unreachable!() };
        assert!(red > 200 && (80..180).contains(&green) && blue < 80 && alpha == 255, "{red} {green} {blue} {alpha}");

        assert_eq!(thumbnail(&file("broken.png", b"not a picture"), 32), None);
        assert_eq!(thumbnail(&file("cut off.png", &ORANGE[..40]), 32), None);
        assert_eq!(thumbnail(&dir.join("gone.png"), 32), None);
        std::fs::remove_dir_all(&dir).ok();
    }
}
