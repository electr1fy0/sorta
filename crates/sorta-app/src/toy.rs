//! Something to play with when every file is in its place: the papers in the folder of "All sorted" can be
//! flicked out with the pointer, and they find their way back. `view/drawings.rs` draws it.

use std::f32::consts::TAU;

/// The papers in the folder.
pub const PAPERS: usize = 6;
/// The size of what the pointer plays in.
pub const AREA: (f32, f32) = (320.0, 168.0);
/// How near the pointer has to come.
const REACH: f32 = 30.0;
/// For how long a flicked paper is loose, before it is tidied away.
const LOOSE: f32 = 0.55;

#[derive(Clone, Copy, Default)]
pub struct Paper {
    /// How far it is from its place in the folder.
    pub at: [f32; 2],
    speed: [f32; 2],
    pub turn: f32,
    spin: f32,
    loose: f32,
}

#[derive(Default)]
pub struct Toy {
    pub papers: [Paper; PAPERS],
    pointer: Option<[f32; 2]>,
    last: Option<f64>,
    moving: bool,
}

/// Where the middle of a paper is in its place, in the area.
pub fn home(i: usize) -> [f32; 2] {
    let fan = i as f32 - (PAPERS - 1) as f32 / 2.0;
    [AREA.0 / 2.0 + fan * 9.0, 88.0 + fan.abs() * 1.6]
}

/// How it lies there.
pub fn lie(i: usize) -> f32 {
    (i as f32 - (PAPERS - 1) as f32 / 2.0) * 0.085
}

impl Toy {
    pub fn is_moving(&self) -> bool {
        self.moving
    }

    /// The pointer is at this point of the area. Papers that it moves into go its way.
    pub fn brush(&mut self, x: f32, y: f32) {
        let before = self.pointer.replace([x, y]);
        let Some([from_x, from_y]) = before else { return };
        let (dx, dy) = (x - from_x, y - from_y);
        for (i, paper) in self.papers.iter_mut().enumerate() {
            let [home_x, home_y] = home(i);
            let (px, py) = (home_x + paper.at[0], home_y + paper.at[1]);
            let near = (px - x).hypot(py - y);
            if near > REACH || dx.hypot(dy) < 1.0 {
                continue;
            }
            let force = 1.0 - near / REACH * 0.5;
            // Each goes a little its own way, so that they scatter.
            let own = (i as f32 - 2.5) * 26.0;
            paper.speed[0] = (paper.speed[0] + dx * 9.0 * force + own).clamp(-420.0, 420.0);
            paper.speed[1] = (paper.speed[1] + dy * 9.0 * force - 40.0).clamp(-420.0, 420.0);
            paper.spin = (paper.spin + dx * 0.12 + (i as f32 - 2.5) * 0.4).clamp(-9.0, 9.0);
            paper.loose = LOOSE;
            self.moving = true;
        }
    }

    pub fn leave(&mut self) {
        self.pointer = None;
    }

    /// All of them jump out at once.
    pub fn shake(&mut self) {
        for (i, paper) in self.papers.iter_mut().enumerate() {
            let fan = i as f32 - (PAPERS - 1) as f32 / 2.0;
            paper.speed = [fan * 80.0, -250.0 - (i * 37 % 90) as f32];
            paper.spin = fan * 2.6;
            paper.loose = LOOSE;
        }
        self.moving = true;
    }

    /// Moves the papers on to `clock`.
    pub fn tick(&mut self, clock: f64) {
        let passed = self.last.map_or(1.0 / 60.0, |last| (clock - last) as f32).clamp(0.0, 1.0 / 20.0);
        self.last = Some(clock);
        let mut moving = false;
        for (i, paper) in self.papers.iter_mut().enumerate() {
            paper.loose = (paper.loose - passed).max(0.0);
            // Loose, it only slows down and falls a little. Then it is pulled home.
            let (pull, drag, fall) = if paper.loose > 0.0 { (0.0, 3.0, 260.0) } else { (130.0, 15.0, 0.0) };
            for axis in 0..2 {
                let fall = if axis == 1 { fall } else { 0.0 };
                paper.speed[axis] += (fall - pull * paper.at[axis] - drag * paper.speed[axis]) * passed;
                paper.at[axis] += paper.speed[axis] * passed;
            }
            // It doesn't leave the page.
            let [home_x, home_y] = home(i);
            paper.at[0] = paper.at[0].clamp(12.0 - home_x, AREA.0 - 12.0 - home_x);
            paper.at[1] = paper.at[1].clamp(16.0 - home_y, AREA.1 - 16.0 - home_y);
            // The nearest way back to how it lay.
            paper.turn -= (paper.turn / TAU).round() * TAU;
            paper.spin += (-pull * paper.turn - drag.max(2.0) * paper.spin) * passed;
            paper.turn += paper.spin * passed;
            let still = paper.at.iter().chain([&paper.turn]).all(|v| v.abs() < 0.15)
                && paper.speed.iter().chain([&paper.spin]).all(|v| v.abs() < 1.0);
            if still && paper.loose == 0.0 {
                *paper = Paper::default();
            } else {
                moving = true;
            }
        }
        self.moving = moving;
        if !moving {
            self.last = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flicked_papers_find_their_way_back() {
        let mut toy = Toy::default();
        let [x, y] = home(2);
        toy.brush(x - 20.0, y);
        assert!(!toy.is_moving());
        toy.brush(x, y);
        assert!(toy.is_moving());
        for round in 0..2 {
            let mut frames = 0;
            let mut far = 0.0_f32;
            while toy.is_moving() {
                frames += 1;
                toy.tick(f64::from(round * 1000 + frames) / 60.0);
                far = far.max(toy.papers.iter().map(|p| p.at[0].hypot(p.at[1])).fold(0.0, f32::max));
                assert!(frames < 300);
            }
            assert!(far > 10.0 && toy.papers.iter().all(|p| p.at == [0.0; 2] && p.turn == 0.0));
            toy.shake();
        }
    }
}
