//! What a chunk's rock does to the sun beyond its borders, and where rock beyond them can shade it
//! ([`super::beyond`]): made by its build, small enough to stay in RAM.
//!
//! The sun is at `(-1, +1, +1)`, so a line toward it goes from sample to sample. Of each line on
//! which a chunk's own rock is the last thing in it, and which the land doesn't shade anyway, that
//! last sample of rock is kept: a [`Ray`]. That is overhangs and the edges of cliffs; hills have few.

use bevy_math::prelude::*;

use crate::terrain::{CHUNK, STRIDE};
use atlas_mesh::Masks;
use atlas_voxel::APRON;

use super::SOFT;

/// A sample of a chunk's buffer.
pub type Ray = [u8; 3];

/// Per sample of the three planes by which a ray toward the sun leaves a chunk's buffer, a bit. First
/// `x = 0`, bit `y` of row `z`; then the others of `y = 63`, bit `x` of row `z`; then those of
/// `z = 63`, bit `x` of row `y`.
pub type Planes = [[u64; CHUNK]; 3];

const LAST: usize = CHUNK - 1;
/// The first and last samples a chunk owns, and columns along a footprint.
const OWN: std::ops::Range<usize> = APRON..APRON + STRIDE;
const COLUMNS: usize = STRIDE + 1;

/// Where the last sample `e` of a buffer on its way to the sun is in [`Planes`]: plane, row, bit.
pub fn place(e: IVec3) -> (usize, usize, u32) {
    let last = LAST as i32;
    debug_assert!(e.x == 0 || e.y == last || e.z == last, "{e} is not on a way out");
    if e.x == 0 {
        (0, e.z as usize, e.y as u32)
    } else if e.y == last {
        (1, e.z as usize, e.x as u32)
    } else {
        (2, e.y as usize, e.x as u32)
    }
}

/// Of a chunk with a surface.
#[derive(Clone, Debug)]
pub struct Rim {
    pub(super) rays: Box<[Ray]>,
    /// The box `lo..=hi` round them.
    pub(super) bounds: (IVec3, IVec3),
    /// The samples by which shade that comes in meets a vertex.
    pub(super) takes: Box<Planes>,
}

impl Rim {
    /// `casters`: `C` over the chunk's footprint ([`super::LandShadow::casters`]); `y`: the height of
    /// the buffer's first sample; `step`: how far apart they are.
    pub fn of(masks: &Masks, casters: &[f32], y: i32, step: i32) -> Rim {
        assert_eq!((masks.size(), casters.len()), (CHUNK, COLUMNS * COLUMNS), "a chunk's buffer and footprint");
        let lit = lit(casters, y, step);
        let rays = rays(masks, &lit);
        let bounds = rays.iter().map(|r| r.map(i32::from).into()).fold((IVec3::MAX, IVec3::MIN), |(lo, hi), r: IVec3| (lo.min(r), hi.max(r)));
        Rim { rays, bounds, takes: takes(masks, &lit) }
    }

    /// How many rays it stops that go on into other chunks.
    pub fn rays(&self) -> usize {
        self.rays.len()
    }

    pub fn bytes(&self) -> usize {
        size_of::<Rim>() + size_of::<Planes>() + size_of_val(&self.rays[..])
    }
}

/// The last rock on each line away from the sun, where the land lets some sun past behind it.
fn rays(masks: &Masks, lit: &[u64]) -> Box<[Ray]> {
    // Whether no rock the chunk owns has an open sample after it from here on, away from the sun.
    // (Where the next is rock too, another chunk's, that one says what comes after.)
    let mut open = vec![u64::MAX; CHUNK * CHUNK];
    let mut last = Vec::new();
    for z in 0..CHUNK {
        for y in 0..CHUNK {
            if !(OWN.contains(&y) && OWN.contains(&z)) {
                continue;
            }
            let rock = masks.row(y, z) & OWNED & !(masks.row(y - 1, z - 1) >> 1);
            let i = y - 1 + CHUNK * (z - 1);
            let after = open[i] >> 1 | 1 << LAST;
            open[y + CHUNK * z] = after & !rock;
            let mut left = rock & after;
            while left != 0 {
                last.push([left.trailing_zeros() as u8, y as u8, z as u8]);
                left &= left - 1;
            }
        }
    }
    // The land's shadow only gets deeper along a ray: what it leaves at the chunk's end counts.
    last.retain(|r| {
        let [x, y, z] = r.map(usize::from);
        let k = (APRON + STRIDE - x).min(y - APRON).min(z - APRON);
        lit[y - k + CHUNK * (z - k)] >> (x + k) & 1 == 1
    });
    last.into()
}

/// The samples of a row a chunk owns.
const OWNED: u64 = (u64::MAX >> (64 - STRIDE)) << APRON;

