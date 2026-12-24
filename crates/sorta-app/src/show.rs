//! What happens in the list right after a change. After a sort, small pictures of the files come in from the right,
//! around the names, and go into the folders of their lines. Extra copies slide into the file that is kept, and
//! new names take the place of the old ones. Then lines that are done fade, and the others glide to where the new
//! list has them.
//!
//! It starts when the files have changed, so nothing waits for it, and only files that really did take part.
//! [`Show::tick`] works out where everything is, and `view/show.rs` draws it.

use std::f32::consts::PI;

use rune::{Live, Pixels};

use crate::rows::GroupIcon;

/// The height of a line in the list of files.
pub const ROW_HEIGHT: f32 = 36.0;
/// Where the middle of the icon is, on the line of a folder.
const ICON: f32 = 86.0;
/// The same for the picture of a file, on a line with a checkbox and on one without.
const PICTURE: f32 = 94.0;
const PICTURE_ALONE: f32 = 70.0;
/// How far above the middle of a line the space between two lines is, where files pass the names.
const GAP: f32 = 18.0;
/// What a line has around the two names of a rename: padding, checkbox, picture, arrow and the space between them.
const AROUND_NAMES: f32 = 32.0 + 16.0 + 16.0 + 8.0 + 28.0 + 8.0 + 8.0 + 14.0 + 8.0;
/// From the end of the old name to the start of the new one.
const ARROW: f32 = 8.0 + 14.0 + 8.0;

/// How many files go into one place. The others are only counted.
pub const FILES: usize = 4;

// In seconds.
const FLIGHT: f64 = 0.4;
const NEXT_FILE: f64 = 0.05;
const NEXT_FOLDER: f64 = 0.025;
const NEW_NAME: f64 = 0.34;
const NEXT_NAME: f64 = 0.025;
/// Time to see the new names.
const READ: f64 = 0.25;
const FADE: f64 = 0.12;
const GLIDE: f64 = 0.24;
/// The new list comes in under the lines, which are in the same places by then.
const HAND_OVER: f64 = 0.1;
/// How long the lines wait for the new list, if reading the folder takes a while.
const PATIENCE: f64 = 1.0;
/// The new list has a place on the page after so many frames.
const LAID_OUT: usize = 2;

/// A line of the list, at a height on the page.
pub struct Line {
    /// The same in the old and the new list.
    pub key: String,
    pub content: Content,
    /// It is about a file that isn't in the list any more.
    gone: bool,
    /// Its picture is on its way on its own.
    pub flies: bool,
    /// Files come to it from the right.
    pub catches: bool,
    from: f32,
    to: Option<f32>,
    /// It is only in the new list.
    is_new: bool,
    pub offset: Live<[f32; 2]>,
    pub opacity: Live<f32>,
    /// Of its icon or picture.
    pub scale: Live<f32>,
}

pub enum Content {
    Folder {
        title: String,
        detail: String,
        hint: String,
        icon: GroupIcon,
        /// How many files it has to take.
        files: usize,
        ticked: Option<Ticked>,
        /// Its files are on the lines below.
        expanded: bool,
        /// A file is about to go in, or the last one just did.
        open: bool,
    },
    File {
        name: String,
        /// Why it stays.
        reason: String,
        ticked: Option<Ticked>,
        picture: Picture,
        end: End,
    },
    Rename {
        old: String,
        new: String,
        ticked: Ticked,
        picture: Picture,
        /// Only a file that got its name does something.
        turn: Option<Turn>,
    },
}

/// A new name on its way to the place of the old one.
pub struct Turn {
    /// Of the old name, and what else is only there before.
    pub old: Live<f32>,
    pub new: Live<[f32; 2]>,
}

/// What is at the end of a line.
#[derive(Clone, Copy, PartialEq)]
pub enum End {
    Nothing,
    Kept,
    AddRule,
}

/// What the checkbox of a line showed.
#[derive(Clone, Copy, PartialEq)]
pub enum Ticked {
    No,
    Partly,
    Yes,
}

/// A file, with its picture if there is one.
#[derive(Clone)]
pub struct Picture {
    pub file: String,
    pub pixels: Option<Pixels>,
}

