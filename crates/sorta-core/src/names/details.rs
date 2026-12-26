//! What a file says about itself: when and where a photo was taken, who sings, what a PDF is called.
//!
//! Files come from anywhere, so a broken one must only mean that there are no details.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use lofty::config::ParseOptions;
use lofty::file::TaggedFileExt;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey};
use nom_exif::{ExifTag, GPSInfo, TrackInfoTag};

use super::Pattern;
use super::places::{Place, nearest};
use crate::conditions::squash;
use crate::document;
use crate::scan::FoundFile;
use crate::sorta::Job;
use crate::{Error, Result};

/// PDFs are read whole, and larger ones are seldom worth the wait.
const MAX_PDF_BYTES: u64 = 100_000_000;

/// Files that are named in a similar way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileType {
    /// Also videos, because phones keep them together.
    Photos,
    Music,
    Documents,
}

const PHOTOS: [&str; 18] = [
    "jpg", "jpeg", "heic", "heif", "avif", "png", "webp", "tif", "tiff", "dng", "cr2", "cr3", "nef", "arw", "raf",
    "gif", "bmp", "svg",
];
const VIDEOS: [&str; 6] = ["mov", "mp4", "m4v", "3gp", "mkv", "webm"];
const MUSIC: [&str; 11] = ["mp3", "m4a", "m4b", "flac", "ogg", "opus", "wav", "aac", "aif", "aiff", "wv"];
const DOCUMENTS: [&str; 18] = [
    "pdf", "doc", "docx", "odt", "rtf", "txt", "md", "pages", "epub", "xls", "xlsx", "ods", "csv", "numbers", "ppt",
    "pptx", "odp", "key",
];

fn ending(name: &str) -> String {
    name.rsplit_once('.').map(|(_, ending)| ending.to_lowercase()).unwrap_or_default()
}

impl FileType {
    /// A pattern that suits most of these files.
    pub fn pattern(self) -> Pattern {
        let text = match self {
            FileType::Photos => "{date} {place|name}",
            FileType::Music => "{artist} - {title}",
            FileType::Documents => "{date} {title|name}",
        };
        Pattern::parse(text).expect("a valid pattern")
    }

    pub fn includes(self, name: &str) -> bool {
        let ending = ending(name);
        let ending = ending.as_str();
        match self {
            FileType::Photos => PHOTOS.contains(&ending) || VIDEOS.contains(&ending),
            FileType::Music => MUSIC.contains(&ending),
            FileType::Documents => DOCUMENTS.contains(&ending),
        }
    }
}

