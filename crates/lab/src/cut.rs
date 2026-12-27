//! The cut's data: a vertical section of the world along a line, made of the game's own columns.

use atlas_voxel::{size::VOXEL, Material};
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
}

/// A section made.
pub struct Cut {
    pub from: Vec2,
    pub to: Vec2,
    pub across: usize,
    pub down: usize,
    /// The heights it shows.
    pub low: f32,
    pub high: f32,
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
    let CutAsk { gen, from, to, across, down, deep } = ask;
    let (across, down) = (*across, *down);
    if across == 0 || down == 0 {
        return;
    }
    let at: Vec<Vec2> = (0..across).map(|i| from.lerp(*to, (i as f32 + 0.5) / across as f32)).collect();
    let Some(ground) = turn.share(across.div_ceil(64), |i| cells(gen, &at[i * 64..across.min(i * 64 + 64)])) else { return };
    let ground = ground.concat();
    let (min, max) = ground.iter().fold((f32::MAX, f32::MIN), |(lo, hi), c| (lo.min(c.height), hi.max(c.height)));
    let room = ((max - min) * 0.1).max(12.0);
    let (low, high) = (if *deep { DEEP_FLOOR - 6.0 } else { min - room - 8.0 }, max + room);
    for by in [COARSE, 1] {
        let columns = turn.share(across.div_ceil(by), |i| column(gen, at[(i * by + by / 2).min(across - 1)], low, high, down));
        let Some(columns) = columns else { return };
        let rock = (0..down).flat_map(|row| (0..across).map(move |i| (i, row))).map(|(i, row)| columns[i / by][row]).collect();
        turn.give(Cut { from: *from, to: *to, across, down, low, high, ground: ground.clone(), rock });
    }
}

/// What the game has at `down` heights, from `high` to `low`, over the sample nearest to `at`.
fn column(gen: &WorldGen, at: Vec2, low: f32, high: f32, down: usize) -> Vec<Material> {
    let sample = (at / VOXEL).round().as_ivec2();
    let level = |row: usize| (height(low, high, down, row) / VOXEL).round() as i32;
    let (bottom, top) = (level(down - 1), level(0));
    // Eight columns take the quick way, which one by itself doesn't (`fill.rs`).
    let columns = gen.columns(sample - IVec2::Y * 4, 1, [1, 8]);
    let ny = (top - bottom) as usize + 1;
    let block = gen.fill(&columns, bottom, ny);
    (0..down)
        .map(|row| {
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
        worker.ask(CutAsk { gen: gen.clone(), from: Vec2::new(1400.0, 1200.0), to: Vec2::new(1600.0, 1210.0), across: 200, down: 300, deep: true });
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
}
