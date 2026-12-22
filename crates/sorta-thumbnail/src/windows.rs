use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP,
    ReleaseDC,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY};
use windows::core::PCWSTR;

use crate::{Thumbnail, unmultiply};

/// No picture that was asked for is near this.
const MOST: i32 = 8192;

/// Windows wants this on each thread that talks to the shell. It ends with the call and not with the
/// thread, because Windows can wait forever for itself when a thread cleans it up on its way out.
struct Com;

impl Com {
    fn start() -> Option<Self> {
        // SAFETY: undone by `drop`, on the same thread because a `Com` never leaves its function.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().ok()?;
        Some(Com)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `Com` is only made after a successful `CoInitializeEx` on this thread.
        unsafe { CoUninitialize() }
    }
}

struct Bitmap(HBITMAP);

impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: the bitmap is ours and nothing uses it any more.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

pub fn thumbnail(path: &Path, side: u32) -> Option<Thumbnail> {
    let _com = Com::start()?;
    // The shell doesn't take `/`. Putting the parts together again gives `\`.
    let path: PathBuf = path.components().collect();
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let side = i32::try_from(side).ok()?;
    // SAFETY: `name` ends with a zero and lives until the end, and COM is ready on this thread.
    let bitmap = unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None).ok()?;
        Bitmap(item.GetImage(SIZE { cx: side, cy: side }, SIIGBF_THUMBNAILONLY).ok()?)
    };
    pixels(&bitmap)
}

fn pixels(bitmap: &Bitmap) -> Option<Thumbnail> {
    let mut about = BITMAP::default();
    // SAFETY: `about` is a valid place for the size that is passed.
    let read = unsafe { GetObjectW(bitmap.0.into(), size_of::<BITMAP>() as i32, Some((&raw mut about).cast())) };
    let (width, height) = (about.bmWidth, about.bmHeight.abs());
    if read == 0 || !(1..=MOST).contains(&width) || !(1..=MOST).contains(&height) {
        return None;
    }
    let mut wanted = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Less than zero means from the top.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: `rgba` has room for `height` rows of `width` pixels with 32 bits, as `wanted` says.
    let rows = unsafe {
        let screen = GetDC(None);
        let data = Some(rgba.as_mut_ptr().cast());
        let rows = GetDIBits(screen, bitmap.0, 0, height as u32, data, &mut wanted, DIB_RGB_COLORS);
        ReleaseDC(None, screen);
        rows
    };
    if rows != height {
        return None;
    }
    // Pictures without alpha leave it at zero.
    let opaque = rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0);
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        if opaque {
            pixel[3] = 255;
        }
    }
    unmultiply(&mut rgba);
    Some(Thumbnail { width: width as u32, height: height as u32, rgba })
}