impl FromStr for FileType {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        match text.trim().to_lowercase().as_str() {
            "photos" => Ok(FileType::Photos),
            "music" => Ok(FileType::Music),
            "documents" => Ok(FileType::Documents),
            _ => Err(Error::new("invalid_request", format!("unknown type {text:?}: use photos, music or documents"))),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Details {
    /// When the camera says a photo or video was taken, by the clock there.
    pub taken: Option<DateTime>,
    /// When a PDF was made.
    pub created: Option<DateTime>,
    pub place: Option<Place>,
    pub camera: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub title: Option<String>,
    pub track: Option<u32>,
    /// When a song came out.
    pub year: Option<i16>,
    pub author: Option<String>,
}

/// The words inside a file.
#[derive(Debug, Default)]
pub(crate) struct Text {
    /// With its lines, to take values from.
    pub written: String,
    /// To look for words in, as [`squash`] leaves it.
    pub squashed: String,
    pub failed: bool,
}

/// What was read before, so a preview can follow every key someone types.
#[derive(Debug, Default)]
pub(crate) struct Cache {
    details: Mutex<HashMap<Key, Arc<Details>>>,
    texts: Mutex<HashMap<Key, Arc<OnceLock<Arc<Text>>>>>,
}

type Key = (u64, u64, u64, i64);

fn key(file: &FoundFile) -> Key {
    let f = &file.fingerprint;
    (f.device, f.inode, f.size, f.mod_time)
}

fn lock<T>(known: &Mutex<T>) -> MutexGuard<'_, T> {
    known.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Cache {
    /// The details of each file, in the same order.
    pub fn read(&self, files: &[&FoundFile], job: &Job) -> Result<Vec<Arc<Details>>> {
        let new: Vec<&FoundFile> = {
            let known = lock(&self.details);
            files.iter().filter(|file| !known.contains_key(&key(file))).copied().collect()
        };
        job.each("details", &new, |file| {
            let details = Arc::new(read(&file.path, file.fingerprint.size));
            lock(&self.details).insert(key(file), details);
        })?;
        let known = lock(&self.details);
        Ok(files.iter().map(|file| known.get(&key(file)).cloned().unwrap_or_default()).collect())
    }

    /// The text near the start of a file. Empty if it has none, or it can't be read. Whoever asks while it
    /// is being read waits for it, so a preview that replaces another one doesn't read the file twice.
    pub fn text(&self, file: &FoundFile) -> Arc<Text> {
        let slot = lock(&self.texts).entry(key(file)).or_default().clone();
        let text = slot
            .get_or_init(|| {
                let read = || document::text_of(&file.path, &ending(&file.rel), file.fingerprint.size);
                let result = catch_unwind(AssertUnwindSafe(read)).ok().flatten();
                let failed = result.is_none();
                let written = result.unwrap_or_default();
                Arc::new(Text { squashed: squash(&written), written, failed })
            })
            .clone();
        if text.failed {
            // A transient OCR failure must not poison future previews.
            let mut texts = lock(&self.texts);
            if texts.get(&key(file)).is_some_and(|entry| Arc::ptr_eq(entry, &slot)) {
                texts.remove(&key(file));
            }
        }
        text
    }

    /// The text of a file if it was read before. Never waits.
    pub fn known_text(&self, file: &FoundFile) -> Option<Arc<Text>> {
        lock(&self.texts).get(&key(file)).and_then(|slot| slot.get().cloned())
    }
}

fn read(path: &Path, size: u64) -> Details {
    let ending = ending(&path.to_string_lossy());
    let ending = ending.as_str();
    let found = catch_unwind(AssertUnwindSafe(|| {
        if PHOTOS.contains(&ending) {
            photo(path)
        } else if VIDEOS.contains(&ending) {
            video(path)
        } else if MUSIC.contains(&ending) {
            song(path)
        } else if ending == "pdf" && size <= MAX_PDF_BYTES {
            pdf(path)
        } else {
            None
        }
    }));
    found.ok().flatten().unwrap_or_default()
}

/// Text from inside a file, made fit for a file name on any system.
pub(super) fn tidy(text: &str) -> Option<String> {
    let text = text.replace(": ", " - ");
    let safe = text.chars().filter(|c| !"<>\"?*".contains(*c)).map(|c| match c {
        '/' | '\\' | ':' | '|' => '-',
        c if c.is_control() => ' ',
        c => c,
    });
    let safe: String = safe.collect();
    let short: String = safe.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(100).collect();
    let short = short.trim_matches(|c: char| c == '.' || c.is_whitespace());
    (!short.is_empty()).then(|| short.to_owned())
}

/// Clocks that were never set say 1904, 1970 or 1980.
fn plausible(time: DateTime) -> Option<DateTime> {
    (1990..=2100).contains(&time.year()).then_some(time)
}

fn camera_time(value: Option<&nom_exif::EntryValue>) -> Option<DateTime> {
    let value = value?.as_datetime()?;
    let local = value.into_naive().format("%Y-%m-%dT%H:%M:%S").to_string();
    plausible(local.parse().ok()?)
}

fn place(position: Option<&GPSInfo>) -> Option<Place> {
    let position = position?;
    let place = nearest(position.latitude_decimal()?, position.longitude_decimal()?)?;
    Some(Place {
        town: tidy(&place.town)?,
        region: tidy(&place.region).unwrap_or_default(),
        country: tidy(&place.country).unwrap_or_default(),
    })
}

fn photo(path: &Path) -> Option<Details> {
    let exif = nom_exif::read_exif(path).ok()?;
    let time = |tag| camera_time(exif.get(tag));
    Some(Details {
        taken: time(ExifTag::DateTimeOriginal).or_else(|| time(ExifTag::CreateDate)),
        place: place(exif.gps_info()),
        camera: exif.get(ExifTag::Model).and_then(|model| tidy(model.as_str()?)),
        ..Details::default()
    })
}

fn video(path: &Path) -> Option<Details> {
    let info = nom_exif::read_track(path).ok()?;
    let created = info.get(TrackInfoTag::CreateDate);
    let mut taken = camera_time(created);
    // iPhones write the time and its zone. Others write UTC, which is a different day for some.
    if let Some(utc) = created
        .and_then(|value| value.as_datetime()?.aware())
        .filter(|time| time.offset().local_minus_utc() == 0 && taken.is_some())
    {
        let here = Timestamp::from_second(utc.timestamp()).ok()?.to_zoned(TimeZone::system());
        taken = Some(here.datetime());
    }
    Some(Details {
        taken,
        place: place(info.gps_info()),
        camera: info.get(TrackInfoTag::Model).and_then(|model| tidy(model.as_str()?)),
        ..Details::default()
    })
}

fn song(path: &Path) -> Option<Details> {
    let options = ParseOptions::new().read_properties(false).read_cover_art(false);
    let file = Probe::open(path).ok()?.options(options).guess_file_type().ok()?.read().ok()?;
    let tag = file.primary_tag().or_else(|| file.first_tag())?;
    let artist = tag.artist().or_else(|| tag.get_string(ItemKey::AlbumArtist).map(Into::into));
    Some(Details {
        artist: artist.and_then(|text| tidy(&text)),
        album: tag.album().and_then(|text| tidy(&text)),
        title: tag.title().and_then(|text| tidy(&text)),
        track: tag.track().filter(|track| *track > 0),
        year: tag.date().and_then(|date| i16::try_from(date.year).ok()).filter(|year| *year > 0),
        ..Details::default()
    })
}

fn pdf(path: &Path) -> Option<Details> {
    let info = lopdf::Document::load_metadata(path).ok()?;
    Some(Details {
        title: info.title.as_deref().and_then(pdf_title),
        author: info.author.as_deref().and_then(tidy),
        created: info.creation_date.as_deref().and_then(pdf_time),
        ..Details::default()
    })
}

/// Many programs put the name of the original file in the title, or nothing useful.
fn pdf_title(title: &str) -> Option<String> {
    let title = title.trim();
    let title = title.strip_prefix("Microsoft Word - ").unwrap_or(title);
    let title = title.strip_prefix("Microsoft PowerPoint - ").unwrap_or(title);
    let title = title.rsplit_once('.').filter(|_| DOCUMENTS.contains(&ending(title).as_str())).map_or(title, |t| t.0);
    let useless = ["untitled", "document", "title", "(anonymous)"].contains(&title.to_lowercase().as_str())
        || title.to_lowercase().starts_with("untitled ")
        || !title.chars().any(char::is_alphanumeric);
    if useless { None } else { tidy(title) }
}

/// Reads `D:20261222103045+05'30'`, by the clock where it was made.
fn pdf_time(text: &str) -> Option<DateTime> {
    let digits: String = text.trim().trim_start_matches("D:").chars().take_while(char::is_ascii_digit).collect();
    let part = |from: usize, to: usize| digits.get(from..to).and_then(|part| part.parse::<i8>().ok());
    let time = DateTime::new(
        digits.get(0..4)?.parse().ok()?,
        part(4, 6).unwrap_or(1),
        part(6, 8).unwrap_or(1),
        part(8, 10).unwrap_or(0),
        part(10, 12).unwrap_or(0),
        part(12, 14).unwrap_or(0),
        0,
    );
    let tomorrow = jiff::Zoned::now().datetime().checked_add(1.day()).ok()?;
    plausible(time.ok()?).filter(|time| *time <= tomorrow)
}

#[cfg(test)]
pub(crate) mod samples {
    //! The smallest files that have details in them.

