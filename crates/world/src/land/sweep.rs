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

use bevy_math::prelude::*;

use super::{DugTops, Footprint, LandShadow, EDIT_REACH, RAISED_FROM};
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
    pub(super) fn all(reach: i32) -> impl Iterator<Item = Band> {
        (0..).map(|b| NEAR << b).take_while(move |&from| from < reach).map(move |from| Band { from, to: (2 * from).min(reach), apart: from / FINE })
    }

    /// The columns of it a place at `u = twice / 2` on a diagonal reads: `m`, for `u = m apart`
    /// with `from < twice / 2 − u <= to`.
    pub(super) fn read_from(&self, twice: i32) -> std::ops::Range<i32> {
        let up_to = |distance: i32| (twice - 2 * distance + 2 * self.apart - 1).div_euclid(2 * self.apart);
        up_to(self.to)..up_to(self.from)
    }
}

/// The far columns a place at `u = twice / 2` on a diagonal reads: their `u`, and how many
/// steps sunward each is.
fn far(twice: i32, reach: i32) -> impl Iterator<Item = (i32, f32)> {
    Band::all(reach).flat_map(move |band| band.read_from(twice).map(move |m| (m * band.apart, (twice - 2 * m * band.apart) as f32 * 0.5)))
}

/// One diagonal's columns: heights from `u = first` on, NaN where not asked.
#[derive(Clone)]
struct Line {
    first: i32,
    height: Vec<f32>,
}

impl Line {
    fn at(&self, u: i32) -> f32 {
        let h = self.height[(u - self.first) as usize];
        debug_assert!(!h.is_nan(), "column u = {u} was not asked for");
        h
    }

    fn ask(&mut self, u: i32) {
        self.height[(u - self.first) as usize] = 0.0;
    }
}

/// The footprint's place among the diagonals.
pub(super) struct Area {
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
        Area { lo, hi, d_first, d_last, reach: reach(f.step()) }
    }

    /// The `u` of the footprint's columns on diagonal `d`, if any.
    pub(super) fn on(&self, d: i32) -> Option<(i32, i32)> {
        let (from, to) = (self.lo.x.max(d - self.hi.y), self.hi.x.min(d - self.lo.y));
        (from <= to).then_some((from, to))
    }

    /// The `w` of the columns that take from the far diagonal `d`: those less than `EVERY`
    /// diagonals from it.
    pub(super) fn across(&self, d: i32) -> impl Iterator<Item = i32> + '_ {
        let (from, to) = (self.lo.x - self.hi.y, self.hi.x - self.lo.y);
        (from..=to).filter(move |&w| {
            (d - EVERY + 1..d + EVERY).any(|own| {
                (own + w) % 2 == 0 && self.on(own).is_some_and(|(a, b)| (a..=b).contains(&((own + w) / 2)))
            })
        })
    }

    /// The lines, with every column to be asked for marked 0.
    fn lines(&self) -> Vec<Line> {
        let near = NEAR.min(self.reach);
        (self.d_first..=self.d_last)
            .map(|d| {
                let far_one = d % EVERY == 0;
                let back = if far_one { self.reach } else { near };
                let first = self.lo.x.min(d - self.hi.y) - back - EVERY;
                let last = self.hi.x.max(d - self.lo.y) + EVERY;
                let mut line = Line { first, height: vec![f32::NAN; (last - first + 1) as usize] };
                if let Some((from, to)) = self.on(d) {
                    (from - near..to).for_each(|u| line.ask(u));
                }
                if far_one {
                    for w in self.across(d) {
                        far(d + w, self.reach).for_each(|(u, _)| line.ask(u));
                    }
                }
                line
            })
            .collect()
    }
}