/// Files that go to one line, each with the line it has itself, if that is on screen.
pub struct Trip {
    pub to: usize,
    pub files: Vec<(Picture, Option<usize>)>,
}

/// A file on its way to a line.
pub struct Card {
    pub picture: Picture,
    to: usize,
    path: Path,
    leaves: f64,
    pub offset: Live<[f32; 2]>,
    pub opacity: Live<f32>,
    pub scale: Live<f32>,
}

enum Path {
    /// From the right end of the same line, where the names of the files are. It passes over the title.
    Around(f32),
    /// From another line.
    Straight([f32; 2]),
}

pub struct Show {
    pub lines: Vec<Line>,
    pub cards: Vec<Card>,
    /// How far a new name goes.
    slide: f32,
    start: Option<f64>,
    /// When the new list was known and the lines began to move, in seconds after the start.
    turn: Option<f64>,
    handing_over: bool,
    /// Files come back out of the folders, after Undo. The lines are where they belong already.
    back: bool,
    /// How many the new list has been there for.
    frames: usize,
}

impl Line {
    pub fn new(key: String, y: f32, gone: bool, content: Content) -> Self {
        let (offset, opacity, scale) = (Live::new([0.0, y]), Live::new(1.0), Live::new(1.0));
        Line {
            key,
            content,
            gone,
            flies: false,
            catches: false,
            from: y,
            to: None,
            is_new: false,
            offset,
            opacity,
            scale,
        }
    }

    /// Where its icon or picture is.
    fn middle(&self) -> f32 {
        match &self.content {
            Content::Folder { .. } => ICON,
            Content::File { ticked: None, .. } => PICTURE_ALONE,
            _ => PICTURE,
        }
    }

    /// About where the words of a folder end. There is no need to know it better.
    fn words_end(&self) -> f32 {
        let Content::Folder { title, detail, .. } = &self.content else { return self.middle() };
        let title = (title.chars().count() as f32 * 7.5).min(260.0);
        ICON + 22.0 + title + 8.0 + detail.chars().count() as f32 * 6.5
    }
}

impl Show {
    /// `width` is that of the page with the list.
    pub fn new(mut lines: Vec<Line>, trips: Vec<Trip>, width: f32) -> Option<Self> {
        let mut cards = Vec::new();
        // One column for all, unless a title is longer.
        let right = |line: &Line| (line.words_end() + 36.0).max(ICON + 190.0);
        for (nth, Trip { to, files }) in trips.into_iter().filter(|trip| !trip.files.is_empty()).enumerate() {
            for (i, (picture, own)) in files.into_iter().take(FILES).enumerate() {
                let path = match own {
                    Some(own) => {
                        lines[own].flies = true;
                        Path::Straight([lines[own].middle(), lines[own].from])
                    }
                    None => {
                        lines[to].catches = true;
                        Path::Around(right(&lines[to]) + 30.0 * i as f32)
                    }
                };
                cards.push(Card {
                    picture,
                    to,
                    path,
                    leaves: 0.06 + NEXT_FOLDER * nth.min(6) as f64 + NEXT_FILE * i as f64,
                    offset: Live::new([0.0; 2]),
                    opacity: Live::new(0.0),
                    scale: Live::new(1.0),
                });
            }
        }
        let slide = (width - AROUND_NAMES).max(0.0) / 2.0 + ARROW;
        let show = Show { lines, cards, slide, start: None, turn: None, handing_over: false, back: false, frames: 0 };
        (!show.cards.is_empty() || show.names() > 0).then_some(show)
    }

    /// The same files on their way out of the folders again, over a list that is read already.
    pub fn back(lines: Vec<Line>, trips: Vec<Trip>, width: f32) -> Option<Self> {
        Some(Show { back: true, ..Self::new(lines, trips, width)? })
    }

    /// How many new names there are to see.
    fn names(&self) -> usize {
        self.lines.iter().filter(|line| matches!(line.content, Content::Rename { turn: Some(_), .. })).count()
    }