    /// A photo by a phone in Panjim, Goa.
    pub fn photo(taken: &str) -> Vec<u8> {
        let mut tiff = b"II*\0\x08\0\0\0".to_vec();
        let mut extra: Vec<u8> = Vec::new();
        // Where text and fractions go: after three tables with 3, 1 and 4 entries.
        let table = |count: usize| 2 + 12 * count + 4;
        let (exif, gps) = (8 + table(3), 8 + table(3) + table(1));
        let extra_at = gps + table(4);
        let mut entries = |list: &[(u16, u16, Vec<u8>)]| {
            tiff.extend((list.len() as u16).to_le_bytes());
            for (tag, kind, data) in list {
                let size = [0, 1, 1, 2, 4, 8][*kind as usize];
                tiff.extend(tag.to_le_bytes());
                tiff.extend(kind.to_le_bytes());
                tiff.extend(((data.len() / size) as u32).to_le_bytes());
                if data.len() <= 4 {
                    tiff.extend(data.iter().copied().chain([0; 4]).take(4));
                } else {
                    tiff.extend(((extra_at + extra.len()) as u32).to_le_bytes());
                    extra.extend(data);
                }
            }
            tiff.extend([0; 4]);
        };
        let degrees = |parts: [u32; 3]| parts.iter().flat_map(|n| [*n, 1]).flat_map(u32::to_le_bytes).collect();
        entries(&[
            (0x0110, 2, b"Pixel 12\0".to_vec()),
            (0x8769, 4, (exif as u32).to_le_bytes().to_vec()),
            (0x8825, 4, (gps as u32).to_le_bytes().to_vec()),
        ]);
        entries(&[(0x9003, 2, format!("{taken}\0").into_bytes())]);
        entries(&[
            (1, 2, b"N\0".to_vec()),
            (2, 5, degrees([15, 29, 56])),
            (3, 2, b"E\0".to_vec()),
            (4, 5, degrees([73, 49, 40])),
        ]);
        tiff.extend(extra);

        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
        jpeg.extend((tiff.len() as u16 + 8).to_be_bytes());
        jpeg.extend(b"Exif\0\0");
        jpeg.extend(tiff);
        jpeg.extend([0xff, 0xd9]);
        jpeg
    }