/// Fills the marked columns with their heights, all in one call.
fn fill(lines: &mut [Line], f: Footprint, d_first: i32, heights: &Heights, own: Option<&mut Vec<f32>>) {
    let mut places = Vec::new();
    for (d, line) in (d_first..).zip(lines.iter()) {
        for (u, h) in (line.first..).zip(&line.height) {
            if !h.is_nan() {
                places.push(f.world(IVec2::new(u, d - u)).as_vec2());
            }
        }
    }
    let asked = places.len();
    if own.is_some() {
        let n = f.n.as_ivec2();
        places.extend((0..n.y).flat_map(|z| (0..n.x).map(move |x| f.world(f.min + IVec2::new(x, z)).as_vec2())));
    }
    let mut found = Vec::with_capacity(places.len());
    heights(&places, &mut found);
    if let Some(own) = own {
        own.extend_from_slice(&found[asked..]);
    }
    let mut found = found.into_iter();
    for h in lines.iter_mut().flat_map(|line| &mut line.height).filter(|h| !h.is_nan()) {
        *h = found.next().expect("a height for every place");
    }
}

/// [`LandShadow::new`] over any ground.
pub(super) fn shadow(heights: &Heights, f: Footprint, dug: Option<&DugTops>) -> LandShadow {
    let area = Area::new(f);
    let step = f.step();
    let mut lines = area.lines();
    let mut ground = Vec::new();
    fill(&mut lines, f, area.d_first, heights, (f.level >= RAISED_FROM).then_some(&mut ground));

    // The same columns with the dug ones at their new tops, for those within reach.
    let lowered = dug.map(|dug| {
        let lower = |c: IVec2, h: f32| dug(f.world(c), h).map_or(h, |top| top.min(h));
        let mut lowered = lines.clone();
        for (d, line) in (area.d_first..).zip(&mut lowered) {
            for (u, h) in (line.first..).zip(&mut line.height) {
                if !h.is_nan() {
                    *h = lower(IVec2::new(u, d - u), *h);
                }
            }
        }
        let n = f.n.x as usize;
        for (i, h) in ground.iter_mut().enumerate() {
            *h = lower(f.min + IVec2::new((i % n) as i32, (i / n) as i32), *h);
        }
        lowered
    });
    let edit_reach = EDIT_REACH / step as f32;
    // What a column `k` steps sunward casts.
    let cast = |line: usize, u: i32, k: f32| {
        let from = match &lowered {
            Some(lowered) if k <= edit_reach => &lowered[line],
            _ => &lines[line],
        };
        from.at(u) - k * step as f32
    };

    // The far diagonals' values, each worked out once: by line and `w`.
    let w_first = area.lo.x - area.hi.y;
    let across = (area.hi.x - area.lo.y - w_first + 1) as usize;
    let mut kept = vec![f32::NAN; lines.len() * across];
    let mut far_at = |d: i32, w: i32| {
        let line = (d - area.d_first) as usize;
        let slot = &mut kept[line * across + (w - w_first) as usize];
        if slot.is_nan() {
            *slot = far(d + w, area.reach).fold(f32::MIN, |top, (u, k)| top.max(cast(line, u, k)));
        }
        *slot
    };

    let n = f.n.as_ivec2();
    let mut caster = Vec::with_capacity((n.x * n.y) as usize);
    for v in area.lo.y..=area.hi.y {
        for u in area.lo.x..=area.hi.x {
            let (d, w) = (u + v, u - v);
            let line = (d - area.d_first) as usize;
            let mut top = (1..=NEAR.min(area.reach)).fold(f32::MIN, |top, k| top.max(cast(line, u - k, k as f32)));
            if area.reach > NEAR {
                let (under, past) = (d.div_euclid(EVERY) * EVERY, d.rem_euclid(EVERY));
                let mut away = far_at(under, w);
                if past != 0 {
                    away = away.lerp(far_at(under + EVERY, w), past as f32 / EVERY as f32);
                }
                top = top.max(away);
            }
            caster.push(top);
        }
    }
    LandShadow { footprint: f, caster, ground }
}