    /// When every file is in and every name has turned.
    fn done(&self) -> f64 {
        let files = self.cards.iter().map(|card| card.leaves + FLIGHT).fold(0.0, f64::max);
        match self.names() {
            0 => files,
            names => files.max(NEXT_NAME * (names - 1).min(14) as f64 + NEW_NAME + READ),
        }
    }

    /// How long it takes if the new list is there in time.
    #[cfg(test)]
    pub fn duration(&self) -> f64 {
        if self.back { self.done() + HAND_OVER } else { self.done() + FADE + GLIDE + HAND_OVER }
    }

    /// How long the lines glide. With nothing left, the page comes in at once.
    fn glide(&self) -> f64 {
        if self.lines.iter().any(|line| line.to.is_some()) { GLIDE } else { 0.0 }
    }

    /// Whether it has begun, which it does at the first tick.
    pub fn is_on(&self) -> bool {
        self.start.is_some()
    }

    /// Whether the new list can come in.
    pub fn is_handing_over(&self) -> bool {
        self.handing_over
    }

    /// Whether it is time for [`Show::turn_to`]. It must hear at each tick whether the folder has been read.
    pub fn wants_new_list(&mut self, clock: f64, is_read: bool) -> bool {
        self.frames = if is_read { self.frames + 1 } else { 0 };
        !self.back
            && self.turn.is_none()
            && self.frames > LAID_OUT
            && self.start.is_some_and(|start| clock - start >= self.done())
    }

    /// Whether the new list still isn't there, although it should be.
    pub fn is_tired_of_waiting(&self, clock: f64) -> bool {
        let waiting = !self.back && self.turn.is_none();
        waiting && self.start.is_some_and(|start| clock - start >= self.done() + PATIENCE)
    }

    pub fn is_over(&self, clock: f64) -> bool {
        let end = self.turn.map(|turn| turn + FADE + self.glide() + HAND_OVER);
        let end = if self.back { Some(self.done() + HAND_OVER) } else { end };
        self.start.zip(end).is_some_and(|(start, end)| clock - start >= end)
    }

    /// The lines of the new list that are on screen. What was there already goes to its new place.
    pub fn turn_to(&mut self, lines: Vec<Line>, clock: f64) {
        self.turn = self.start.map(|start| clock - start);
        // A line that wasn't on screen comes along with the one above it.
        let mut way = 0.0;
        for new in lines {
            match self.lines.iter_mut().find(|old| old.key == new.key && !old.gone) {
                Some(old) => {
                    old.to = Some(new.from);
                    way = old.from - new.from;
                    old.content = new.content;
                    old.catches = false;
                }
                None => {
                    new.opacity.set(0.0);
                    self.lines.push(Line { to: Some(new.from), from: new.from + way, is_new: true, ..new });
                }
            }
        }
    }

    /// Where a card is, `along` the way from its file to its folder, and how far it is up between two lines.
    fn along(&self, card: &Card, along: f32) -> ([f32; 2], f32) {
        let to = &self.lines[card.to];
        let to = [to.middle(), to.from];
        match card.path {
            Path::Around(from) => {
                let x = from + (to[0] - from) * along;
                // Up into the space between the lines before the words, and down at the icon.
                let up = ease(((from - x) / 34.0).clamp(0.0, 1.0));
                let down = ease(((x - to[0]) / 26.0).clamp(0.0, 1.0));
                ([x, to[1] - GAP * up * down], up)
            }
            Path::Straight(from) => ([from[0] + (to[0] - from[0]) * along, from[1] + (to[1] - from[1]) * along], 0.0),
        }
    }