    /// A video by an iPhone in Panjim, Goa.
    pub fn video(taken: &str) -> Vec<u8> {
        let atom = |name: &str, body: Vec<u8>| {
            let size = (body.len() as u32 + 8).to_be_bytes();
            [&size, name.as_bytes(), &body].concat()
        };
        let pairs =
            [("creationdate", taken), ("location.ISO6709", "+15.4989+073.8278+005.000/"), ("model", "iPhone 17")];
        let (mut keys, mut values) = (vec![0, 0, 0, 0, 0, 0, 0, pairs.len() as u8], Vec::new());
        for (i, (key, value)) in pairs.iter().enumerate() {
            keys.extend(atom("mdta", format!("com.apple.quicktime.{key}").into_bytes()));
            let data = atom("data", [&[0, 0, 0, 1, 0, 0, 0, 0], value.as_bytes()].concat());
            values.extend((data.len() as u32 + 8).to_be_bytes());
            values.extend((i as u32 + 1).to_be_bytes());
            values.extend(data);
        }
        let handler = [&[0; 8], &b"mdta"[..], &[0; 14]].concat();
        let meta = [atom("hdlr", handler), atom("keys", keys), atom("ilst", values)].concat();
        let mut header = vec![0; 100];
        header[14] = 2;
        let moov = [atom("mvhd", header), atom("meta", meta)].concat();
        [atom("ftyp", b"qt  \0\0\0\0qt  ".to_vec()), atom("moov", moov)].concat()
    }

    pub fn song(artist: &str, title: &str) -> Vec<u8> {
        let mut frames = Vec::new();
        for (id, text) in [("TPE1", artist), ("TIT2", title), ("TRCK", "7/12"), ("TYER", "1999")] {
            frames.extend(id.bytes());
            frames.extend((text.len() as u32 + 1).to_be_bytes());
            frames.extend([0, 0, 0]);
            frames.extend(text.bytes());
        }
        let mut mp3 = b"ID3\x03\0\0".to_vec();
        mp3.extend([0, 0, (frames.len() >> 7) as u8, (frames.len() & 127) as u8]);
        mp3.extend(frames);
        // Two silent frames, so it is recognised as an MP3.
        for _ in 0..2 {
            mp3.extend([0xff, 0xfb, 0x90, 0x00]);
            mp3.extend([0; 413]);
        }
        mp3
    }

