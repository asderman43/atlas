//! Which columns toward the sun are asked for their height, and `C` from them.
//!
//! Everything here counts in a level's columns `(u, v)`. A ray toward the sun goes `(-1, +1)`
//! a step and rises one step, so it stays on its diagonal `d = u + v`; `w = u − v` is across.
//!
//! - **Near:** every column `k = 1..=NEAR` steps sunward on the column's own diagonal.
//! - **Far:** only on diagonals that are multiples of `EVERY`, at `u` in multiples of a
//!   spacing that doubles with the distance (`1 / FINE` of it), out to where no summit could
//!   matter. A column between two such diagonals takes the value between theirs, straight
//!   across (same `w`).
//!
//! Both are fixed to the world, never to the footprint, so `C` is the same from any of them.
//!
//! How they are held against the columns they may shade: `rows.rs`.

use bevy_math::prelude::*;

use super::{known::Known, rows::{Rows, Tops}, DugTops, Footprint, LandShadow};
use crate::lod::WORLD_TOP;

/// Steps sunward in which every column is asked.
pub(super) const NEAR: i32 = 32;
/// Far columns are on every `EVERY`th diagonal.
pub(super) const EVERY: i32 = 4;
/// Far columns are `distance / FINE` apart along a diagonal, rounded down to the band's.
const FINE: i32 = 16;

/// Appends the ground's height at each world `(x, z)`.
pub(super) type Heights<'a> = dyn Fn(&[Vec2], &mut Vec<f32>) + 'a;

/// The farthest step that can matter: a summit is under `WORLD_TOP` and the ground over 0.
fn reach(step: i32) -> i32 {
    WORLD_TOP / step
}

/// A stretch of far distances, over `from` steps to `to`, asked at multiples of `apart`.
pub(super) struct Band {
    pub(super) from: i32,
    pub(super) to: i32,
    pub(super) apart: i32,
}

impl Band {
    /// Distances over `NEAR << b` up to twice that, out to `reach`.
    pub(super) fn all(reach: i32) -> impl Iterator<Item = Band> + Clone {
        (0..).map(|b| NEAR << b).take_while(move |&from| from < reach).map(move |from| Band { from, to: (2 * from).min(reach), apart: from / FINE })
    }

    /// The columns of it a place at `u = twice / 2` on a diagonal reads: `m`, for `u = m apart`
    /// with `from < twice / 2 − u <= to`.
    pub(super) fn read_from(&self, twice: i32) -> std::ops::Range<i32> {
        let up_to = |distance: i32| (twice - 2 * distance + 2 * self.apart - 1).div_euclid(2 * self.apart);
        up_to(self.to)..up_to(self.from)
    }
}

/// The footprint's place among the diagonals.
pub(super) struct Area {
    pub(super) footprint: Footprint,
    pub(super) lo: IVec2,
    pub(super) hi: IVec2,
    /// The first line's diagonal (a multiple of `EVERY`) and the last's (another).
    pub(super) d_first: i32,
    pub(super) d_last: i32,
    pub(super) reach: i32,
}

impl Area {
    pub(super) fn new(f: Footprint) -> Self {
        let (lo, hi) = (f.min, f.min + f.n.as_ivec2() - 1);
        let d_first = (lo.x + lo.y).div_euclid(EVERY) * EVERY;
        let d_last = (hi.x + hi.y + EVERY - 1).div_euclid(EVERY) * EVERY;
        Area { footprint: f, lo, hi, d_first, d_last, reach: reach(f.step()) }
    }

    /// The `u` of the footprint's columns on diagonal `d`, if any.
    pub(super) fn on(&self, d: i32) -> Option<(i32, i32)> {
        let (from, to) = (self.lo.x.max(d - self.hi.y), self.hi.x.min(d - self.lo.y));
        (from <= to).then_some((from, to))
    }

    /// The first `w` of the footprint, and how many there are.
    pub(super) fn w_first(&self) -> i32 {
        self.lo.x - self.hi.y
    }

    pub(super) fn across(&self) -> usize {
        (self.hi.x - self.lo.y - self.w_first() + 1) as usize
    }

    /// The first and last `w` of the columns that take from the far diagonal `d`: those less than
    /// `EVERY` diagonals from it. (All between do.)
    pub(super) fn taking(&self, d: i32) -> (i32, i32) {
        let (near, past) = (d - EVERY + 1, d + EVERY - 1);
        (self.w_first().max(2 * self.lo.x - past).max(near - 2 * self.hi.y), (self.hi.x - self.lo.y).min(2 * self.hi.x - near).min(past - 2 * self.lo.y))
    }

    /// Where column `c`, which is in the footprint, is in its lists; and column `i` of them.
    pub(super) fn index(&self, c: IVec2) -> usize {
        self.footprint.index(c - self.lo)
    }

    pub(super) fn column(&self, i: usize) -> IVec2 {
        let n = self.footprint.n.x as usize;
        self.lo + IVec2::new((i % n) as i32, (i / n) as i32)
    }

    /// The steps sunward in which every column is asked, at this level.
    pub(super) fn near(&self) -> i32 {
        NEAR.min(self.reach)
    }

    pub(super) fn line(&self, d: i32) -> usize {
        (d - self.d_first) as usize
    }
}

/// What the far lines cast on column `c`: `at` a line, by `w` from the first. Straight across
/// between the two lines beside it.
pub(super) fn between_lines(area: &Area, far: &[f32], c: IVec2) -> f32 {
    let (d, w) = (c.x + c.y, (c.x - c.y - area.w_first()) as usize);
    let at = |d: i32| far[w + area.across() * ((d - area.d_first) / EVERY) as usize];
    let (under, past) = (d.div_euclid(EVERY) * EVERY, d.rem_euclid(EVERY));
    if past == 0 { at(under) } else { at(under).lerp(at(under + EVERY), past as f32 / EVERY as f32) }
}

/// [`LandShadow::new`] over any ground, of which some may be `known`.
pub(super) fn shadow(heights: &Heights, f: Footprint, dug: Option<&DugTops>, known: Option<&Known>) -> LandShadow {
    let area = Area::new(f);
    let rows = Rows::of(&area);
    let (high, mut ground) = rows.heights(&area, heights, known);

    // The same columns with the dug ones at their new tops, for those within reach.
    let low = dug.map(|dug| {
        let lower = |c: IVec2, h: f32| dug(f.world(c), h).map_or(h, |top| top.min(h));
        let low: Vec<f32> = rows.all().iter().flat_map(|r| r.columns()).zip(&high).map(|(c, h)| lower(c, *h)).collect();
        let n = f.n.x as usize;
        for (i, h) in ground.iter_mut().enumerate() {
            *h = lower(f.min + IVec2::new((i % n) as i32, (i / n) as i32), *h);
        }
        low
    });
    let tops = Tops { high: &high, low: low.as_deref() };
    let (near, far) = rows.cast(&area, tops);
    let mut caster = near;
    if area.reach > NEAR {
        for (i, top) in caster.iter_mut().enumerate() {
            *top = top.max(between_lines(&area, &far, area.column(i)));
        }
    }
    LandShadow { footprint: f, caster, ground }
}
