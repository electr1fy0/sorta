//! Windows reads the text itself, in the languages that the user has installed.

use std::path::Path;

use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Globalization::Language;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode,
};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{IRandomAccessStream, InMemoryRandomAccessStream};
use windows::Storage::{FileAccessMode, StorageFile};
use windows::core::{HSTRING, Result, h};

/// Pixels across a page of a scan, which small print needs.
const PAGE_WIDTH: u32 = 2000;

pub fn picture(path: &Path) -> Option<String> {
    let read = || -> Result<String> {
        let stream = open(path)?.OpenAsync(FileAccessMode::Read)?.join()?;
        recognize(&engine()?, &stream)
    };
    read().ok()
}

pub fn pages(path: &Path, pages: u32) -> Option<String> {
    let read = || -> Result<String> {
        let file = PdfDocument::LoadFromFileAsync(&open(path)?)?.join()?;
        let engine = engine()?;
        let mut text = String::new();
        for number in 0..file.PageCount()?.min(pages) {
            let page = file.GetPage(number)?;
            let drawn = InMemoryRandomAccessStream::new()?;
            let options = PdfPageRenderOptions::new()?;
            options.SetDestinationWidth(PAGE_WIDTH)?;
            page.RenderWithOptionsToStreamAsync(&drawn, &options)?.join()?;
            text += &recognize(&engine, &drawn.cast_stream()?)?;
            text.push('\n');
        }
        Ok(text)
    };
    read().ok().filter(|text| !text.is_empty())
}

pub fn missing() -> Option<&'static str> {
    engine().is_err().then_some("To read text in pictures and scans, add a language with text recognition in Windows")
}

fn open(path: &Path) -> Result<StorageFile> {
    StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.join()
}

/// The languages of the user, or else English.
fn engine() -> Result<OcrEngine> {
    OcrEngine::TryCreateFromUserProfileLanguages()
        .or_else(|_| OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(h!("en-US"))?))
}

trait AsStream {
    fn cast_stream(&self) -> Result<IRandomAccessStream>;
}

impl AsStream for InMemoryRandomAccessStream {
    fn cast_stream(&self) -> Result<IRandomAccessStream> {
        windows::core::Interface::cast(self)
    }
}

/// Turns a picture the right way up, and shrinks it if it is larger than Windows can read.
fn recognize(engine: &OcrEngine, stream: &IRandomAccessStream) -> Result<String> {
    let decoder = BitmapDecoder::CreateAsync(stream)?.join()?;
    let (width, height) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
    let scale = (f64::from(OcrEngine::MaxImageDimension()?) / f64::from(width.max(height).max(1))).min(1.0);
    let size = BitmapTransform::new()?;
    size.SetScaledWidth((f64::from(width) * scale) as u32)?;
    size.SetScaledHeight((f64::from(height) * scale) as u32)?;
    let bitmap = decoder
        .GetSoftwareBitmapTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Premultiplied,
            &size,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?;
    let mut text = String::new();
    for line in engine.RecognizeAsync(&bitmap)?.join()?.Lines()? {
        text += &line.Text()?.to_string();
        text.push('\n');
    }
    Ok(text)
}