/// The samples beside which the land may let some sun past, a row per `y + 64 z`, over the footprint.
/// (A sample counts for vertices up to one from it, hence the columns beside, and one up.)
fn lit(casters: &[f32], y: i32, step: i32) -> Vec<u64> {
    let lowest = lowest_beside(casters);
    let mut out = vec![0u64; CHUNK * CHUNK];
    for (z, columns) in lowest.chunks(COLUMNS).enumerate() {
        let rows = &mut out[CHUNK * (z + APRON)..][..CHUNK];
        for (x, c) in columns.iter().enumerate() {
            // The first sample with one up over where the shade is full.
            let first = ((c - SOFT - y as f32) / step as f32).floor() as i32;
            if first < CHUNK as i32 {
                rows[first.max(0) as usize] |= 1 << (x + APRON);
            }
        }
        (1..CHUNK).for_each(|y| rows[y] |= rows[y - 1]);
    }
    out
}

/// The least `C` of each column and those beside it.
fn lowest_beside(casters: &[f32]) -> Vec<f32> {
    let least = |of: &[f32], step: usize, at: fn(usize) -> usize| -> Vec<f32> {
        (0..of.len()).map(|i| {
            let (v, c) = (of[i], at(i));
            let before = if c > 0 { of[i - step] } else { v };
            let after = if c + 1 < COLUMNS { of[i + step] } else { v };
            v.min(before).min(after)
        }).collect()
    };
    least(&least(casters, 1, |i| i % COLUMNS), COLUMNS, |i| i / COLUMNS)
}

/// The ways in by which a ray from the sun gets, through open samples, beside rock the land leaves in
/// some sun.
fn takes(masks: &Masks, lit: &[u64]) -> Box<Planes> {
    let wide: Vec<u64> = (0..CHUNK * CHUNK).map(|i| masks.row(i % CHUNK, i / CHUNK)).map(|r| r | r << 1 | r >> 1).collect();
    let tall: Vec<u64> = (0..CHUNK * CHUNK).map(|i| wide[i] | if i % CHUNK > 0 { wide[i - 1] } else { 0 } | if i % CHUNK < LAST { wide[i + 1] } else { 0 }).collect();
    // The samples a vertex may read: those of its cell, all round rock; for a corner of a cap, which is
    // rock, those beside it, the first out of the chunk too. (There the land is as next to it.)
    let read = OWNED | OWNED << 1;
    let inner = |v: usize| if v < APRON { APRON } else { v.min(APRON + STRIDE) };
    let near = |y: usize, z: usize| {
        let (i, lit) = (y + CHUNK * z, lit[y + CHUNK * inner(z)]);
        match (inner(y).abs_diff(y), inner(z).abs_diff(z)) {
            (0, 0) => {
                let ends = masks.row(y, z) << 1 & 1 << LAST | masks.row(y, z) >> 1 & 1 << (APRON - 1);
                let lit_ends = lit << 1 & 1 << LAST | lit >> 1 & 1 << (APRON - 1);
                (tall[i] | tall[i - CHUNK] | tall[i + CHUNK]) & read & lit | ends & lit_ends
            }
            (1, 0) | (0, 1) => masks.row(inner(y), inner(z)) & read & lit,
            _ => 0,
        }
    };
    let mut meets = vec![0u64; CHUNK * CHUNK];
    let mut out = Box::new([[0; CHUNK]; 3]);
    for z in 0..CHUNK {
        for y in 0..CHUNK {
            let after = if y == 0 || z == 0 { 0 } else { meets[y - 1 + CHUNK * (z - 1)] >> 1 };
            let row = !masks.row(y, z) & (near(y, z) | after);
            meets[y + CHUNK * z] = row;
            out[0][z] |= (row & 1) << y;
        }
        out[1][z] = meets[LAST + CHUNK * z] & !1;
    }
    out[2] = std::array::from_fn(|y| if y == LAST { 0 } else { meets[y + CHUNK * LAST] & !1 });
    out
}

/// The samples of a buffer in the shade that comes in by `planes`, a row per `y + 64 z` as in
/// [`Masks`]: what the graphics card works out a sample at a time.
pub fn shade(planes: &Planes) -> Vec<u64> {
    let mut out = vec![0u64; CHUNK * CHUNK];
    for z in (0..CHUNK).rev() {
        for y in (0..CHUNK).rev() {
            out[y + CHUNK * z] = if y == LAST {
                planes[1][z] | planes[0][z] >> LAST
            } else if z == LAST {
                planes[2][y] | planes[0][z] >> y & 1
            } else {
                out[y + 1 + CHUNK * (z + 1)] << 1 | planes[0][z] >> y & 1
            };
        }
    }
    out
}
