//! Small pictures of the files on screen, so people can tell what they are.
//!
//! Only rows that are drawn ask for one. A few threads make them, the newest wish first, and nothing on
//! screen waits for that. macOS and Windows draw what Finder and Explorer would show. On Linux, Rune
//! draws the images it knows. A file that is only in the cloud is never read.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use rune::Pixels;

use crate::state::Link;

/// How many pixels a small picture has at most on its longer side. It is drawn at 28 points.
const SMALL: u32 = 64;
/// The same for the one that fills the window.
pub const LARGE: u32 = 1400;

const THREADS: usize = 3;
/// More than any window shows at once. Older wishes are for rows that scrolled away.
const WAITING: usize = 150;
/// They take about 16 KB each.
const KEPT: usize = 1500;

/// What a file was like when its picture was made.
type Stamp = (u64, Option<SystemTime>);

struct Known {
    picture: Option<Pixels>,
    stamp: Option<Stamp>,
    round: u64,
    used: Cell<u64>,
}

struct Wish {
    path: PathBuf,
    /// What the picture that is on screen was made from.
    stamp: Option<Stamp>,
}

#[derive(Default)]
struct Queue {
    wishes: Vec<Wish>,
    threads: usize,
}

#[derive(Default)]
pub struct Pictures {
    known: RefCell<HashMap<PathBuf, Known>>,
    queue: Arc<Mutex<Queue>>,
    /// Changes when files may have changed.
    round: u64,
    clock: Cell<u64>,
}

impl Pictures {
    /// The picture of a file, if there is one already. Otherwise it comes later, if there can be one.
    pub fn get(&self, path: &Path, link: &Link) -> Option<Pixels> {
        self.clock.set(self.clock.get() + 1);
        let mut known = self.known.borrow_mut();
        let entry = known.entry(path.to_owned()).or_insert_with(|| Known {
            picture: None,
            stamp: None,
            round: self.round.wrapping_sub(1),
            used: Cell::new(0),
        });
        entry.used.set(self.clock.get());
        let picture = entry.picture.clone();
        if entry.round != self.round {
            entry.round = self.round;
            let wish = Wish { path: path.to_owned(), stamp: entry.stamp };
            for forgotten in self.ask(wish, link) {
                if let Some(entry) = known.get_mut(&forgotten.path) {
                    entry.round = self.round.wrapping_sub(1);
                }
            }
        }
        picture
    }

    /// Returns the wishes that there is no room for any more.
    fn ask(&self, wish: Wish, link: &Link) -> Vec<Wish> {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        queue.wishes.push(wish);
        let extra = queue.wishes.len().saturating_sub(WAITING);
        let forgotten = queue.wishes.drain(..extra).collect();
        if queue.threads < THREADS {
            let (shared, link) = (self.queue.clone(), link.clone());
            // Without another thread, the ones there are do it, or the next wish tries again.
            if rune::task::spawn("sorta-pictures", move || work(&shared, &link)).is_ok() {
                queue.threads += 1;
            }
        }
        forgotten
    }

    /// Looks at files again when they are drawn the next time. Until then the pictures stay.
    pub fn look_again(&mut self) {
        self.round += 1;
        let mut known = self.known.borrow_mut();
        if known.len() > KEPT {
            let mut used: Vec<u64> = known.values().map(|entry| entry.used.get()).collect();
            used.sort_unstable();
            let oldest = used[used.len() - KEPT / 2];
            known.retain(|_, entry| entry.used.get() >= oldest);
        }
    }

    fn arrived(&mut self, path: &Path, stamp: Option<Stamp>, picture: Option<Pixels>) {
        if let Some(entry) = self.known.get_mut().get_mut(path) {
            entry.stamp = stamp;
            entry.picture = picture;
        }
    }

    #[cfg(any(test, debug_assertions))]
    pub fn is_busy(&self) -> bool {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner).threads > 0
    }
}

/// Makes pictures until nobody wants one.
fn work(queue: &Mutex<Queue>, link: &Link) {
    loop {
        let wish = {
            let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
            match queue.wishes.pop() {
                Some(wish) => wish,
                None => {
                    queue.threads -= 1;
                    return;
                }
            }
        };
        let stamp = stamp(&wish.path);
        if stamp.is_some() && stamp == wish.stamp {
            continue;
        }
        // A stamp of nothing asks again next time, such as when the file is back from the cloud.
        let picture = stamp.and_then(|_| draw(&wish.path, SMALL));
        if picture.is_none() && wish.stamp.is_none() {
            // The row shows an icon already.
            link.send(move |app| app.pictures.arrived(&wish.path, stamp, None));
            continue;
        }
        link.send(move |app| {
            app.pictures.arrived(&wish.path, stamp, picture);
            app.folder.version += 1;
            app.all.version += 1;
        });
    }
}

/// `None` if the file can't be read here and now.
fn stamp(path: &Path) -> Option<Stamp> {
    if !sorta_core::is_here(path) {
        return None;
    }
    let meta = path.symlink_metadata().ok()?;
    Some((meta.len(), meta.modified().ok()))
}

/// Draws a file with at most `side` pixels on its longer side. This can take a while.
pub fn draw(path: &Path, side: u32) -> Option<Pixels> {
    // Whatever is wrong with a file, it only costs its picture.
    let drawn = std::panic::catch_unwind(|| if sorta_core::is_here(path) { imp::draw(path, side) } else { None });
    let (width, height, rgba) = drawn.ok()??;
    let fits = width > 0 && height > 0 && rgba.len() == width as usize * height as usize * 4;
    fits.then(|| Pixels::from_rgba(width, height, rgba))
}

#[cfg(any(windows, target_os = "macos"))]
mod imp {
    use std::path::Path;

    pub fn draw(path: &Path, side: u32) -> Option<(u32, u32, Vec<u8>)> {
        let picture = sorta_thumbnail::thumbnail(path, side)?;
        Some((picture.width, picture.height, picture.rgba))
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use std::path::Path;
    use std::sync::Arc;

    use rune::{ImageCache, ImageLimits};

    const IMAGES: [&str; 10] = ["jpg", "jpeg", "png", "gif", "webp", "bmp", "ico", "svg", "heic", "heif"];
    const MOST_BYTES: u64 = 64 << 20;
    const LIMITS: ImageLimits = ImageLimits::new()
        .with_first_frame_only(true)
        .with_max_source_side(20_000)
        .with_max_source_pixels(120_000_000)
        .with_max_source_alloc(512 << 20);

    pub fn draw(path: &Path, side: u32) -> Option<(u32, u32, Vec<u8>)> {
        let ending = path.extension()?.to_str()?.to_lowercase();
        if !IMAGES.contains(&ending.as_str()) || path.metadata().ok()?.len() > MOST_BYTES {
            return None;
        }
        // Without anything in it, so a changed file is read again.
        let image = ImageCache::new(Arc::new(|| {})).file_scaled_with_limits(path, side as f32, 1.0, LIMITS);
        image.wait().ok()?;
        image.pixels().to_rgba()
    }
}
