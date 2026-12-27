//! How much of the sun reaches a vertex (`s`, `docs/plans/graphics/lighting.md`): what the land
//! outside lets past, times what the chunk's own rock does.
//!
//! The sun is at `(-1, +1, +1)`, so the ray from a sample toward it goes from sample to sample,
//! and whole rows of them are swept at once, from the top plane down:
//! `dark(y, z) = (solid(y + 1, z + 1) | dark(y + 1, z + 1)) << 1`. A ray that leaves the buffer
//! counts as lit: the land test is for what is outside, and [`Sun::shaded`] for edits there. Natural
//! rock of other chunks the graphics card adds (`atlas_world::land::beyond`).

use bevy_math::Vec3;

use crate::{sky::open_mean, Masks};

#[cfg(test)]
mod tests;

/// Full sun in the four bits a vertex has for it.
pub const FULL: u8 = 15;

/// What the land lets past at a point of the buffer (in samples), 0 to 1.
pub type Land<'a> = dyn Fn(Vec3) -> f32 + 'a;

/// What the chunk's own rock leaves of the sun at a point of the buffer, 0 to 1: as [`Sun::at`]
/// where the land lets all past, but for one point, with no sweep. For trees, of which a chunk
/// has few. A point over the buffer has none of the chunk's rock toward the sun.
pub fn near(masks: &Masks, p: Vec3) -> f32 {
    let n = masks.size();
    if p.y > (n - 1) as f32 {
        return 1.0;
    }
    open_mean(masks, p, |x, y, z| {
        std::array::from_fn(|corner| {
            let (x, y, z) = (x + (corner & 1), y + (corner >> 1 & 1), z + (corner >> 2));
            let steps = x.min(n - 1 - y).min(n - 1 - z);
            (1..=steps).all(|k| masks.row(y + k, z + k) >> (x - k) & 1 == 0) as u8
        })
    })
}

/// A chunk's sun.
pub struct Sun<'a> {
    /// Per row, as in [`Masks`], the samples whose ray toward the sun meets rock.
    dark: Vec<u64>,
    land: &'a Land<'a>,
}

/// `s` (0 to 1) in the steps a vertex has.
pub(crate) fn steps(s: f32) -> u8 {
    (s.clamp(0.0, 1.0) * FULL as f32).round() as u8
}

impl<'a> Sun<'a> {
    /// `land` is asked only of points the chunk's own rock leaves some sun.
    pub fn of(masks: &Masks, land: &'a Land<'a>) -> Self {
        let n = masks.size();
        let rows = masks.rows();
        let mut dark = vec![0u64; n * n];
        for z in (0..n.saturating_sub(1)).rev() {
            let (here, above) = dark.split_at_mut(n * (z + 1));
            // Row (y + 1, z + 1) on is what row (y, z) looks at.
            let from = n * (z + 1) + 1;
            here[n * z..][..n - 1].iter_mut().zip(&rows[from..from + n - 1]).zip(&above[1..n]).for_each(|((out, rock), dark)| *out = (rock | dark) << 1);
        }
        Sun { dark, land }
    }

    /// Also shades the samples whose bit is set in `beyond`, a row per `y + n z` as in
    /// [`Masks`]: rock outside the buffer that the caller knows of. The land's share stays.
    pub fn shaded(mut self, beyond: &[u64]) -> Self {
        debug_assert_eq!(beyond.len(), self.dark.len(), "a row per (y, z)");
        self.dark.iter_mut().zip(beyond).for_each(|(dark, more)| *dark |= more);
        self
    }

    /// `s` at a point of the buffer, 0 to 1: the share of the open corners of its cell that the
    /// chunk's rock leaves in the sun, the nearer the more (as [`Sky::at`](crate::sky::Sky::at)),
    /// times what the land lets past.
    pub fn at(&self, masks: &Masks, p: Vec3) -> f32 {
        let n = masks.size();
        let c = p.clamp(Vec3::ZERO, Vec3::splat((n - 2) as f32)).floor();
        self.in_cell(masks, self.cells(masks, c.y as usize + n * c.z as usize), c.x as usize, p)
    }

    /// Per cell of row `i` (`y + n z`, a bit at its first sample): whether it has an open corner
    /// the chunk's rock shades, and one it leaves in the sun.
    pub(crate) fn cells(&self, masks: &Masks, i: usize) -> [u64; 2] {
        let n = masks.size();
        let (mut dark, mut lit) = (0, 0);
        for i in [i, i + 1, i + n, i + n + 1] {
            let open = !masks.rows()[i];
            dark |= open & self.dark[i];
            lit |= open & !self.dark[i];
        }
        [dark | dark >> 1, lit | lit >> 1]
    }

    /// [`Sun::at`] of a point in cell `x` of a row, given the row's [`Sun::cells`]: for many of
    /// a row, which is asked once.
    pub(crate) fn in_cell(&self, masks: &Masks, [dark, lit]: [u64; 2], x: usize, p: Vec3) -> f32 {
        if lit >> x & 1 == 0 {
            return 0.0;
        }
        let n = masks.size();
        let near = if dark >> x & 1 == 0 {
            1.0
        } else {
            open_mean(masks, p, |x, y, z| {
                std::array::from_fn(|k| {
                    let row = y + (k >> 1 & 1) + n * (z + (k >> 2));
                    (self.dark[row] >> (x + (k & 1)) & 1) as u8 ^ 1
                })
            })
        };
        near * (self.land)(p)
    }

    /// `s` of a corner of rock at `p`: none unless one of the samples `beside` it (numbers in the
    /// buffer) is open and in the sun.
    pub(crate) fn beside(&self, masks: &Masks, beside: [usize; 4], p: Vec3) -> f32 {
        let n = masks.size();
        let lit = |i: usize| (masks.rows()[i / n] | self.dark[i / n]) >> (i % n) & 1 == 0;
        if beside.into_iter().any(lit) {
            (self.land)(p)
        } else {
            0.0
        }
    }
}
