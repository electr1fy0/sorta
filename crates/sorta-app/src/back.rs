//! Looking at a folder as it was before earlier changes: where each file is at the chosen moment, and how it
//! gets there on screen. `sorta_core::rewind` works out what can go back, and `view/back.rs` draws it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use rune::Live;
use sorta_core::{Rewind, Then};

use crate::rows::file_name;

/// The width and height of a folder above the files.
pub const FOLDER: (f32, f32) = (96.0, 92.0);
/// The same for a file.
pub const TILE: (f32, f32) = (112.0, 82.0);
/// Where the files start, below the folders.
pub const FILES_TOP: f32 = 120.0;
/// The room around it all.
pub const MARGIN: f32 = 24.0;
/// The room for a line of words among the files.
pub const HEAD: f32 = 24.0;

/// In seconds.
const FLIGHT: f64 = 0.42;
const NEXT: f64 = 0.012;
/// However many there are, the last one leaves this long after the first.
const SPREAD: f64 = 0.22;

/// A file, or a folder that moves like one.
pub struct Item {
    /// Where it is now, to draw its picture. Empty if that isn't known.
    pub path: PathBuf,
    pub folder: bool,
    /// It was deleted or moved away since, so no folder has it now.
    gone: bool,
    /// The newest moment that moved it. Going back further, it is there by then.
    newest: usize,
    source: Source,
}

#[derive(Clone, Copy)]
enum Source {
    Moved(usize),
    Loose(usize),
}

/// Where a file is at the chosen moment.
pub struct There<'a> {
    /// The folder it is in, or nothing for the folder that is looked at.
    pub within: &'a str,
    pub name: &'a str,
    /// Why it can't go back there.
    pub stays: Option<&'a str>,
    /// It hadn't arrived yet.
    pub later: bool,
}

/// A file on screen.
pub struct Tile {
    pub item: usize,
    from: [f32; 4],
    to: [f32; 4],
    starts: f64,
    pub offset: Live<[f32; 2]>,
    pub opacity: Live<f32>,
    pub scale: Live<f32>,
}

impl Tile {
    /// Its place, how much of it there is, and how large it is, `clock` seconds in.
    fn at(&self, clock: f64) -> [f32; 4] {
        let u = ((clock - self.starts) / FLIGHT).clamp(0.0, 1.0) as f32;
        let u = 1.0 - (1.0 - u).powi(3);
        std::array::from_fn(|i| self.from[i] + (self.to[i] - self.from[i]) * u)
    }

    fn set(&self, [x, y, opacity, scale]: [f32; 4]) {
        self.offset.set([x, y]);
        self.opacity.set(opacity);
        self.scale.set(scale);
    }
}

/// Where the files on screen are, and the words among them.
#[derive(Default)]
pub struct Grid {
    /// How many files that go back there is no room for, and where it says so.
    pub more: Option<(usize, [f32; 2])>,
    /// The files that can't go back, below the ones that do.
    pub cant: Option<Cant>,
    /// How many files at the top have nothing happen to them, and the height where it says so.
    pub rest: Option<(usize, f32)>,
}

pub struct Cant {
    pub count: usize,
    /// Why, if it is the same for all of them.
    pub why: Option<String>,
    /// The height of the line above them.
    pub y: f32,
    pub more: Option<(usize, [f32; 2])>,
}

/// Every file that goes back or can't, when there are too many to draw.
#[derive(Default)]
pub struct List {
    pub open: HashSet<String>,
    pub lines: Vec<Line>,
    /// Changes with the lines.
    pub version: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    /// A folder that files come back from, and how many.
    Folder(String, usize),
    File(usize),
    /// Why the files below can't go back, and how many they are.
    Why(String, usize),
}

