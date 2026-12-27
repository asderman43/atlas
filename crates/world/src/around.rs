//! What lies round a chunk, for the light that crosses its borders: sky light and torch light,
//! which the graphics card spreads (`docs/plans/graphics/lighting.md`, "Light across chunk
//! borders, and torches"). Pure.
//!
//! Light loses a level a unit, of [`FULL`], so what is farther than [`REACH`] samples from a chunk
//! can't light it. [`Around`] says where the samples of that region ([`SIDE`]³) are to be had: from
//! the chunks that are [`Known`], and by the generator's height ([`Ground`]) where none is. And it
//! says which columns have open sky over the region: a sample has full sky light if all above it
//! is open, however high.
//!
//! Chunks of levels 0 and 1 only; coarser ones count as not known.

mod gaps;
mod ground;
mod known;
#[cfg(test)]
mod tests;

use bevy_math::prelude::*;

use crate::{light::FULL, lod::NodeKey, terrain::STRIDE};
use atlas_voxel::APRON;

pub use gaps::comes_in;
pub use ground::{Ground, Heights, LATTICE};
pub use known::{Known, Shape, What};

/// The coarsest level whose light crosses borders.
pub const LEVEL: u8 = 1;

/// Samples of the region beyond the chunk's buffer on each side, and all along an axis: whole
/// words of bits.
pub const REACH: i32 = 16;
pub const SIDE: usize = 96;

/// Half chunks the region meets along an axis: the upper half of the one before, the chunk's own
/// two, the lower half of the next. Chunks of the next level, finer or coarser, fit them whole.
pub const HALVES: usize = 4;
const HALF: i32 = STRIDE as i32 / 2;
/// The first sample of the first half, in the chunk's buffer.
const FIRST: i32 = APRON as i32 - HALF;

/// Levels light loses from a sample to the next: one a unit, so that levels 0 and 1 look alike
/// where they meet. Levels 2 and up have light of their own chunk only, a level a sample.
pub fn loss(level: u8) -> u8 {
    if level == LEVEL { 2 } else { 1 }
}

const _: () = assert!(REACH > FULL as i32 - 1 && SIDE as i32 == 64 + 2 * REACH);

/// Where the samples of a half chunk are to be had.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// No chunk is known there: rock up to the generator's height.
    Height,
    /// All rock, or all air.
    All(bool),
    Chunk(NodeKey),
}

/// A bit a column of the region, by `x / 32 + 3 z`: open sky over it.
pub type Sky = [u32; SIDE / 32 * SIDE];

/// The halves of a chunk's region, a bit each, that another lies over.
pub fn halves_of(key: NodeKey, other: NodeKey) -> u64 {
    let half = |p: IVec3| (p - key.sample_origin()).div_euclid(IVec3::splat(key.step())) - FIRST;
    let (lo, hi) = (half(other.min()).div_euclid(IVec3::splat(HALF)), half(other.max() - 1).div_euclid(IVec3::splat(HALF)));
    let (lo, hi) = (lo.max(IVec3::ZERO), hi.min(IVec3::splat(HALVES as i32 - 1)));
    let mut out = 0;
    for z in lo.z..=hi.z {
        for y in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                out |= 1 << (x + 4 * (y + 4 * z));
            }
        }
    }
    out
}

/// What lies round a chunk.
#[derive(Clone, Debug)]
pub struct Around {
    pub key: NodeKey,
    /// By `x + 4 (y + 4 z)` in half chunks.
    pub sources: [Source; HALVES * HALVES * HALVES],
    pub sky: Sky,
    pub heights: Heights,
    /// The chunks it was worked out from, of those that matter, and what each was.
    pub saw: Vec<(NodeKey, u64)>,
}

impl Around {
    /// `minds`: the halves whose chunks matter,
    /// a bit each, and so are noted in `saw`; so are those over them.
    pub fn of(key: NodeKey, known: &Known, ground: &Ground, minds: u64) -> Around {
        let origin = key.sample_origin();
        let heights = ground.heights(key);
        let (mut saw, mut rest) = (Vec::new(), Vec::new());
        let mut sources = [Source::Height; HALVES * HALVES * HALVES];
        for (i, source) in sources.iter_mut().enumerate() {
            let half = IVec3::new((i % HALVES) as i32, (i / HALVES % HALVES) as i32, (i / HALVES / HALVES) as i32);
            let saw = if minds >> i & 1 == 1 { &mut saw } else { &mut rest };
            *source = known.at(origin + (half * HALF + FIRST) * key.step(), key.level, saw).map_or(Source::Height, |(key, what)| match what {
                What::All(solid) => Source::All(*solid),
                What::Shape(_) => Source::Chunk(key),
            });
        }
        let covered = covered(key, REACH + 64, -REACH..SIDE as i32 - REACH, known, &heights, minds, &mut saw);
        let sky = std::array::from_fn(|i| !(covered[i / 3] >> (32 * (i % 3))) as u32);
        Around { key, sources, sky, heights, saw }
    }

