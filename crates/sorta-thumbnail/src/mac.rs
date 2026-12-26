use std::path::Path;
use std::ptr::NonNull;
use std::sync::mpsc::channel;
use std::time::Duration;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::autoreleasepool;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo};
use objc2_foundation::{NSError, NSString, NSURL};
use objc2_quick_look_thumbnailing::{
    QLThumbnailGenerationRequest, QLThumbnailGenerationRequestRepresentationTypes, QLThumbnailGenerator,
    QLThumbnailRepresentation,
};

use crate::{Thumbnail, unmultiply};

const PATIENCE: Duration = Duration::from_secs(8);
/// No picture that was asked for is near this.
const MOST: usize = 8192;

pub fn thumbnail(path: &Path, side: u32) -> Option<Thumbnail> {
    // The threads that ask have no pool of their own, which would leave these objects there for good.
    autoreleasepool(|_| draw(path, side))
}

fn draw(path: &Path, side: u32) -> Option<Thumbnail> {
    let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path.to_str()?), false);
    let size = CGSize { width: side.into(), height: side.into() };
    let (send, receive) = channel();
    let done = RcBlock::new(move |found: *mut QLThumbnailRepresentation, _: *mut NSError| {
        // SAFETY: Quick Look passes nil or a representation that lives until this returns.
        let image = unsafe { found.as_ref().map(|found| found.CGImage()) };
        let picture = image.and_then(|image| pixels(&image));
        // Nobody listens any more once it took too long.
        let _ = send.send(picture);
    });
    // SAFETY: the generator can be used from any thread, and it keeps the request and the block as long as
    // it needs them. What the block captures can go to another thread.
    unsafe {
        let request = QLThumbnailGenerationRequest::initWithFileAtURL_size_scale_representationTypes(
            QLThumbnailGenerationRequest::alloc(),
            &url,
            size,
            1.0,
            QLThumbnailGenerationRequestRepresentationTypes::Thumbnail,
        );
        let generator = QLThumbnailGenerator::sharedGenerator();
        generator.generateBestRepresentationForRequest_completionHandler(&request, &done);
        receive.recv_timeout(PATIENCE).unwrap_or_else(|_| {
            generator.cancelRequest(&request);
            None
        })
    }
}

fn pixels(image: &CGImage) -> Option<Thumbnail> {
    let (width, height) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    if !(1..=MOST).contains(&width) || !(1..=MOST).contains(&height) {
        return None;
    }
    let mut rgba = vec![0u8; width * height * 4];
    let colours = CGColorSpace::new_device_rgb()?;
    let data = NonNull::from(rgba.as_mut_slice()).cast().as_ptr();
    // SAFETY: `rgba` has `height` rows of `width * 4` bytes, and it outlives the context.
    let context = unsafe {
        CGBitmapContextCreate(data, width, height, 8, width * 4, Some(&colours), CGImageAlphaInfo::PremultipliedLast.0)
    }?;
    let all = CGRect { origin: CGPoint::ZERO, size: CGSize { width: width as f64, height: height as f64 } };
    CGContext::draw_image(Some(&context), all, Some(image));
    drop(context);
    unmultiply(&mut rgba);
    Some(Thumbnail { width: width as u32, height: height as u32, rgba })
}
