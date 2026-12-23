//! Vision reads the text, and Core Graphics draws the pages of a PDF.

use std::path::Path;

use objc2::AllocAnyThread;
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_foundation::{CFRetained, CFURL, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGPDFBox,
    CGPDFDocument, CGPDFPage,
};
use objc2_foundation::{NSArray, NSDictionary, NSString, NSURL};
use objc2_vision::{VNImageRequestHandler, VNRecognizeTextRequest, VNRequest};

/// Pixels per point. A scan of an A4 page then has the detail that small print needs.
const SCALE: f64 = 2.5;
/// Some pages are posters.
const LONGEST: f64 = 4000.0;

pub fn picture(path: &Path) -> Option<String> {
    autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
        let options = NSDictionary::new();
        // SAFETY: there are no options whose types could be wrong.
        let handler =
            unsafe { VNImageRequestHandler::initWithURL_options(VNImageRequestHandler::alloc(), &url, &options) };
        recognize(&handler)
    })
}

pub fn pages(path: &Path, pages: u32) -> Option<String> {
    let url = CFURL::from_file_path(path)?;
    let file = CGPDFDocument::with_url(Some(&url))?;
    if !CGPDFDocument::is_unlocked(Some(&file)) {
        return None;
    }
    let mut text = String::new();
    for number in 1..=CGPDFDocument::number_of_pages(Some(&file)).min(pages as usize) {
        let read = autoreleasepool(|_| {
            let picture = draw(&*CGPDFDocument::page(Some(&file), number)?)?;
            let options = NSDictionary::new();
            // SAFETY: there are no options whose types could be wrong.
            let handler = unsafe {
                VNImageRequestHandler::initWithCGImage_options(VNImageRequestHandler::alloc(), &picture, &options)
            };
            recognize(&handler)
        });
        if let Some(read) = read {
            text += &read;
            text.push('\n');
        }
    }
    (!text.is_empty()).then_some(text)
}

pub fn missing() -> Option<&'static str> {
    None
}

/// The page as it looks, on white.
fn draw(page: &CGPDFPage) -> Option<CFRetained<CGImage>> {
    let paper = CGPDFPage::box_rect(Some(page), CGPDFBox::CropBox);
    let turned = CGPDFPage::rotation_angle(Some(page)) % 180 != 0;
    let (width, height) = match turned {
        true => (paper.size.height, paper.size.width),
        false => (paper.size.width, paper.size.height),
    };
    let scale = SCALE.min(LONGEST / width.max(height));
    let (wide, high) = ((width * scale) as usize, (height * scale) as usize);
    if wide == 0 || high == 0 {
        return None;
    }
    let colors = CGColorSpace::new_device_gray()?;
    // SAFETY: without a buffer of ours, Core Graphics makes one of the right size.
    let context = unsafe {
        CGBitmapContextCreate(std::ptr::null_mut(), wide, high, 8, 0, Some(&colors), CGImageAlphaInfo::None.0)
    }?;
    CGContext::set_gray_fill_color(Some(&context), 1.0, 1.0);
    CGContext::fill_rect(Some(&context), CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(wide as f64, high as f64)));
    CGContext::scale_ctm(Some(&context), scale, scale);
    let target = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(width, height));
    let place = CGPDFPage::drawing_transform(Some(page), CGPDFBox::CropBox, target, 0, true);
    CGContext::concat_ctm(Some(&context), place);
    CGContext::draw_pdf_page(Some(&context), Some(page));
    CGBitmapContextCreateImage(Some(&context))
}

fn recognize(handler: &VNImageRequestHandler) -> Option<String> {
    let request = VNRecognizeTextRequest::new();
    request.setAutomaticallyDetectsLanguage(true);
    let requests: Retained<NSArray<VNRequest>> =
        NSArray::from_retained_slice(&[Retained::into_super(Retained::into_super(request.clone()))]);
    handler.performRequests_error(&requests).ok()?;
    let mut text = String::new();
    for line in request.results()? {
        if let Some(best) = line.topCandidates(1).firstObject() {
            text += &best.string().to_string();
            text.push('\n');
        }
    }
    Some(text)
}