/// The page that looks back.
pub struct Back {
    pub folder: PathBuf,
    /// Which reading of the folder's past is the latest.
    pub request: u64,
    /// Nothing until it has been read.
    pub rewind: Option<Rewind>,
    /// The chosen moment: the number of changes that stay. All of them is now.
    pub at: usize,
    pub items: Vec<Item>,
    /// The folders that files are in at some moment, the fullest first.
    pub folders: Vec<String>,
    /// The width and height of the room for folders and files.
    pub size: (f32, f32),
    pub tiles: Vec<Tile>,
    /// The items in the order they are shown, which holds for every moment.
    order: Vec<usize>,
    /// How many files are in each folder at the chosen moment.
    pub counts: HashMap<String, usize>,
    /// How many files go back to the chosen moment, and how many can't.
    pub goes: (usize, usize),
    pub grid: Grid,
    /// The full list, while it is open.
    pub list: Option<List>,
    /// Tiles have somewhere to go.
    pub moving: bool,
}

/// The folder that a path is in, or nothing at the top.
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// Files that were thrown away.
pub const TRASH: &str = "\0trash";

impl Back {
    pub fn new(folder: PathBuf, request: u64) -> Self {
        Back {
            folder,
            request,
            rewind: None,
            at: 0,
            items: Vec::new(),
            folders: Vec::new(),
            size: (0.0, 0.0),
            tiles: Vec::new(),
            order: Vec::new(),
            counts: HashMap::new(),
            goes: (0, 0),
            grid: Grid::default(),
            list: None,
            moving: false,
        }
    }

    /// The moments, and now.
    pub fn moments(&self) -> usize {
        self.rewind.as_ref().map_or(0, |rewind| rewind.stops.len())
    }

    pub fn is_now(&self) -> bool {
        self.at >= self.moments()
    }

    /// The folder was read. A moment that was chosen stays the same, if there is one still.
    pub fn show(&mut self, rewind: Rewind) {
        let was_now = self.rewind.is_none() || self.is_now();
        let chosen = self.rewind.as_ref().and_then(|old| old.stops.get(self.at)).map(|stop| stop.at);
        let same = chosen.and_then(|at| rewind.stops.iter().position(|stop| stop.at == at));
        self.at = same.filter(|_| !was_now).unwrap_or(rewind.stops.len());

        let mut items = Vec::new();
        for (i, file) in rewind.files.iter().enumerate() {
            let newest = (0..rewind.stops.len()).rev().find(|at| file.at(*at) != Then::Untouched).unwrap_or(0);
            let path = if file.put.is_empty() { PathBuf::new() } else { self.folder.join(&file.put) };
            let gone = !file.put.is_empty() && !path.exists();
            items.push(Item { path, folder: file.folder, gone, newest, source: Source::Moved(i) });
        }
        items.extend(rewind.loose.iter().enumerate().map(|(i, file)| Item {
            path: self.folder.join(&file.name),
            folder: false,
            gone: false,
            newest: 0,
            source: Source::Loose(i),
        }));

        let mut folders: BTreeMap<&str, usize> = BTreeMap::new();
        for file in &rewind.files {
            let now = if file.put.is_empty() { TRASH } else { parent(&file.put) };
            if !now.is_empty() {
                *folders.entry(now).or_default() += 1;
            }
            for at in 0..rewind.stops.len() {
                if let Then::Back(to) = file.at(at)
                    && !parent(to).is_empty()
                {
                    folders.entry(parent(to)).or_default();
                }
            }
        }
        let mut folders: Vec<_> = folders.into_iter().collect();
        folders.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        self.folders = folders.into_iter().map(|(name, _)| name.to_owned()).collect();

        self.items = items;
        self.rewind = Some(rewind);
        self.order = (0..self.items.len()).collect();
        let mut order = std::mem::take(&mut self.order);
        order.sort_by_cached_key(|&i| {
            let item = &self.items[i];
            let name = self.there(i, 0).map_or_else(String::new, |there| there.name.to_lowercase());
            (std::cmp::Reverse(item.newest), name)
        });
        self.order = order;
        self.count();
        // The items are others now.
        self.tiles.clear();
    }

