//! Vision reads the text, and Core Graphics draws the pages of a PDF.

use objc2_vision::VNRequestTextRecognitionLevel as Level;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, mpsc};
use std::time::Duration;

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

struct Scan {
    path: PathBuf,
    pages: Option<u32>,
    reply: mpsc::Sender<Option<String>>,
    expires: std::time::Instant,
}

// Vision is synchronous. Bound both the wait and the number of workers, even if
// the system never returns from a request. Fast recognition uses a separate queue.
fn scan(path: &Path, pages: Option<u32>) -> Option<String> {
    static ACCURATE: OnceLock<mpsc::SyncSender<Scan>> = OnceLock::new();
    static FAST: OnceLock<mpsc::SyncSender<Scan>> = OnceLock::new();
    let attempt = |queue: &'static OnceLock<mpsc::SyncSender<Scan>>, level: Level, limit: Duration| {
        let worker = queue.get_or_init(|| {
            let (send, receive) = mpsc::sync_channel::<Scan>(32);
            std::thread::spawn(move || {
                while let Ok(job) = receive.recv() {
                    if std::time::Instant::now() >= job.expires {
                        continue;
                    }
                    // Reuse the local command-line reader if installed. A blocked
                    // Vision service can stall both native recognition levels.
                    let alternate = if level == Level::Fast {
                        match job.pages {
                            Some(count) => crate::other::pages(&job.path, count),
                            None => crate::other::picture(&job.path),
                        }
                    } else {
                        None
                    };
                    let text = alternate.or_else(|| match job.pages {
                        Some(count) => read_pages(&job.path, count, level),
                        None => read_picture(&job.path, level),
                    });
                    let _ = job.reply.send(text);
                }
            });
            send
        });
        let (reply, result) = mpsc::channel();
        worker
            .try_send(Scan { path: path.to_owned(), pages, reply, expires: std::time::Instant::now() + limit })
            .ok()?;
        result.recv_timeout(limit).ok().flatten()
    };
    let first = attempt(&ACCURATE, Level::Accurate, Duration::from_secs(12));
    if first.as_ref().is_some_and(|text| !text.trim().is_empty()) {
        return first;
    }
    attempt(&FAST, Level::Fast, Duration::from_secs(15)).or(first)
}

pub fn picture(path: &Path) -> Option<String> {
    scan(path, None)
}

pub fn pages(path: &Path, pages: u32) -> Option<String> {
    scan(path, Some(pages))
}

fn read_picture(path: &Path, level: Level) -> Option<String> {
    autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
        let options = NSDictionary::new();
        // SAFETY: there are no options whose types could be wrong.
        let handler =
            unsafe { VNImageRequestHandler::initWithURL_options(VNImageRequestHandler::alloc(), &url, &options) };
        recognize(&handler, level)
    })
}

fn read_pages(path: &Path, pages: u32, level: Level) -> Option<String> {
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
            recognize(&handler, level)
        });
        text += &read?;
        text.push('\n');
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

fn recognize(handler: &VNImageRequestHandler, level: Level) -> Option<String> {
    let request = VNRecognizeTextRequest::new();
    request.setRecognitionLevel(level);
    request.setAutomaticallyDetectsLanguage(level == Level::Accurate);
    let requests: Retained<NSArray<VNRequest>> =
        NSArray::from_retained_slice(&[Retained::into_super(Retained::into_super(request.clone()))]);
    if let Err(error) = handler.performRequests_error(&requests) {
        eprintln!("Sorta OCR: {}", error.localizedDescription());
        return None;
    }
    let mut text = String::new();
    for line in request.results()? {
        if let Some(best) = line.topCandidates(1).firstObject() {
            text += &best.string().to_string();
            text.push('\n');
        }
    }
    Some(text)
}
