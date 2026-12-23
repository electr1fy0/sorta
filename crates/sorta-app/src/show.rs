//! The show after a sort: the files fly into blue folders, which open to catch them.
//!
//! It starts when the files have moved, so nothing waits for it, and it only has files that really did. The
//! first one lasts a little longer. [`Show::tick`] works out where everything is, and `view/show.rs` draws it.

use std::collections::{BTreeMap, HashMap};
use std::f32::consts::{PI, TAU};

use rune::{Live, Pixels};

/// More folders than this share the last place.
const FOLDERS: usize = 4;
/// Enough to look like a mess, for a move of any size.
const CARDS: usize = 24;
const QUICK_CARDS: usize = 12;
/// The longest side of a picture on a card, in pixels.
pub const PICTURE: u32 = 160;

/// Room for the toast below the folders, and for the words under each.
const TOAST: f32 = 64.0;
const WORDS: f32 = 42.0;
/// How long all of it takes to go.
const LEAVE: f64 = 0.25;
/// A folder settles this long after a file lands in it.
const CATCH: f64 = 0.3;

/// A folder and some of the files that went there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub total: usize,
    pub files: Vec<String>,
}

/// Chooses the folders and files to show from all that move, given as a file and its folder. Each folder has at
/// least one file, and the fullest folders come first.
pub fn cast<'a>(moves: impl Iterator<Item = (&'a str, &'a str)>, first: bool) -> Vec<Group> {
    let most = if first { CARDS } else { QUICK_CARDS };
    let mut folders: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (file, folder) in moves {
        folders.entry(folder).or_default().push(file);
    }
    let mut folders: Vec<(String, Vec<&str>)> =
        folders.into_iter().map(|(name, files)| (name.to_owned(), files)).collect();
    folders.sort_by_key(|(_, files)| std::cmp::Reverse(files.len()));
    if folders.len() > FOLDERS {
        let others = folders.split_off(FOLDERS - 1);
        let name = format!("{} more folders", others.len());
        folders.push((name, others.into_iter().flat_map(|(_, files)| files).collect()));
    }
    let all: usize = folders.iter().map(|(_, files)| files.len()).sum();
    let groups = folders.len();
    folders
        .into_iter()
        .map(|(name, files)| {
            let shown =
                if all <= most { files.len() } else { 1 + (files.len() - 1) * (most - groups) / (all - groups) };
            Group { name, total: files.len(), files: files[..shown].iter().map(|file| (*file).to_owned()).collect() }
        })
        .collect()
}

pub struct Folder {
    pub name: String,
    pub total: usize,
    /// How many of its cards are in it.
    pub landed: usize,
    cards: usize,
    pub offset: Live<[f32; 2]>,
    pub opacity: Live<f32>,
    pub scale: Live<f32>,
    /// How far the front leans open, in radians.
    pub lid: Live<f32>,
}

impl Folder {
    /// The files that seem to be in it by now. Each card stands for its share of them.
    pub fn count(&self) -> usize {
        self.total * self.landed / self.cards.max(1)
    }
}

pub struct Card {
    pub file: String,
    pub picture: Option<Pixels>,
    /// It is on its way down, between the back and the front of its folder.
    pub inside: bool,
    folder: usize,
    /// Which one it is in its folder.
    nth: usize,
    /// The height of its line in the list.
    line: f32,
    leaves: f64,
    pub offset: Live<[f32; 2]>,
    pub opacity: Live<f32>,
    pub scale: Live<f32>,
    pub turn: Live<f32>,
}

pub struct Show {
    pub first: bool,
    pub folders: Vec<Folder>,
    pub cards: Vec<Card>,
    pub opacity: Live<f32>,
    /// How wide a folder is. Everything else follows from it.
    pub width: f32,
    size: [f32; 2],
    start: Option<f64>,
    leaving: bool,
}