    pub fn there(&self, item: usize, at: usize) -> Option<There<'_>> {
        let rewind = self.rewind.as_ref()?;
        let there = |within, name, stays, later| Some(There { within, name, stays, later });
        match self.items.get(item)?.source {
            Source::Loose(i) => {
                let file = &rewind.loose[i];
                let later = rewind.stops.get(at).is_some_and(|stop| file.since > stop.at.as_second());
                there("", &file.name, None, later)
            }
            Source::Moved(i) => {
                let file = &rewind.files[i];
                match file.at(at) {
                    Then::Untouched if file.put.is_empty() => there(TRASH, "", None, false),
                    // Not in any folder any more, so it is counted nowhere.
                    Then::Untouched if self.items[item].gone => None,
                    Then::Untouched => there(parent(&file.put), file_name(&file.put), None, false),
                    Then::Back(to) => there(parent(to), file_name(to), None, false),
                    Then::Stays { was, why } => there("", file_name(was), Some(why), false),
                }
            }
        }
    }

    /// Takes stock of the chosen moment.
    pub fn count(&mut self) {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for i in 0..self.items.len() {
            if let Some(there) = self.there(i, self.at).filter(|there| !there.within.is_empty()) {
                match counts.get_mut(there.within) {
                    Some(count) => *count += 1,
                    None => _ = counts.insert(there.within.to_owned(), 1),
                }
            }
        }
        self.counts = counts;
        self.goes = self.rewind.as_ref().map_or((0, 0), |rewind| rewind.counts(self.at));
    }

    /// The files at the top of the folder then, in the order they are shown: the last to move first. So going
    /// further back only adds to the end, and little that is on screen has to make way.
    pub fn files(&self, at: usize) -> Vec<usize> {
        let here = |&i: &usize| self.there(i, at).is_some_and(|there| there.within.is_empty());
        self.order.iter().copied().filter(here).collect()
    }

    /// What the chosen moment does to a file, if it moves it or would.
    fn step(&self, item: usize) -> Option<Then<'_>> {
        let Source::Moved(i) = self.items.get(item)?.source else { return None };
        Some(self.rewind.as_ref()?.files[i].at(self.at)).filter(|then| *then != Then::Untouched)
    }

    /// Opens the full list, or closes it.
    pub fn show_all(&mut self, open: bool) {
        self.list = open.then(List::default);
        self.fill_list();
        // A single folder has nothing to choose between.
        let Some(list) = &mut self.list else { return };
        let mut folders = list.lines.iter().filter_map(|line| match line {
            Line::Folder(name, _) => Some(name.clone()),
            _ => None,
        });
        if let (Some(only), None) = (folders.next(), folders.next()) {
            list.open.insert(only);
            self.fill_list();
        }
    }

    pub fn toggle_folder(&mut self, name: &str) {
        let Some(list) = &mut self.list else { return };
        if !list.open.remove(name) {
            list.open.insert(name.to_owned());
        }
        self.fill_list();
    }

    /// The folder that a file is in now, which it would come back from.
    pub fn now_in(&self, item: usize) -> &str {
        match (self.items.get(item).map(|item| item.source), &self.rewind) {
            (Some(Source::Moved(i)), Some(rewind)) if rewind.files[i].put.is_empty() => TRASH,
            (Some(Source::Moved(i)), Some(rewind)) => parent(&rewind.files[i].put),
            _ => "",
        }
    }

    fn fill_list(&mut self) {
        let Some(mut list) = self.list.take() else { return };
        let mut from: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut stays: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for &i in &self.order {
            match self.step(i) {
                Some(Then::Stays { why, .. }) => stays.entry(why).or_default().push(i),
                Some(_) => from.entry(self.now_in(i)).or_default().push(i),
                None => {}
            }
        }
        let mut lines = Vec::new();
        // As on the shelf, and then those that were only renamed.
        for folder in self.folders.iter().map(String::as_str).chain([""]) {
            let Some(files) = from.remove(folder) else { continue };
            lines.push(Line::Folder(folder.to_owned(), files.len()));
            if list.open.contains(folder) {
                lines.extend(files.into_iter().map(Line::File));
            }
        }
        for (why, files) in stays {
            lines.push(Line::Why(why.to_owned(), files.len()));
            lines.extend(files.into_iter().map(Line::File));
        }
        list.version += 1;
        list.lines = lines;
        // With nothing to list, there is nothing to see.
        self.list = Some(list).filter(|list| !list.lines.is_empty());
    }

    /// How many folders there is room for. The last place says how many more there are.
    pub fn shelf(&self) -> usize {
        let room = ((self.size.0 - 2.0 * MARGIN) / FOLDER.0).max(1.0) as usize;
        if self.folders.len() > room { room - 1 } else { self.folders.len() }
    }

    fn columns(&self) -> usize {
        ((self.size.0 - 2.0 * MARGIN) / TILE.0).max(1.0) as usize
    }

    /// The place of the file with this number among those that start at `top`.
    fn slot(&self, n: usize, top: f32) -> [f32; 2] {
        let columns = self.columns();
        let left = MARGIN.max((self.size.0 - columns as f32 * TILE.0) / 2.0);
        [left + (n % columns) as f32 * TILE.0, top + (n / columns) as f32 * TILE.1]
    }

    /// Puts the files that go back first, then those that can't. Returns each one's place.
    fn lay_out(&mut self) -> Vec<(usize, [f32; 2])> {
        let (mut comes, mut cant, mut rest) = (Vec::new(), Vec::new(), 0);
        for i in self.files(self.at) {
            match self.step(i) {
                Some(Then::Stays { why, .. }) => cant.push((why.to_owned(), i)),
                Some(_) => comes.push(i),
                None => rest += 1,
            }
        }
        // The same reasons next to each other.
        cant.sort_by(|a, b| a.0.cmp(&b.0));
        let why = cant.first().filter(|first| cant.last().is_some_and(|last| last.0 == first.0));
        let why = why.map(|(why, _)| why.clone());
        let cant: Vec<usize> = cant.into_iter().map(|(_, i)| i).collect();

        let columns = self.columns();
        let words = [rest, cant.len()].iter().filter(|count| **count > 0).count() as f32 * HEAD;
        let lines = ((self.size.1 - FILES_TOP - words) / TILE.1).max(1.0) as usize;
        let (above, below) = (comes.len().div_ceil(columns), cant.len().div_ceil(columns));
        // Those that go back have the room first, but a line stays for the others.
        let below = match comes.is_empty() {
            true => below.min(lines),
            false => below.min(lines.saturating_sub(above).max(1)).min(lines - 1),
        };
        let above = above.min(lines - below);
        // The last place says how many don't fit.
        let fit = |count: usize, lines: usize| match lines * columns {
            room if count > room => room.saturating_sub(1),
            _ => count,
        };

        let mut places = Vec::new();
        let shown = fit(comes.len(), above);
        places.extend(comes.iter().take(shown).enumerate().map(|(n, &i)| (i, self.slot(n, FILES_TOP))));
        let more = (shown < comes.len()).then(|| (comes.len() - shown, self.slot(shown, FILES_TOP)));
        let mut end = FILES_TOP + above as f32 * TILE.1;

        let cant = (!cant.is_empty()).then(|| {
            let y = end;
            let top = y + HEAD;
            let shown = fit(cant.len(), below);
            places.extend(cant.iter().take(shown).enumerate().map(|(n, &i)| (i, self.slot(n, top))));
            // Without a line for them, only the words above are there.
            let more = (below > 0 && shown < cant.len()).then(|| (cant.len() - shown, self.slot(shown, top)));
            end = top + below as f32 * TILE.1;
            Cant { count: cant.len(), why, y, more }
        });
        // Alone on the page, it isn't pressed against the line.
        let rest = (rest > 0).then_some((rest, if end > FILES_TOP { end } else { FILES_TOP + HEAD }));
        self.grid = Grid { more, cant, rest };
        places
    }

    /// Where a file is when it is in a folder, seen as a tile that shrank into it.
    fn mouth(&self, folder: &str) -> [f32; 4] {
        let shelf = self.shelf();
        let n = self.folders.iter().position(|name| name == folder).unwrap_or(shelf).min(shelf);
        let left = self.shelf_left();
        [left + n as f32 * FOLDER.0 + (FOLDER.0 - TILE.0) / 2.0, -10.0, 0.0, 0.35]
    }

    pub fn shelf_left(&self) -> f32 {
        let shown = self.shelf() + usize::from(self.shelf() < self.folders.len());
        MARGIN.max((self.size.0 - shown as f32 * FOLDER.0) / 2.0)
    }

    /// Sends every file on screen where it is at the chosen moment, from where it was at `before`.
    /// Without `clock` they are there at once.
    pub fn arrange(&mut self, before: usize, clock: Option<f64>) {
        if self.rewind.is_none() || self.size.0 <= 0.0 {
            return;
        }
        self.count();
        self.fill_list();
        let files = self.lay_out();
        let places: HashSet<usize> = files.iter().map(|(i, _)| *i).collect();

        let now = clock.unwrap_or(0.0);
        let mut old: HashMap<usize, Tile> = self.tiles.drain(..).map(|tile| (tile.item, tile)).collect();
        let mut tiles = Vec::new();
        let mut moved = 0;
        let mut next = |from: [f32; 4], to: [f32; 4]| {
            if from == to {
                return now;
            }
            moved += 1;
            now + (NEXT * f64::from(moved - 1)).min(SPREAD)
        };
        for &(item, [x, y]) in &files {
            let later = self.there(item, self.at).is_some_and(|there| there.later);
            let to = [x, y, if later { 0.35 } else { 1.0 }, 1.0];
            let tile = old.remove(&item);
            let from = match &tile {
                Some(tile) => tile.at(now),
                None if tiles.is_empty() && clock.is_none() => to,
                None => match self.there(item, before) {
                    Some(there) if !there.within.is_empty() => self.mouth(there.within),
                    // It wasn't on screen for want of room.
                    _ => [to[0], to[1], 0.0, 0.8],
                },
            };
            let from = if clock.is_none() { to } else { from };
            let starts = next(from, to);
            tiles.push(Tile::between(item, from, to, starts, tile));
        }
        // What was on screen goes into its folder, or out of sight.
        for (item, tile) in old {
            let from = tile.at(now);
            let to = match self.there(item, self.at) {
                Some(there) if !there.within.is_empty() => self.mouth(there.within),
                _ => [from[0], from[1], 0.0, 0.8],
            };
            if clock.is_none() || from[2] <= 0.0 || places.contains(&item) {
                continue;
            }
            let starts = next(from, to);
            tiles.push(Tile::between(item, from, to, starts, Some(tile)));
        }
        tiles.sort_by_key(|tile| tile.item);
        for tile in &tiles {
            tile.set(tile.at(now));
        }
        self.tiles = tiles;
        self.moving = clock.is_some() && moved > 0;
    }

    /// Moves the tiles on. Returns whether some are gone, so that the page is drawn again.
    pub fn tick(&mut self, clock: f64) -> bool {
        for tile in &self.tiles {
            tile.set(tile.at(clock));
        }
        let done = |tile: &Tile| clock >= tile.starts + FLIGHT;
        if !self.tiles.iter().all(done) {
            return false;
        }
        self.moving = false;
        let before = self.tiles.len();
        self.tiles.retain(|tile| tile.to[2] > 0.0);
        self.tiles.len() != before
    }

    /// Whether files are on their way into or out of this folder.
    pub fn is_busy(&self, folder: &str) -> bool {
        let into = self.moving.then(|| self.mouth(folder));
        into.is_some_and(|mouth| self.tiles.iter().any(|tile| tile.from == mouth || tile.to == mouth))
    }

    pub fn path_of(&self, item: usize) -> Option<&Path> {
        self.items.get(item).map(|item| item.path.as_path()).filter(|path| !path.as_os_str().is_empty())
    }
}

impl Tile {
    fn between(item: usize, from: [f32; 4], to: [f32; 4], starts: f64, old: Option<Tile>) -> Tile {
        match old {
            Some(old) => Tile { from, to, starts, ..old },
            None => {
                let (offset, opacity, scale) = (Live::new([0.0; 2]), Live::new(0.0), Live::new(1.0));
                Tile { item, from, to, starts, offset, opacity, scale }
            }
        }
    }
}
