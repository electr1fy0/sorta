//! Windows and Linux. Sorta reads the pictures itself. For HEIC, Windows has codecs of its own, which some
//! computers get from the Microsoft Store, and Linux needs libheif or ImageMagick.

use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::Path;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageReader};

use crate::{Format, kind};

#[cfg(windows)]
use windows_heic as heic;

#[cfg(not(windows))]
use linux_heic as heic;

#[cfg(windows)]
#[path = "windows.rs"]
mod windows_heic;

#[cfg(not(windows))]
#[path = "linux.rs"]
mod linux_heic;

pub fn missing(is_heic: bool) -> Option<&'static str> {
    is_heic.then(heic::missing).flatten()
}

pub fn convert(from: &Path, to: &Path, format: Format) -> Result<(), String> {
    if kind(&from.to_string_lossy()) == Some("heic") {
        return heic::convert(from, to, format);
    }
    let failed = |e: image::ImageError| e.to_string();
    let reader = ImageReader::new(BufReader::new(File::open(from).map_err(|e| e.to_string())?));
    let reader = reader.with_guessed_format().map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(failed)?;
    let orientation = decoder.orientation().map_err(failed)?;
    let colors = decoder.icc_profile().map_err(failed)?;
    let mut details = decoder.exif_metadata().map_err(failed)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(failed)?;
    // The picture is turned the right way up, so it mustn't be turned again.
    picture.apply_orientation(orientation);
    if let Some(details) = &mut details {
        let _ = Orientation::remove_from_exif_chunk(details);
    }
    // In a TIFF the details are the file itself, and say where its own picture is.
    if kind(&from.to_string_lossy()) == Some("tiff") {
        details = None;
    }
    write(&picture, colors, details, to, format)
}

/// Saves it, with the colors and the details of the first file.
pub(crate) fn write(
    picture: &DynamicImage,
    colors: Option<Vec<u8>>,
    details: Option<Vec<u8>>,
    to: &Path,
    format: Format,
) -> Result<(), String> {
    let mut out = BufWriter::new(File::create(to).map_err(|e| e.to_string())?);
    let gray = !picture.color().has_color();
    // Colors that were described for another number of channels would be wrong.
    let colors = colors.filter(|profile| profile.get(16..20) == Some(if gray { b"GRAY" } else { b"RGB " }));
    match format {
        Format::Jpg => {
            let flat = match picture.color().has_alpha() {
                true => on_white(picture, gray),
                false if gray => DynamicImage::ImageLuma8(picture.to_luma8()),
                false => DynamicImage::ImageRgb8(picture.to_rgb8()),
            };
            let mut encoder = JpegEncoder::new_with_quality(&mut out, 90);
            // A picture without them is better than none.
            let _ = colors.map(|colors| encoder.set_icc_profile(colors));
            let _ = details.map(|details| encoder.set_exif_metadata(details));
            flat.write_with_encoder(encoder).map_err(|e| e.to_string())?;
        }
        Format::Png => {
            let mut encoder = PngEncoder::new(&mut out);
            let _ = colors.map(|colors| encoder.set_icc_profile(colors));
            let _ = details.map(|details| encoder.set_exif_metadata(details));
            picture.write_with_encoder(encoder).map_err(|e| e.to_string())?;
        }
    }
    out.flush().map_err(|e| e.to_string())
}

fn on_white(picture: &DynamicImage, gray: bool) -> DynamicImage {
    let mut flat = picture.to_rgba8();
    for pixel in flat.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u32::from(*channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
        }
    }
    let flat = DynamicImage::ImageRgba8(flat);
    match gray {
        true => DynamicImage::ImageLuma8(flat.to_luma8()),
        false => DynamicImage::ImageRgb8(flat.to_rgb8()),
    }
}