    pub fn pdf(title: &str, created: &str) -> Vec<u8> {
        let info = format!("<</Title({title})/CreationDate({created})/Author(Asha Rao)>>");
        pdf_of(&["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[]/Count 0>>", &info], "/Info 3 0 R")
    }

    pub fn pdf_with_text(text: &str) -> String {
        let page = "<</Type/Page/Parent 2 0 R/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>";
        let drawing = format!("BT /F 12 Tf ({text}) Tj ET");
        let drawing = format!("<</Length {}>>stream\n{drawing}\nendstream", drawing.len());
        let font = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>";
        let pages = "<</Type/Pages/Kids[3 0 R]/Count 1/MediaBox[0 0 200 200]>>";
        let pdf = pdf_of(&["<</Type/Catalog/Pages 2 0 R>>", pages, page, &drawing, font], "");
        String::from_utf8(pdf).unwrap()
    }

    fn pdf_of(objects: &[&str], trailer: &str) -> Vec<u8> {
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, object) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
        }
        let (start, size) = (pdf.len(), objects.len() + 1);
        pdf.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
        for offset in offsets {
            pdf.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        pdf.extend(format!("trailer\n<</Size {size}/Root 1 0 R{trailer}>>\nstartxref\n{start}\n%%EOF\n").bytes());
        pdf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_as(name: &str, data: &[u8]) -> Details {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        read(&path, data.len() as u64)
    }

    #[test]
    fn a_photo_knows_when_and_where() {
        let photo = read_as("a.JPG", &samples::photo("2026:12:22 23:14:05"));
        assert_eq!(photo.taken, Some("2026-12-22T23:14:05".parse().unwrap()));
        assert_eq!(photo.place.as_ref().map(|place| (&*place.town, &*place.region)), Some(("Panjim", "Goa")));
        assert_eq!(photo.camera.as_deref(), Some("Pixel 12"));
        assert_eq!(read_as("a.jpg", &samples::photo("0000:00:00 00:00:00")).taken, None);
    }

    #[test]
    fn a_video_knows_when_and_where() {
        // Just after midnight there, and still the day before in London.
        let video = read_as("a.MOV", &samples::video("2026-12-22T00:30:00+0530"));
        assert_eq!(video.taken, Some("2026-12-22T00:30:00".parse().unwrap()));
        assert_eq!(video.place.map(|place| place.town).as_deref(), Some("Panjim"));
        assert_eq!(video.camera.as_deref(), Some("iPhone 17"));
    }

    #[test]
    fn a_song_knows_who_and_what() {
        let song = read_as("a.mp3", &samples::song("AC/DC", "Why? (Live: 1999)"));
        assert_eq!(song.artist.as_deref(), Some("AC-DC"));
        assert_eq!(song.title.as_deref(), Some("Why (Live - 1999)"));
        assert_eq!((song.track, song.year), (Some(7), Some(1999)));
    }

    #[test]
    fn a_pdf_knows_its_title() {
        let pdf = read_as("a.pdf", &samples::pdf("Rental agreement", "D:20260309101500+05'30'"));
        assert_eq!(pdf.title.as_deref(), Some("Rental agreement"));
        assert_eq!(pdf.author.as_deref(), Some("Asha Rao"));
        assert_eq!(pdf.created, Some("2026-03-09T10:15:00".parse().unwrap()));
        assert_eq!(pdf_title("Microsoft Word - CV 2026.docx").as_deref(), Some("CV 2026"));
        assert_eq!((pdf_title("Untitled 3"), pdf_title(" - ")), (None, None));
    }

    #[test]
    fn broken_files_have_no_details() {
        for good in [
            samples::photo("2026:12:22 23:14:05"),
            samples::song("A", "B"),
            samples::pdf("T", "D:2026"),
            samples::video("2026"),
        ] {
            for end in (0..good.len()).step_by(7) {
                for name in ["a.jpg", "a.heic", "a.mov", "a.mp3", "a.flac", "a.pdf"] {
                    read_as(name, &good[..end]);
                }
            }
        }
        assert_eq!(read_as("a.jpg", b"not a photo"), Details::default());
    }
}
