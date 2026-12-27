//! Sky light as bits: the same light as `atlas_world::light` spreads sample by sample, a row of
//! 64 samples at a time, from the chunk's [`Masks`].
//!
//! Open samples under open sky have [`FULL`] light; it spreads through open samples, a level
//! less for each (or two, where samples lie two units apart: [`Sky::losing`]). Most chunks need
//! none of that: all open samples lie under the sky, or none.

use bevy_math::Vec3;

use crate::Masks;

/// Full sky light.
pub const FULL: u8 = 15;

/// The light in each open sample of a chunk.
pub struct Sky {
    kind: Kind,
    /// Levels lost a sample.
    loss: u8,
    /// How strongly rock next to a vertex takes its light ([`Sky::occluding`]).
    occlusion: f32,
}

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
        Sky::losing(masks, open_top, 1)
    }

    /// [`Sky::of`], the light losing `loss` levels a sample.
    pub fn losing(masks: &Masks, open_top: bool, loss: u8) -> Sky {
        let n = masks.size();
        let of = |kind| Sky { kind, loss, occlusion: 0.0 };
        if !open_top {
            return of(Kind::Even(0));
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
            return of(Kind::Even(FULL));
        }
        of(Kind::Uneven(Box::new(spread(masks, lit, all, loss))))
    }

    /// The same light with ambient occlusion of this strength: the share of rock next to a vertex,
    /// this many times over, is taken from its light. 0 for none, as [`Sky::of`] has it.
    pub fn occluding(self, strength: f32) -> Sky {
        Sky { occlusion: strength, ..self }
    }

    pub(crate) fn occlusion(&self) -> f32 {
        self.occlusion
    }

    /// The light in all open samples, if it is the same in all.
    pub(crate) fn even(&self) -> Option<u8> {
        match self.kind {
            Kind::Even(l) => Some(l),
            Kind::Uneven(_) => None,
        }
    }

    /// Whether there is no light at all.
    pub fn is_none(&self) -> bool {
        self.even() == Some(0)
    }

    /// The open samples of row `i` (`y + n z`, as in [`Masks`]) with full light, or what is next to
    /// it, a bit each.
    pub fn bright(&self, masks: &Masks, i: usize) -> u64 {
        let open = !masks.rows()[i] & u64::MAX >> (64 - masks.size());
        match &self.kind {
            Kind::Even(level) => if *level == FULL { open } else { 0 },
            // Levels go down from 15 by `loss`, so the first two are told by three bits.
            Kind::Uneven(l) => open & l.bits[if self.loss == 1 { 1 } else { 0 }][i] & l.bits[2][i] & l.bits[3][i],
        }
    }

    /// The open samples with less light than what is next to full light, on the planes across each
    /// axis at the samples `at`: their numbers in the buffer, and their light.
    pub fn dim_on(&self, masks: &Masks, at: &[usize]) -> Vec<(usize, u8)> {
        let n = masks.size();
        if self.even() == Some(FULL) {
            return Vec::new();
        }
        let (some, all) = (at.iter().fold(0, |b, x| b | 1u64 << x), u64::MAX >> (64 - n));
        let mut out = Vec::new();
        for i in 0..n * n {
            let on = if at.contains(&(i % n)) || at.contains(&(i / n)) { all } else { some };
            let mut dim = !masks.rows()[i] & !self.bright(masks, i) & on;
            while dim != 0 {
                let at = dim.trailing_zeros() as usize + n * i;
                out.push((at, self.level(at)));
                dim &= dim - 1;
            }
        }
        out
    }

    /// The light in sample `i` of the buffer: none in a solid one, where the light is uneven.
    pub(crate) fn level(&self, i: usize) -> u8 {
        match &self.kind {
            Kind::Even(l) => *l,
            Kind::Uneven(l) => (0..4).fold(0, |level, k| level | ((l.bits[k][i / l.n] >> (i % l.n) & 1) as u8) << k),
        }
    }

    /// Per row, as in [`Masks`], the open samples that don't have full light, and those that have
    /// some; `None` if the light is even.
    pub(crate) fn rows(&self, masks: &Masks) -> Option<[Vec<u64>; 2]> {
        let Kind::Uneven(l) = &self.kind else { return None };
        let [a, b, c, d] = &l.bits;
        let of = |f: fn(u64, u64, u64, u64, u64) -> u64| masks.rows().iter().zip(a).zip(b).zip(c).zip(d).map(|((((r, a), b), c), d)| f(!r, *a, *b, *c, *d)).collect();
        Some([of(|open, a, b, c, d| open & !(a & b & c & d)), of(|_, a, b, c, d| a | b | c | d)])
    }

    /// The light at a point of the chunk's buffer (in samples), 0 to 1: that of the open corners
    /// of its cell, the nearer the more.
    pub fn at(&self, masks: &Masks, p: Vec3) -> f32 {
        let levels = |x, y, z| match &self.kind {
            Kind::Even(l) => [*l; 8],
            Kind::Uneven(l) => l.cell(x, y, z),
        };
        open_mean(masks, p, levels) / FULL as f32
    }
}

