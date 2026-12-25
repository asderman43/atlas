//! Sky light as bits: the same light as `atlas_world::light` spreads sample by sample, a row of
//! 64 samples at a time, from the chunk's [`Masks`].
//!
//! Open samples under open sky have [`FULL`] light; it spreads through open samples, a level
//! less for each. Most chunks need none of that: all open samples lie under the sky, or none.

use bevy_math::Vec3;

use crate::Masks;

/// Full sky light.
pub const FULL: u8 = 15;

/// The light in each open sample of a chunk.
pub struct Sky(Kind);

enum Kind {
    /// The same in all open samples.
    Even(u8),
    Uneven(Box<Levels>),
}

/// A light level as four bits, each a row along x per (y, z), as in [`Masks`].
struct Levels {
    n: usize,
    bits: [Vec<u64>; 4],
}

impl Sky {
    /// `open_top`: whether an open sample on the chunk's top face has sky above it.
    pub fn of(masks: &Masks, open_top: bool) -> Sky {
        let n = masks.size();
        if !open_top {
            return Sky(Kind::Even(0));
        }
        let all = if n == 0 { 0 } else { u64::MAX >> (64 - n) };
        let mut lit = vec![0u64; n * n];
        let mut shade = 0;
        for z in 0..n {
            let mut sky = all;
            for y in (0..n).rev() {
                let open = !masks.row(y, z) & all;
                sky &= open;
                lit[y + n * z] = sky;
                shade |= open & !sky;
            }
        }
        if shade == 0 {
            return Sky(Kind::Even(FULL));
        }
        Sky(Kind::Uneven(Box::new(spread(masks, lit, all))))
    }

    /// The light in all open samples, if it is the same in all.
    pub(crate) fn even(&self) -> Option<u8> {
        match self.0 {
            Kind::Even(l) => Some(l),
            Kind::Uneven(_) => None,
        }
    }

    /// The light of a sample; 0 in rock where it isn't the same everywhere.
    fn level(&self, x: usize, y: usize, z: usize) -> u8 {
        match &self.0 {
            Kind::Even(l) => *l,
            Kind::Uneven(l) => l.at(x, y, z),
        }
    }

    /// The open samples of a row that don't have full light, a bit each.
    pub(crate) fn dim(&self, masks: &Masks, y: usize, z: usize) -> u64 {
        match &self.0 {
            Kind::Even(_) => 0,
            Kind::Uneven(l) => {
                let i = y + l.n * z;
                !masks.row(y, z) & !(l.bits[0][i] & l.bits[1][i] & l.bits[2][i] & l.bits[3][i])
            }
        }
    }

    /// The light at a point of the chunk's buffer (in samples), 0 to 1: that of the open corners
    /// of its cell, the nearer the more.
    pub fn at(&self, masks: &Masks, p: Vec3) -> f32 {
        let top = (masks.size() - 2) as f32;
        let q = p.clamp(Vec3::ZERO, Vec3::splat(top));
        let c = q.floor();
        let f = q - c;
        let (x, y, z) = (c.x as usize, c.y as usize, c.z as usize);
        let (mut sum, mut weight) = (0.0, 0.0);
        for k in 0..8 {
            let (dx, dy, dz) = (k & 1, k >> 1 & 1, k >> 2 & 1);
            if masks.row(y + dy, z + dz) >> (x + dx) & 1 != 0 {
                continue;
            }
            let w = (if dx == 1 { f.x } else { 1.0 - f.x }) * (if dy == 1 { f.y } else { 1.0 - f.y }) * (if dz == 1 { f.z } else { 1.0 - f.z });
            let w = w.max(1e-4);
            sum += w * self.level(x + dx, y + dy, z + dz) as f32;
            weight += w;
        }
        if weight == 0.0 {
            return 0.0;
        }
        sum / weight / FULL as f32
    }
}

impl Levels {
    fn at(&self, x: usize, y: usize, z: usize) -> u8 {
        let i = y + self.n * z;
        self.bits.iter().enumerate().fold(0, |l, (b, rows)| l | ((rows[i] >> x & 1) as u8) << b)
    }
}

/// Light spread from the samples under the sky (`lit`, a row per `y + n z`).
fn spread(masks: &Masks, lit: Vec<u64>, all: u64) -> Levels {
    let n = masks.size();
    let mut dark: Vec<u64> = (0..n * n).map(|i| !masks.row(i % n, i / n) & all & !lit[i]).collect();
    let mut bits = [lit.clone(), lit.clone(), lit.clone(), lit.clone()];
    let mut last = lit;
    let mut next = vec![0u64; n * n];
    for level in (1..FULL).rev() {
        let mut any = 0;
        for z in 0..n {
            let row = n * z..n * (z + 1);
            let (out, dark) = (&mut next[row.clone()], &mut dark[row.clone()]);
            let here = &last[row.clone()];
            for y in 0..n {
                out[y] = here[y] << 1 | here[y] >> 1;
            }
            for y in 1..n {
                out[y] |= here[y - 1];
            }
            for y in 1..n {
                out[y - 1] |= here[y];
            }
            if z > 0 {
                out.iter_mut().zip(&last[n * (z - 1)..row.start]).for_each(|(o, l)| *o |= l);
            }
            if z + 1 < n {
                out.iter_mut().zip(&last[row.end..row.end + n]).for_each(|(o, l)| *o |= l);
            }
            for y in 0..n {
                out[y] &= dark[y];
                dark[y] &= !out[y];
                any |= out[y];
            }
        }
        if any == 0 {
            break;
        }
        for (_, rows) in bits.iter_mut().enumerate().filter(|(b, _)| level >> b & 1 != 0) {
            rows.iter_mut().zip(&next).for_each(|(r, n)| *r |= n);
        }
        std::mem::swap(&mut last, &mut next);
    }
    Levels { n, bits }
}