impl Show {
    /// `lines` has the height of each file's line in the list. Files without one weren't on screen.
    pub fn new(
        cast: Vec<Group>,
        lines: &HashMap<&str, f32>,
        pictures: &HashMap<String, Pixels>,
        size: [f32; 2],
        first: bool,
    ) -> Self {
        let mut folders = Vec::new();
        let mut cards = Vec::new();
        for (folder, group) in cast.into_iter().enumerate() {
            folders.push(Folder {
                name: group.name,
                total: group.total,
                landed: 0,
                cards: group.files.len(),
                offset: Live::new([0.0; 2]),
                opacity: Live::new(0.0),
                scale: Live::new(1.0),
                lid: Live::new(0.0),
            });
            cards.extend(group.files.into_iter().enumerate().map(|(nth, file)| Card {
                line: lines.get(file.as_str()).copied().unwrap_or_default(),
                picture: pictures.get(&file).cloned(),
                file,
                inside: false,
                folder,
                nth,
                leaves: 0.0,
                offset: Live::new([0.0; 2]),
                opacity: Live::new(0.0),
                scale: Live::new(1.0),
                turn: Live::new(0.0),
            }));
        }
        // Every folder gets a file before one gets its second.
        cards.sort_by_key(|card| (card.nth, card.folder));
        let (start, all, step) = if first { (0.62, 1.15, 0.11) } else { (0.06, 0.3, 0.05) };
        let step = f64::min(step, all / cards.len().max(1) as f64);
        for (i, card) in cards.iter_mut().enumerate() {
            card.leaves = start + step * i as f64;
        }
        let count = folders.len().max(1) as f32;
        let width = (size[0] * 0.86 / (count * 1.28)).min((size[1] - TOAST - WORDS) * 0.48).clamp(48.0, 132.0);
        Show { first, folders, cards, opacity: Live::new(1.0), width, size, start: None, leaving: false }
    }

    fn flight(&self) -> f64 {
        if self.first { 0.68 } else { 0.4 }
    }

    fn lands(&self, card: &Card) -> f64 {
        card.leaves + self.flight()
    }

    /// When the last folder has closed.
    fn closed(&self) -> f64 {
        let last = self.cards.iter().map(|card| self.lands(card)).fold(0.0, f64::max);
        last + if self.first { 0.55 } else { 0.15 }
    }

    pub fn duration(&self) -> f64 {
        self.closed() + LEAVE
    }

    /// Whether it has begun, which it does at the first tick.
    pub fn is_on(&self) -> bool {
        self.start.is_some()
    }

    /// Whether the folders have closed, so the list can come back.
    pub fn is_leaving(&self) -> bool {
        self.leaving
    }

    /// The top left corner of a folder at rest.
    fn place(&self, folder: usize) -> [f32; 2] {
        let [w, h] = self.size;
        let (count, step) = (self.folders.len() as f32, self.width * 1.28);
        let left = (w - step * count + self.width * 0.28) / 2.0 + step * folder as f32;
        // In a tall window they come up to the middle.
        let top = (h - TOAST - WORDS - self.width * 0.75).min(h * 0.56);
        [left, top]
    }

