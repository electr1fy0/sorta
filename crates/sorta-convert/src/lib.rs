//! Pictures saved as JPEG or PNG. Nothing is sent anywhere.
//!
//! A Mac does it with `sips`. Elsewhere Sorta reads the pictures itself, except HEIC: Windows reads that with its
//! own codecs, and Linux asks libheif or ImageMagick, if someone installed one.
//!
//! The date a photo was taken, its camera and its place stay with it.

#![cfg_attr(not(windows), forbid(unsafe_code))]

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

mod heif;
#[cfg_attr(target_os = "macos", path = "mac.rs")]
#[cfg_attr(not(target_os = "macos"), path = "other.rs")]
mod system;

/// What a picture can be turned into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Jpg,
    Png,
}

impl Format {
    pub const ALL: [Format; 2] = [Format::Jpg, Format::Png];

    /// The ending of its files, without the dot.
    pub fn ending(self) -> &'static str {
        match self {
            Format::Jpg => "jpg",
            Format::Png => "png",
        }
    }

    /// What it is called.
    pub fn name(self) -> &'static str {
        match self {
            Format::Jpg => "JPG",
            Format::Png => "PNG",
        }
    }

    /// The format that someone means by `text`, such as `JPEG` or `.png`.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().trim_start_matches('.').to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => Some(Format::Jpg),
            "png" => Some(Format::Png),
            _ => None,
        }
    }
}

/// The kind of picture that a name says it is, if Sorta can read that kind.
fn kind(name: &str) -> Option<&'static str> {
    let ending = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    Some(match ending.as_str() {
        "heic" | "heif" => "heic",
        "jpg" | "jpeg" => "jpg",
        "png" => "png",
        "tif" | "tiff" => "tiff",
        "bmp" => "bmp",
        "webp" => "webp",
        _ => return None,
    })
}

/// Whether a file of this name would be turned into `format`. A picture that is one already isn't, and neither is
/// a file that isn't a picture Sorta reads. GIFs are left out, because most of them move.
pub fn applies(name: &str, format: Format) -> bool {
    kind(name).is_some_and(|kind| kind != format.ending())
}

/// Whether the picture has more than one frame or page, which a JPEG or a single PNG would lose.
pub fn has_frames(path: &Path) -> bool {
    let read = || -> std::io::Result<bool> {
        let mut file = File::open(path)?;
        let mut start = [0; 32];
        let mut read = 0;
        while read < start.len() {
            match file.read(&mut start[read..])? {
                0 => break,
                n => read += n,
            }
        }
        // By what is in it, as it is read that way whatever its name says.
        match &start[..4] {
            // An animation says so before its first picture.
            b"\x89PNG" => png_moves(&mut file),
            b"RIFF" => Ok(&start[8..16] == b"WEBPVP8X" && start[20] & 2 != 0),
            b"II*\0" | b"MM\0*" => tiff_pages(&mut file, &start, false),
            b"II+\0" | b"MM\0+" => tiff_pages(&mut file, &start, true),
            _ => Ok(false),
        }
    };
    read().unwrap_or(false)
}

fn png_moves(file: &mut File) -> std::io::Result<bool> {
    file.seek(SeekFrom::Start(8))?;
    let mut head = [0; 8];
    for _ in 0..1000 {
        file.read_exact(&mut head)?;
        match &head[4..] {
            b"acTL" => return Ok(true),
            b"IDAT" => break,
            _ => {}
        }
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        file.seek(SeekFrom::Current(i64::from(length) + 4))?;
    }
    Ok(false)
}

/// Whether there is a second full-size page. Small previews of the first one don't count. A BigTIFF is the same
/// with larger numbers.
fn tiff_pages(file: &mut File, start: &[u8], big: bool) -> std::io::Result<bool> {
    let little = &start[..2] == b"II";
    let number = |bytes: &[u8]| {
        let add = |number: u64, byte: &u8| number << 8 | u64::from(*byte);
        if little { bytes.iter().rev().fold(0, add) } else { bytes.iter().fold(0, add) }
    };
    // How many bytes say how many entries there are, an entry has, and say where the next page is.
    let (count_size, entry_size, offset_size) = if big { (8, 20, 8) } else { (2, 12, 4) };
    let first = if big { 8 } else { 4 };
    let mut next = number(&start[first..first + offset_size]);
    let mut pages = 0;
    for _ in 0..100 {
        if next == 0 {
            break;
        }
        file.seek(SeekFrom::Start(next))?;
        let mut count = [0; 8];
        file.read_exact(&mut count[..count_size])?;
        // No page has this many entries, so it is broken.
        let count = number(&count[..count_size]).min(u64::from(u16::MAX)) as usize;
        let mut entries = vec![0; count * entry_size + offset_size];
        file.read_exact(&mut entries)?;
        let (entries, after) = entries.split_at(entries.len() - offset_size);
        // Tag 254 has its first bit set for a smaller copy of another page. Its value is the last thing in the entry.
        let preview = entries.chunks_exact(entry_size).any(|entry| {
            let value = entry_size - offset_size;
            number(&entry[..2]) == 254 && number(&entry[value..value + 4]) & 1 != 0
        });
        pages += u32::from(!preview);
        next = number(after);
    }
    Ok(pages > 1)
}

/// What someone has to do before `name` can be turned into a picture of another kind here, if anything.
pub fn missing(name: &str) -> Option<&'static str> {
    system::missing(kind(name)? == "heic")
}

/// Writes the picture at `from` to `to` as `format`. `to` must end in the format's ending, and whatever is there
/// is replaced. What is see-through turns white in a JPEG. On failure, the reason comes from the system.
pub fn convert(from: &Path, to: &Path, format: Format) -> Result<(), String> {
    system::convert(from, to, format)
}

#[cfg(test)]
mod tests;
