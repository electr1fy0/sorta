//! Windows reads HEIC with its HEIF and HEVC codecs. Sorta saves the pixels, with the details from the file.

use std::path::{Path, PathBuf};

use image::metadata::Orientation;
use image::{DynamicImage, RgbaImage};
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode,
};
use windows::Storage::{FileAccessMode, StorageFile};
use windows::core::{HSTRING, Result};

use crate::Format;

const MISSING: &str =
    "To convert HEIC pictures, install HEIF Image Extensions and HEVC Video Extensions from the Microsoft Store";

/// Only reading a picture shows whether the codecs are there.
pub fn missing() -> Option<&'static str> {
    None
}

pub fn convert(from: &Path, to: &Path, format: Format) -> std::result::Result<(), String> {
    let picture = read(from).map_err(|e| format!("{MISSING} ({})", e.message()))?;
    // The first picture goes to the Trash once this one is saved, so an empty one must not count.
    if picture.width() == 0 || picture.height() == 0 {
        return Err("it couldn't be read".into());
    }
    let data = std::fs::read(from).map_err(|e| e.to_string())?;
    let mut details = crate::heif::exif(&data);
    if let Some(details) = &mut details {
        let _ = Orientation::remove_from_exif_chunk(details);
    }
    super::write(&picture, None, details, to, format)
}

/// The pixels, turned the right way up and in the usual colors.
fn read(path: &Path) -> Result<DynamicImage> {
    // Windows doesn't take `/` here, which a file in a folder has. Putting the parts together again gives `\`.
    let path: PathBuf = path.components().collect();
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.join()?;
    let stream = file.OpenAsync(FileAccessMode::Read)?.join()?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Straight,
            &BitmapTransform::new()?,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::ColorManageToSRgb,
        )?
        .join()?
        .DetachPixelData()?
        .to_vec();
    let (width, height) = (decoder.OrientedPixelWidth()?, decoder.OrientedPixelHeight()?);
    let picture = RgbaImage::from_raw(width, height, pixels);
    Ok(picture.map(DynamicImage::ImageRgba8).unwrap_or_default())
}