    /// The way in, played backwards.
    fn tick_back(&mut self, t: f64) -> bool {
        for card in &self.cards {
            let u = part(t - card.leaves, FLIGHT);
            let (at, up) = self.along(card, 1.0 - ease(u));
            card.offset.set(at);
            let out = (u / 0.28).min(1.0);
            card.scale.set((1.0 - 0.25 * up) * (0.6 + 0.4 * out));
            // Beside the names it fades, and on its own line it stays.
            let gone = match card.path {
                Path::Around(_) => ((u - 0.75) / 0.25).max(0.0),
                Path::Straight(_) => 0.0,
            };
            card.opacity.set(out * (1.0 - gone));
        }
        let mut changed = false;
        for (n, line) in self.lines.iter_mut().enumerate() {
            line.offset.set([0.0, line.from]);
            line.opacity.set(1.0);
            let mut opens = false;
            let mut kick = 0.0_f32;
            for leaves in self.cards.iter().filter(|card| card.to == n).map(|card| card.leaves) {
                opens |= (leaves - 0.06..leaves + 0.14).contains(&t);
                kick = kick.max((PI * part(t - leaves, 0.16)).sin());
            }
            line.scale.set(1.0 + 0.12 * kick);
            let Content::Folder { open, .. } = &mut line.content else { continue };
            changed |= opens != *open;
            *open = opens;
        }
        let handing_over = t >= self.done();
        changed |= handing_over != self.handing_over;
        self.handing_over = handing_over;
        changed
    }

    /// Moves everything to where it is at `clock`. Returns whether something has to be drawn again, besides
    /// what moves.
    pub fn tick(&mut self, clock: f64) -> bool {
        let mut changed = self.start.is_none();
        let t = clock - *self.start.get_or_insert(clock);
        // Before the turn, this is before it all.
        let since = self.turn.map_or(-1.0, |turn| t - turn);
        if self.back {
            return self.tick_back(t) || changed;
        }

        for card in &self.cards {
            let u = part(t - card.leaves, FLIGHT);
            let along = ease(u);
            // It gets small only as it goes in.
            let into = part(t - card.leaves - FLIGHT * 0.72, FLIGHT * 0.28);
            let (at, up) = self.along(card, along);
            card.offset.set(at);
            let shown = match card.path {
                Path::Around(_) => part(t, 0.1),
                Path::Straight(_) => 1.0,
            };
            card.scale.set((1.0 - 0.25 * up) * (1.0 - 0.4 * into));
            card.opacity.set(shown * (1.0 - into * into));
        }
        let mut names = 0;
        for (n, line) in self.lines.iter_mut().enumerate() {
            let glide = ease(part(since - FADE, GLIDE));
            let y = line.to.map_or(line.from, |to| line.from + (to - line.from) * glide);
            line.offset.set([0.0, y]);
            line.opacity.set(match line.to {
                _ if line.gone => 1.0 - part(t, FADE),
                None => 1.0 - part(since, FADE),
                Some(_) if line.is_new => part(since - FADE, GLIDE),
                Some(_) => 1.0,
            });
            if let Content::Rename { turn: Some(turn), .. } = &line.content {
                let u = part(t - NEXT_NAME * names.min(14) as f64, NEW_NAME);
                names += 1;
                turn.old.set(1.0 - (u * 5.0).min(1.0));
                turn.new.set([-self.slide * ease(u), 0.0]);
            }
            let mut opens = false;
            let mut settled = 1.0_f32;
            for lands in self.cards.iter().filter(|card| card.to == n).map(|card| card.leaves + FLIGHT) {
                opens |= (lands - FLIGHT..lands).contains(&t);
                if t >= lands - 0.06 {
                    settled = settled.min(part(t - lands + 0.06, 0.16));
                }
            }
            // It gives a little under each of them.
            line.scale.set(1.0 + 0.12 * (PI * settled).sin());
            let Content::Folder { open, .. } = &mut line.content else { continue };
            changed |= opens != *open;
            *open = opens;
        }
        let handing_over = since >= FADE + self.glide();
        changed |= handing_over != self.handing_over;
        self.handing_over = handing_over;
        changed
    }
}

/// How much of `length` has passed, from 0 to 1.
fn part(t: f64, length: f64) -> f32 {
    (t / length).clamp(0.0, 1.0) as f32
}

