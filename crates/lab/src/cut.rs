//! The cut's data: a vertical section of the world along a line, made of the game's own columns.

use atlas_voxel::Material;
use atlas_world::generator::{WorldGen, DEEP_FLOOR};
use bevy_math::{IVec2, Vec2};

use crate::{
    map::{cells, Cell},
    work::Turn,
};

/// A section to make, `across` columns wide and `down` places high.
#[derive(Clone, Debug)]
pub struct CutAsk {
    pub gen: WorldGen,
    pub from: Vec2,
    pub to: Vec2,
    pub across: usize,
    pub down: usize,
    /// Down to the deepest caves, or no further than under the ground's lowest.
    pub deep: bool,
    /// A unit up as long as one across, about the middle of the ground; `deep` says nothing then.
    pub true_scale: bool,
}

/// The lowest heights sampled: under them is nothing to see.
pub const BOTTOM: f32 = DEEP_FLOOR - 6.0;
/// The heights sampled over the highest ground.
const OVER: f32 = 24.0;

/// A section made.
pub struct Cut {
    pub from: Vec2,
    pub to: Vec2,
    pub across: usize,
    pub down: usize,
    /// The heights it shows.
    pub low: f32,
    pub high: f32,
    pub true_scale: bool,
    /// The ground at each column.
    pub ground: Vec<Cell>,
    /// What is at each place, row by row from the top; `Air` is open.
    pub rock: Vec<Material>,
}

impl Cut {
    /// Where the column `i` stands.
    pub fn place(&self, i: usize) -> Vec2 {
        self.from.lerp(self.to, (i as f32 + 0.5) / self.across as f32)
    }

    pub fn height(&self, row: usize) -> f32 {
        height(self.low, self.high, self.down, row)
    }
}

fn height(low: f32, high: f32, down: usize, row: usize) -> f32 {
    high - (row as f32 + 0.5) / down as f32 * (high - low)
}

/// The coarse section that comes first: every so many columns.
const COARSE: usize = 8;

pub fn make(ask: &CutAsk, turn: &Turn<Cut>) {
    let CutAsk { gen, from, to, across, down, deep, true_scale } = ask;
    let (across, down) = (*across, *down);
    if across == 0 || down == 0 {
        return;
    }
    let at: Vec<Vec2> = (0..across).map(|i| from.lerp(*to, (i as f32 + 0.5) / across as f32)).collect();
    let Some(ground) = turn.share(across.div_ceil(64), |i| cells(gen, &at[i * 64..across.min(i * 64 + 64)])) else { return };
    let ground = ground.concat();
    let (min, max) = ground.iter().fold((f32::MAX, f32::MIN), |(lo, hi), c| (lo.min(c.height), hi.max(c.height)));
    let room = ((max - min) * 0.1).max(12.0);
    let (low, high) = if *true_scale {
        let half = 0.5 * from.distance(*to) / across as f32 * down as f32;
        ((min + max) / 2.0 - half, (min + max) / 2.0 + half)
    } else {
        (if *deep { BOTTOM } else { min - room - 8.0 }, max + room)
    };
    // (Zoomed far out the section is mostly sky and nothing, which no column is filled for.)
    let sampled = [BOTTOM.floor() as i32, (max + OVER).ceil() as i32];
    for by in [COARSE, 1] {
        let columns = turn.share(across.div_ceil(by), |i| column(gen, at[(i * by + by / 2).min(across - 1)], low, high, down, sampled));
        let Some(columns) = columns else { return };
        let rock = (0..down).flat_map(|row| (0..across).map(move |i| (i, row))).map(|(i, row)| columns[i / by][row]).collect();
        turn.give(Cut { from: *from, to: *to, across, down, low, high, true_scale: *true_scale, ground: ground.clone(), rock });
    }
}

/// What the game has at `down` heights, from `high` to `low`, over the sample nearest to `at`;
/// `Air` at those outside `sampled`.
fn column(gen: &WorldGen, at: Vec2, low: f32, high: f32, down: usize, sampled: [i32; 2]) -> Vec<Material> {
    let sample = at.round().as_ivec2();
    let level = |row: usize| height(low, high, down, row).round() as i32;
    let (bottom, top) = (level(down - 1).max(sampled[0]), level(0).min(sampled[1]));
    if top < bottom {
        return vec![Material::Air; down];
    }
    // Eight columns take the quick way, which one by itself doesn't (`fill.rs`).
    let columns = gen.columns(sample - IVec2::Y * 4, 1, [1, 8]);
    let ny = (top - bottom) as usize + 1;
    let block = gen.fill(&columns, bottom, ny);
    (0..down)
        .map(|row| {
            if !(bottom..=top).contains(&level(row)) {
                return Material::Air;
            }
            let s = block[(level(row) - bottom) as usize + ny * 4];
            if s.is_solid() { s.material() } else { Material::Air }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::{last, Worker};

    #[test]
    fn a_cut_shows_the_games_samples() {
        let gen = WorldGen::default();
        let worker = Worker::new(|| (), make);
        worker.ask(CutAsk { gen: gen.clone(), from: Vec2::new(1400.0, 1200.0), to: Vec2::new(1600.0, 1210.0), across: 200, down: 300, deep: true, true_scale: false });
        let cut = last(&worker);
        let mut open = 0;
        for i in (0..200).step_by(7) {
            let at = cut.place(i).round().as_ivec2();
            let columns = gen.columns(at, 1, [1, 1]);
            for row in (0..300).step_by(3) {
                let sample = gen.fill(&columns, cut.height(row).round() as i32, 1)[0];
                let expected = if sample.is_solid() { sample.material() } else { Material::Air };
                assert_eq!(cut.rock[i + 200 * row], expected, "column {i}, {} up", cut.height(row));
                open += (!sample.is_solid() && cut.height(row) < cut.ground[i].height - 5.0) as usize;
            }
        }
        assert!(open > 10, "no cave in the cut: {open}");
    }

    #[test]
    fn a_cut_at_true_scale_is_as_high_as_it_is_wide() {
        let gen = WorldGen::default();
        let worker = Worker::new(|| (), make);
        // Close up, and as far out as the map goes: 250 units a column.
        for (long, deep) in [(100.0, true), (100.0, false), (200.0 * 250.0, true)] {
            let (from, to) = (Vec2::new(4000.0, 3000.0), Vec2::new(4000.0 + long, 3000.0));
            worker.ask(CutAsk { gen: gen.clone(), from, to, across: 200, down: 80, deep, true_scale: true });
            let cut = last(&worker);
            let unit = long / 200.0;
            assert!((cut.height(0) - cut.height(1) - unit).abs() < 0.01, "{} a row, {unit} a column", cut.height(0) - cut.height(1));
            let (min, max) = cut.ground.iter().fold((f32::MAX, f32::MIN), |(lo, hi), c| (lo.min(c.height), hi.max(c.height)));
            assert!(((cut.low + cut.high) / 2.0 - (min + max) / 2.0).abs() < 0.1, "{} to {} about ground {min} to {max}", cut.low, cut.high);
            for row in 0..80 {
                let y = cut.height(row);
                if y > max + OVER + 1.0 || y < BOTTOM - 1.0 {
                    assert!(cut.rock[200 * row..][..200].iter().all(|m| *m == Material::Air), "something {y} up");
                }
            }
        }
    }
}