/// The mean of what the open corners of the cell of `p` have, the nearer the more; 0 where all
/// are rock. `levels` gives a cell's, by its first sample: corner `k` is `k & 1` on along x,
/// `k >> 1 & 1` along y, `k >> 2` along z.
pub(crate) fn open_mean(masks: &Masks, p: Vec3, levels: impl FnOnce(usize, usize, usize) -> [u8; 8]) -> f32 {
    let top = (masks.size() - 2) as f32;
    let q = p.clamp(Vec3::ZERO, Vec3::splat(top));
    let c = q.floor();
    let f = q - c;
    let (x, y, z) = (c.x as usize, c.y as usize, c.z as usize);
    // The corners that are open, a bit each.
    let open = (0..4).fold(0, |b, k| b | (!masks.row(y + (k & 1), z + (k >> 1)) >> x & 3) << (2 * k));
    let (mut sum, mut weight) = (0.0, 0.0);
    for (k, level) in levels(x, y, z).into_iter().enumerate() {
        let (dx, dy, dz) = (k & 1, k >> 1 & 1, k >> 2 & 1);
        let w = (if dx == 1 { f.x } else { 1.0 - f.x }) * (if dy == 1 { f.y } else { 1.0 - f.y }) * (if dz == 1 { f.z } else { 1.0 - f.z });
        let w = if open >> k & 1 != 0 { w.max(1e-4) } else { 0.0 };
        sum += w * level as f32;
        weight += w;
    }
    if weight == 0.0 {
        return 0.0;
    }
    sum / weight
}

impl Levels {
    /// The levels of the corners of the cell at a sample; 0 in rock.
    fn cell(&self, x: usize, y: usize, z: usize) -> [u8; 8] {
        let mut out = [0; 8];
        for (k, two) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let i = y + (k & 1) + self.n * (z + (k >> 1));
            for (b, rows) in self.bits.iter().enumerate() {
                let bits = rows[i] >> x;
                two[0] |= (bits as u8 & 1) << b;
                two[1] |= (bits as u8 >> 1 & 1) << b;
            }
        }
        out
    }
}

/// Light spread from the samples under the sky (`lit`, a row per `y + n z`).
fn spread(masks: &Masks, lit: Vec<u64>, all: u64, loss: u8) -> Levels {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has it.
        return unsafe { spread_avx2(masks, lit, all, loss) };
    }
    spread_plain(masks, lit, all, loss)
}

/// The same code, four rows at once.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn spread_avx2(masks: &Masks, lit: Vec<u64>, all: u64, loss: u8) -> Levels {
    spread_plain(masks, lit, all, loss)
}

#[inline(always)]
fn spread_plain(masks: &Masks, lit: Vec<u64>, all: u64, loss: u8) -> Levels {
    let n = masks.size();
    let mut dark: Vec<u64> = masks.rows().iter().zip(&lit).map(|(r, l)| !r & all & !l).collect();
    let mut bits = [lit.clone(), lit.clone(), lit.clone(), lit.clone()];
    let mut last = lit;
    let mut next = vec![0u64; n * n];
    // The planes z that got light in the last step: only they and those beside them can give
    // or get any in the next. At first, all with open samples in the dark.
    let mut planes: Vec<bool> = dark.chunks(n).map(|d| d.iter().any(|d| *d != 0)).collect();
    let mut first = true;
    // The planes of `last` with anything in them.
    let mut held = vec![true; n];
    for level in (1..=FULL - loss).rev().step_by(loss as usize) {
        let near: Vec<bool> = (0..n).map(|z| planes[z] || !first && (z > 0 && planes[z - 1] || z + 1 < n && planes[z + 1])).collect();
        let mut any = false;
        for z in 0..n {
            let row = n * z..n * (z + 1);
            planes[z] = false;
            if !near[z] {
                continue;
            }
            let (out, dark) = (&mut next[row.clone()], &mut dark[row.clone()]);
            let here = &last[row.clone()];
            out.iter_mut().zip(here).for_each(|(o, h)| *o = h << 1 | h >> 1);
            out[1..].iter_mut().zip(here).for_each(|(o, h)| *o |= h);
            out.iter_mut().zip(&here[1..]).for_each(|(o, h)| *o |= h);
            if z > 0 {
                out.iter_mut().zip(&last[n * (z - 1)..row.start]).for_each(|(o, l)| *o |= l);
            }
            if z + 1 < n {
                out.iter_mut().zip(&last[row.end..row.end + n]).for_each(|(o, l)| *o |= l);
            }
            let mut got = 0;
            for (o, d) in out.iter_mut().zip(dark) {
                *o &= *d;
                *d &= !*o;
                got |= *o;
            }
            planes[z] = got != 0;
            any |= planes[z];
            if planes[z] {
                for (_, rows) in bits.iter_mut().enumerate().filter(|(b, _)| level >> b & 1 != 0) {
                    rows[row.clone()].iter_mut().zip(&*out).for_each(|(r, o)| *r |= o);
                }
            }
        }
        if !any {
            break;
        }
        std::mem::swap(&mut last, &mut next);
        // What isn't written in the next step must hold nothing from the one before this.
        for z in (0..n).filter(|&z| held[z]) {
            next[n * z..n * (z + 1)].fill(0);
        }
        held.copy_from_slice(&planes);
        first = false;
    }
    Levels { n, bits }
}