    /// Which columns have the sky, as one number.
    pub fn sky_number(&self) -> u64 {
        self.sky.iter().fold(0, |h, w| gaps::mixed(h ^ *w as u64))
    }
}

/// Whether a build of a chunk took its columns that are open at the buffer's top for what they are:
/// open to the sky, or if it is `dark`, covered. Lit by itself alone it then has the light it is to.
pub fn as_built(key: NodeKey, shape: &Shape, known: &Known, ground: &Ground) -> bool {
    if shape.open_top.iter().all(|columns| *columns == 0) {
        return true;
    }
    let closed = covered(key, 64, 0..64, known, &ground.heights(key), 0, &mut Vec::new());
    shape.open_top.iter().zip(closed).all(|(open, closed)| open & if shape.dark { !closed as u64 } else { closed as u64 } == 0)
}

/// The columns in `columns` (samples of the chunk's buffer, along x and z) that have rock at sample
/// `y` or over it: a row per z, a bit per x, both from the first of `columns` on. The chunks over
/// halves that `minds` has are noted.
fn covered(key: NodeKey, y: i32, columns: std::ops::Range<i32>, known: &Known, heights: &Heights, minds: u64, saw: &mut Vec<(NodeKey, u64)>) -> [u128; SIDE] {
    let mut out = [0; SIDE];
    let (origin, step) = (key.sample_origin(), key.step());
    // Between two samples of this chunk there may be one of a finer: it counts.
    let from = origin.y + (y - 1) * step + 1;
    let ground = heights.highest() - ground::UNDER;
    let first = origin.xz() + columns.start * step;
    let top = known.top(first, first + columns.len() as i32 * step).max(ground);
    let within = |h: i32| {
        let from = h * HALF + FIRST;
        from.max(columns.start)..(from + HALF).min(columns.end)
    };
    let mut rest = Vec::new();
    for (hx, hz) in (0..HALVES as i32).flat_map(|hz| (0..HALVES as i32).map(move |hx| (hx, hz))) {
        // A bit for each half of these columns.
        let saw = if minds & (0x1111 << (hx + 16 * hz)) != 0 { &mut *saw } else { &mut rest };
        let (xs, zs) = (within(hx), within(hz));
        let all = (1u128 << xs.len()) - 1;
        let mut at = origin + IVec3::new(xs.start, y, zs.start) * step;
        while at.y <= top {
            let there = known.at(at, key.level, saw);
            let bounds = there.map_or(NodeKey::holding(at, 0), |t| t.0);
            let lowest = from.max(bounds.min().y);
            let mut put = |bits: &dyn Fn(i32) -> u128| zs.clone().for_each(|z| out[(z - columns.start) as usize] |= bits(z) << (xs.start - columns.start));
            match there {
                Some((_, What::All(true))) => put(&|_| all),
                Some((_, What::All(false))) => {}
                Some((_, What::Shape(shape))) => {
                    let first = bounds.sample_origin();
                    let row = (lowest - first.y + bounds.step() - 1).div_euclid(bounds.step());
                    match shape.over(row).filter(|_| bounds.level == key.level) {
                        Some(over) => {
                            let shift = (origin.xz() - first.xz()) / step;
                            put(&|z| (over[(z + shift.y) as usize] >> (xs.start + shift.x)) as u128 & all);
                        }
                        None => put(&|z| {
                            let at = (origin.xz() + IVec2::new(xs.start, z) * step - first.xz()).to_array();
                            xs.clone().zip(0..).fold(0, |bits, (_, i)| bits | (shape.is_over(IVec2::new(at[0] + i * step, at[1]) >> bounds.level as i32, row) as u128) << i)
                        }),
                    }
                }
                None if ground < lowest => {}
                None => {
                    let n = IVec2::new(xs.len() as i32, zs.len() as i32);
                    heights.reaching(at.xz(), step, n, lowest + ground::UNDER, |z, bits| out[(zs.start + z - columns.start) as usize] |= bits << (xs.start - columns.start));
                }
            }
            at.y = bounds.max().y;
        }
    }
    out
}
