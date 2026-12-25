//! Lines followed eight at a time, on processors with AVX2. The same as [`Fan::line`], and
//! held to it by a test: what is rare (trees, faces, where a line ends) goes through the
//! same code, one line at a time.
//!
//! A lane holds a line and is either between chunks or in one with surface. Each round does
//! the step most lanes wait for; a lane whose line ended takes the next.

mod cross;
mod step;
mod wide;
#[cfg(test)]
mod tests;

use bevy_math::Vec3;

use crate::{canopy::OVER, words::Root, CELLS};

use wide::*;

use super::{line::{Event, Ray, Walk}, Fan, Here};

/// What the lanes look up of a chunk; by its place in the list.
#[derive(Clone, Copy)]
#[repr(C)]
pub(super) struct Flat {
    lo: [f32; 3],
    size: f32,
    level: i32,
    kind: i32,
    /// The lowest and the highest of its trees, from the grid's corner, with some room; the
    /// lowest over the highest: none.
    trees: [f32; 2],
}

const AIR: i32 = 1;
const SURFACE: i32 = 3;

/// Whether this processor can.
pub(super) fn able() -> bool {
    is_x86_feature_detected!("avx2")
}

struct Lanes {
    // The line.
    ray: [u32; 8],
    o: [F; 3],
    d: [F; 3],
    inverse: [F; 3],
    limit: F,
    /// Its walk, as in [`Walk`]; `before[0]` is -1 for none.
    t: F,
    level: I,
    entered: [bool; 8],
    before: (I, I, F),
    rounds: [u16; 8],
    // The chunk it is in, and where it leaves it.
    id: I,
    lo: [F; 3],
    size: F,
    out: F,
    // In a chunk with surface: as in `Words::pass`.
    a: [F; 3],
    length: F,
    at: F,
    skims: I,
    root: (Q, Q, Q),
    blocks: Q,
    leaves: Q,
    in_block: I,
    block: (Q, Q, Q),
    in_leaf: I,
    leaf: Q,
}

impl Fan {
    /// What the lanes look up, brought up to date with `here` and the grid.
    pub(super) fn flatten(&mut self) {
        self.flat.clear();
        self.roots.clear();
        for (i, here) in self.here.iter().enumerate() {
            let c = self.grid.chunk(i);
            let (kind, root) = match here {
                Here::Unknown => (0, Root::default()),
                Here::Air => (AIR, Root::default()),
                Here::Rock => (2, Root::default()),
                Here::Surface(m, _) => (SURFACE, m.root()),
            };
            let cell = c.size / CELLS as f32;
            let trees = self.tall[i].as_ref().map_or([f32::INFINITY, f32::NEG_INFINITY], |t| [c.lo.y + (t.heights[0] - 1.0) * cell, c.lo.y + (t.heights[1] + 1.0) * cell]);
            self.flat.push(Flat { lo: c.lo.to_array(), size: c.size, level: c.level as i32, kind, trees });
            self.roots.push(root);
        }
        self.below.clear();
        let any = self.tall.iter().any(Option::is_some);
        for i in 0..self.here.len() {
            let c = self.grid.chunk(i);
            let under = Vec3::new(c.lo.x + c.size * 0.5, c.lo.y - 1.0, c.lo.z + c.size * 0.5);
            self.below.push(match any.then(|| self.grid.find(under, c.level)) {
                None => f32::NEG_INFINITY,
                // One chunk is under all of it.
                Some(Some(b)) if b.level >= c.level => self.flat[b.id].trees[1],
                // Several may be: which, `Fan::under` looks up.
                Some(_) => c.lo.y + OVER,
            });
        }
    }

    /// Follows lines, and says what they found; not in their order.
    ///
    /// # Safety
    /// The processor has AVX2 ([`able`]), and [`Fan::flatten`] ran since `here` or the grid
    /// changed.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn eight(&self, rays: &[Ray], events: &mut Vec<Event>) {
        let (none, zero) = (F([0.0; 8]), I([0; 8]));
        let word = Q([0; 8]);
        let mut l = Lanes { ray: [0; 8], o: [none; 3], d: [F([1.0; 8]); 3], inverse: [F([1.0; 8]); 3], limit: none, t: none, level: zero, entered: [false; 8], before: (zero, zero, none), rounds: [0; 8], id: zero, lo: [none; 3], size: F([1.0; 8]), out: none, a: [none; 3], length: none, at: none, skims: zero, root: (word, word, word), blocks: word, leaves: word, in_block: zero, block: (word, word, word), in_leaf: zero, leaf: word };
        let origin = self.grid.origin.as_vec3();
        let mut next = 0;
        // Lanes between chunks, and those in one.
        let (mut between, mut inside) = (0u32, 0u32);
        loop {
            let mut idle = !(between | inside) & 255;
            while idle != 0 && next < rays.len() {
                let k = idle.trailing_zeros() as usize;
                idle &= idle - 1;
                between |= 1 << k;
                let r = &rays[next];
                let (o, inverse) = (r.from - origin, r.d.recip());
                for x in 0..3 {
                    (l.o[x].0[k], l.d[x].0[k], l.inverse[x].0[k]) = (o[x], r.d[x], inverse[x]);
                }
                (l.ray[k], l.limit.0[k], l.t.0[k], l.level.0[k], l.entered[k], l.before.0 .0[k], l.rounds[k]) = (next as u32, r.limit, 0.0, 0, false, -1, 0);
                next += 1;
            }
            if between | inside == 0 {
                return;
            }
            if between.count_ones() >= inside.count_ones() {
                // SAFETY: as asked of the caller.
                unsafe { self.cross(&mut l, rays, &mut between, &mut inside, events) };
            } else {
                // SAFETY: the same.
                unsafe { self.step(&mut l, rays, &mut between, &mut inside, events) };
            }
        }
    }

    fn walk(l: &Lanes, k: usize) -> Walk {
        let (id, level, t) = (l.before.0 .0[k], l.before.1 .0[k], l.before.2 .0[k]);
        Walk { t: l.t.0[k], level: l.level.0[k] as u8, entered: l.entered[k], before: (id >= 0).then_some((id as usize, level as u8, t)) }
    }
}