/// Slow at both ends.
fn ease(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Picture {
        Picture { file: "a.pdf".into(), pixels: None }
    }

    fn line(key: &str, y: f32) -> Line {
        let content = Content::Folder {
            title: key.to_owned(),
            detail: String::new(),
            hint: String::new(),
            ticked: Some(Ticked::Yes),
            icon: GroupIcon::Folder,
            files: 1,
            expanded: false,
            open: false,
        };
        Line::new(key.to_owned(), y, false, content)
    }

    fn show(folders: usize, files: usize) -> Show {
        let lines = (0..folders).map(|i| line(&i.to_string(), i as f32 * ROW_HEIGHT)).collect();
        let trip = |to| Trip { to, files: (0..files).map(|_| (picture(), None)).collect() };
        Show::new(lines, (0..folders).map(trip).collect(), 700.0).unwrap()
    }

    #[test]
    fn it_is_short_for_any_number_of_files() {
        for (folders, files) in [(1, 1), (3, 1), (6, 170), (30, 40)] {
            let show = show(folders, files);
            assert!(show.duration() < 1.3, "{folders} folders, {}", show.duration());
            assert!(show.cards.len() <= folders * FILES);
        }
        assert!(Show::new(vec![line("a", 0.0)], Vec::new(), 700.0).is_none());
    }

    #[test]
    fn files_go_in_and_the_lines_end_where_the_new_list_has_them() {
        let mut show = show(3, 2);
        let (mut opened, mut frame) = (false, 0);
        while !show.is_over(5.0 + f64::from(frame) / 60.0) {
            let clock = 5.0 + f64::from(frame) / 60.0;
            if show.wants_new_list(clock, true) {
                show.turn_to(vec![line("2", 18.0), line("new", 54.0)], clock);
            }
            show.tick(clock);
            opened |= show.lines.iter().any(|line| matches!(line.content, Content::Folder { open: true, .. }));
            // Over the words, a file is in the space between the lines.
            for card in &show.cards {
                let [x, y] = card.offset.get();
                let folder = &show.lines[card.to];
                assert!(x < ICON + 26.0 || x > folder.words_end() || folder.from - y > GAP - 1.0);
            }
            frame += 1;
        }
        assert!(opened && frame < 75 && show.is_handing_over());
        assert!(show.cards.iter().all(|card| card.opacity.get() == 0.0));
        let ends: Vec<_> = show.lines.iter().map(|line| (line.offset.get()[1], line.opacity.get())).collect();
        assert_eq!(ends[..2].iter().map(|end| end.1).collect::<Vec<_>>(), [0.0, 0.0]);
        assert_eq!(ends[2..], [(18.0, 1.0), (54.0, 1.0)]);
    }

    #[test]
    fn after_undo_the_files_come_back_out() {
        let trip = Trip { to: 0, files: vec![(picture(), None), (picture(), None)] };
        let mut show = Show::back(vec![line("a", 18.0)], vec![trip], 700.0).unwrap();
        show.tick(0.0);
        show.tick(0.15);
        assert!(!show.is_over(0.15) && !show.wants_new_list(0.15, true) && show.cards[0].opacity.get() > 0.0);
        let early = show.cards[0].offset.get()[0];
        show.tick(0.35);
        assert!(show.cards[0].offset.get()[0] > early);
        show.tick(0.6);
        assert!(show.is_handing_over() && show.is_over(0.7) && !show.is_tired_of_waiting(9.0));
        assert!(show.cards.iter().all(|card| card.opacity.get() == 0.0));
    }

    #[test]
    fn a_new_name_takes_the_place_of_the_old_one() {
        let turn = Turn { old: Live::new(1.0), new: Live::new([0.0; 2]) };
        let (old, new) = ("a".to_owned(), "b".to_owned());
        let content = Content::Rename { old, new, ticked: Ticked::Yes, picture: picture(), turn: Some(turn) };
        let mut show = Show::new(vec![Line::new("a".into(), 18.0, false, content)], Vec::new(), 700.0).unwrap();
        show.tick(0.0);
        show.tick(0.5);
        let Content::Rename { turn: Some(turn), .. } = &show.lines[0].content else { panic!() };
        assert_eq!((turn.old.get(), turn.new.get()[0]), (0.0, -show.slide));
        assert!(show.lines[0].opacity.get() == 1.0 && !show.wants_new_list(0.5, true));
    }

    #[test]
    fn it_gives_up_on_a_list_that_takes_long() {
        let mut show = show(1, 1);
        show.tick(0.0);
        assert!(!show.is_tired_of_waiting(1.0) && show.is_tired_of_waiting(1.5) && !show.is_over(9.0));
    }
}