    /// Moves everything to where it is at `clock`, for a page of this size. Returns whether something has to be
    /// drawn again, besides what moves.
    pub fn tick(&mut self, clock: f64, size: [f32; 2]) -> bool {
        let begins = self.start.is_none();
        let t = clock - *self.start.get_or_insert(clock);
        self.size = size;
        self.opacity.set(1.0 - smooth(t - self.closed(), LEAVE));

        let leaving = t >= self.closed();
        let mut changed = begins || leaving != self.leaving;
        self.leaving = leaving;
        let flight = self.flight();
        for i in 0..self.cards.len() {
            let pose = self.pose(i, t);
            let card = &mut self.cards[i];
            card.offset.set(pose.at);
            card.turn.set(pose.turn);
            card.scale.set(pose.scale);
            card.opacity.set(smooth(t - 0.008 * i as f64, 0.1));
            let inside = t > card.leaves + flight * 0.7;
            changed |= inside != card.inside;
            card.inside = inside;
        }
        for n in 0..self.folders.len() {
            let lands: Vec<f64> =
                self.cards.iter().filter(|card| card.folder == n).map(|card| self.lands(card)).collect();
            let (first, last) =
                (lands.iter().copied().fold(f64::MAX, f64::min), lands.iter().copied().fold(0.0, f64::max));
            let landed = lands.iter().filter(|lands| **lands <= t).count();
            let since = lands.iter().map(|lands| t - lands).filter(|since| *since >= 0.0).fold(f64::MAX, f64::min);
            // It gives a little under the weight, and settles.
            let weight = if since < CATCH { (since / CATCH) as f32 } else { 1.0 };
            let give = (PI * 2.0 * weight).sin() * (1.0 - weight);
            let come = smooth(t - 0.05 * n as f64, if self.first { 0.35 } else { 0.14 });
            let [x, y] = self.place(n);
            let rise = if self.first { 26.0 } else { 10.0 };
            let open = smooth(t - (first - flight * 0.55), 0.2) * (1.0 - smooth(t - last - 0.06, 0.22));

            let folder = &mut self.folders[n];
            folder.offset.set([x, y + (1.0 - come) * rise + give * 2.0]);
            folder.opacity.set(come);
            folder.scale.set(1.0 - give * 0.05);
            folder.lid.set(-0.5 * open);
            changed |= landed != folder.landed;
            folder.landed = landed;
        }
        changed
    }

    pub fn is_over(&self, clock: f64) -> bool {
        self.start.is_some_and(|start| clock - start >= self.duration())
    }

    /// Where the middle of a card is, how far it is turned and how large it is.
    fn pose(&self, i: usize, t: f64) -> Pose {
        let card = &self.cards[i];
        let [w, h] = self.size;
        let [left, top] = self.place(card.folder);
        let (tall, half) = (self.width * 0.75, self.width * 0.3);
        let side = if i.is_multiple_of(2) { 1.0 } else { -1.0 };

        // Where it comes from: its line in the list.
        let line = [w.min(56.0), card.line.clamp(0.0, h * 0.8)];
        // Where it lies in the mess, spread out evenly but without a pattern to see.
        let (across, down) = ((i as f32 * 0.754_878 + 0.21).fract(), (i as f32 * 0.569_84 + 0.33).fract());
        // Without this they would lie in rows.
        let across = across + 0.09 * (i as f32 * 12.9).sin() * (1.0 - (2.0 * across - 1.0).abs());
        // A few lie side by side.
        let count = self.cards.len();
        let across = if count < 6 { (i as f32 + 0.5) / count as f32 } else { across };
        let wide = (w * 0.42).min(330.0).min(w / 2.0 - half - 12.0);
        let floor = (top - half * 0.6).max(half + 12.0);
        let mess = [w / 2.0 + (across * 2.0 - 1.0) * wide, half + 10.0 + (floor - half - 10.0) * down];
        let tilt = side * (0.08 + 0.26 * (i as f32 * 0.37).fract());
        // Where it stays: a few side by side, a bit of each to see.
        let step = [0.0, -1.0, 1.0, -0.5, 0.5][card.nth % 5];
        let home = [left + self.width * (0.5 + step * 0.2), top + tall * (0.44 - 0.06 * (card.nth % 2) as f32)];
        let rest = step * 0.09;

        let from = if self.first {
            let out = back_out(part(t - 0.012 * i as f64, 0.5));
            // They don't lie quite still.
            let sway = (t as f32 * 2.2 + i as f32).sin() * out;
            let at = [mix(line[0], mess[0], out), mix(line[1], mess[1], out) + sway * 3.0];
            Pose { at, turn: tilt * out + sway * 0.03, scale: mix(0.35, 1.0, out) }
        } else {
            let out = smooth(t, 0.12);
            Pose { at: line, turn: 0.0, scale: mix(0.35, 0.8, out) }
        };
        let u = part(t - card.leaves, self.flight());
        if u <= 0.0 {
            return from;
        }
        // Up, over and down into the folder, faster as it falls.
        let e = 0.5 * u + 0.5 * u * u * (3.0 - 2.0 * u);
        let above = (from.at[1].min(top) - tall * 0.7).max(half);
        let over = (top - tall * 0.8).max(half);
        let at = [
            curve(e, [from.at[0], mix(from.at[0], home[0], 0.25), home[0], home[0]]),
            curve(e, [from.at[1], above, over, home[1]]),
        ];
        let turns = if self.first { side * TAU } else { 0.0 };
        let turn = mix(from.turn, rest + turns, u * u * (3.0 - 2.0 * u));
        Pose { at, turn, scale: mix(from.scale, 0.94, e) + 0.08 * (PI * u).sin() }
    }
}

struct Pose {
    at: [f32; 2],
    turn: f32,
    scale: f32,
}

/// How much of `length` has passed, from 0 to 1.
fn part(t: f64, length: f64) -> f32 {
    (t / length).clamp(0.0, 1.0) as f32
}

/// The same, with a soft start and end.
fn smooth(t: f64, length: f64) -> f32 {
    let x = part(t, length);
    x * x * (3.0 - 2.0 * x)
}

/// Goes a little too far and comes back.
fn back_out(x: f32) -> f32 {
    let x = x - 1.0;
    1.0 + 2.2 * x * x * x + 1.2 * x * x
}

fn mix(a: f32, b: f32, x: f32) -> f32 {
    a + (b - a) * x
}

/// A Bézier curve through the first and last of these.
fn curve(t: f32, [a, b, c, d]: [f32; 4]) -> f32 {
    let u = 1.0 - t;
    u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(files: usize, folders: usize, size: [f32; 2], first: bool) -> Show {
        let moves: Vec<(String, String)> =
            (0..files).map(|i| (format!("{i}.jpg"), format!("Folder {}", i % folders))).collect();
        let cast = cast(moves.iter().map(|(file, folder)| (file.as_str(), folder.as_str())), first);
        Show::new(cast, &HashMap::new(), &HashMap::new(), size, first)
    }

    #[test]
    fn any_number_of_files_makes_a_short_show() {
        for (files, folders) in [(1, 1), (3, 2), (40, 4), (1000, 9), (50_000, 300)] {
            for (first, longest) in [(true, 3.4), (false, 1.2)] {
                let show = show(files, folders, [700.0, 480.0], first);
                assert!(show.duration() < longest, "{files} files take {}", show.duration());
                assert!(show.folders.len() == folders.min(FOLDERS) && show.cards.len() <= files.min(CARDS));
                assert_eq!(show.folders.iter().map(|folder| folder.total).sum::<usize>(), files);
                assert!((0..show.folders.len()).all(|n| show.cards.iter().any(|card| card.folder == n)));
            }
        }
        assert_eq!(show(1000, 9, [700.0, 480.0], true).folders[3].name, "6 more folders");
    }

    #[test]
    fn every_card_ends_in_its_folder_and_stays_on_the_page() {
        // The smallest window, the usual one and a large one.
        for size in [[440.0, 280.0], [700.0, 480.0], [1700.0, 1100.0]] {
            for first in [true, false] {
                let mut show = show(1000, 6, size, first);
                let mut t = 0.0;
                while !show.is_over(t) {
                    show.tick(t, size);
                    for card in &show.cards {
                        let [x, y] = card.offset.get();
                        assert!((0.0..=size[0]).contains(&x) && (0.0..=size[1]).contains(&y), "{x} {y} of {size:?}");
                    }
                    t += 1.0 / 60.0;
                }
                assert!(show.folders.iter().all(|folder| folder.count() == folder.total && folder.lid.get() == 0.0));
                for card in &show.cards {
                    let ([x, y], [left, top]) = (card.offset.get(), show.place(card.folder));
                    assert!(card.inside && x > left && x < left + show.width);
                    assert!(y > top && y < top + show.width * 0.75);
                }
                let bottom = show.place(0)[1] + show.width * 0.75 + WORDS;
                assert!(bottom <= size[1] - TOAST + 1.0, "the folders make room for the toast");
            }
        }
    }
}
