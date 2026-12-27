//! `C` over a footprint that is edited again and again ([`KeptShadow`]): the heights it came of
//! are kept, so a dig costs microseconds, not the 3 ms of asking the generator anew. Always the
//! very values [`LandShadow::new`] gives with the same dug tops (a test).
//!
//! What is kept of a diagonal is what `sweep.rs` asks of it: every column of the near steps, and
//! of the far ones those at a band's multiples. Each twice, as the generator has it and with
//! what was dug, where a place within [`EDIT_REACH`] may read it.
//!
//! [`LandShadow::new`]: super::LandShadow::new

#[cfg(test)]
mod tests;

use bevy_math::prelude::*;

use super::{edited::{dug_top_from, highest_rock}, heights, lit, sweep::{Area, Band, EVERY, NEAR}, Footprint, EDIT_REACH, RAISED_FROM};
use crate::{edits::bits::EditBits, generator::WorldGen};

/// Heights of a diagonal's columns `u = apart · (first + i)`.
struct Row {
    apart: i32,
    first: i32,
    /// The generator's.
    high: Box<[f32]>,
    /// With what was dug; empty where all who read it are out of an edit's reach.
    low: Box<[f32]>,
}

impl Row {
    fn index(&self, u: i32) -> Option<usize> {
        let i = u.div_euclid(self.apart) - self.first;
        (u.rem_euclid(self.apart) == 0 && (0..self.high.len() as i32).contains(&i)).then_some(i as usize)
    }
}

/// What is kept of a diagonal: the near steps' row, then one for each band of the far steps
/// (none on diagonals the far steps don't ask).
type Line = Vec<Row>;

pub struct KeptShadow {
    footprint: Footprint,
    area: Area,
    bands: Vec<Band>,
    lines: Vec<Line>,
    /// The highest the near steps cast on each column, x first.
    near: Vec<f32>,
    /// The highest the far steps cast on a far diagonal at `w`; NaN where no column asks.
    far: Vec<f32>,
    caster: Vec<f32>,
}

impl KeptShadow {
    /// Of a level under [`RAISED_FROM`].
    pub fn new(gen: &WorldGen, footprint: Footprint, edits: &EditBits) -> Self {
        Self::over(&|at, out| heights(gen, at, out), footprint, edits)
    }

    pub(super) fn over(heights: &super::sweep::Heights, footprint: Footprint, edits: &EditBits) -> Self {
        debug_assert!(footprint.level < RAISED_FROM, "level {} is tested over its own ground too", footprint.level);
        let area = Area::new(footprint);
        let bands: Vec<Band> = Band::all(area.reach).collect();
        let edit_reach = EDIT_REACH as i32 / footprint.step();
        let row = |apart: i32, first: i32, last: i32, from: i32| {
            let n = (last - first).max(0) as usize;
            Row { apart, first, high: vec![0.0; n].into(), low: vec![0.0; if from < edit_reach { n } else { 0 }].into() }
        };
        let mut lines: Vec<Line> = (area.d_first..=area.d_last)
            .map(|d| {
                let (from, to) = area.on(d).map_or((0, 0), |(from, to)| (from - NEAR, to));
                let mut line = vec![row(1, from, to, 0)];
                if d % EVERY == 0 {
                    line.extend(bands.iter().map(|band| {
                        let asked = area.across(d).map(|w| band.read_from(d + w));
                        let (first, last) = asked.fold((i32::MAX, i32::MIN), |(a, b), r| (a.min(r.start), b.max(r.end)));
                        row(band.apart, first, last.max(first), band.from)
                    }));
                }
                line
            })
            .collect();
        let places: Vec<Vec2> = (area.d_first..).zip(&lines).flat_map(|(d, line)| line.iter().flat_map(move |r| (0..r.high.len() as i32).map(move |i| (r.first + i) * r.apart).map(move |u| footprint.world(IVec2::new(u, d - u)).as_vec2()))).collect();
        let mut found = Vec::with_capacity(places.len());
        heights(&places, &mut found);
        let mut found = found.into_iter().zip(places);
        for row in lines.iter_mut().flatten() {
            for i in 0..row.high.len() {
                let (h, at) = found.next().expect("a height for every place");
                row.high[i] = h;
                if let Some(low) = row.low.get_mut(i) {
                    *low = dug_top_from(edits, at.as_ivec2(), h, i32::MAX).unwrap_or(h);
                }
            }
        }
        let n = (footprint.n.x * footprint.n.y) as usize;
        let mut kept = KeptShadow { footprint, area, bands, lines, near: vec![0.0; n], far: Vec::new(), caster: vec![0.0; n] };
        kept.near = (0..n).map(|i| kept.near_of(kept.column(i))).collect();
        kept.far = (kept.area.d_first..=kept.area.d_last).step_by(EVERY as usize).flat_map(|d| {
            let mut slots = vec![f32::NAN; kept.across()];
            kept.area.across(d).for_each(|w| slots[(w - kept.w_first()) as usize] = kept.far_of(d, w));
            slots
        }).collect();
        kept.caster = (0..n).map(|i| kept.cast_on(i)).collect();
        kept
    }

    /// `C` of each column, x first.
    pub fn casters(&self) -> &[f32] {
        &self.caster
    }

    /// [`LandShadow::sun`](super::LandShadow::sun), to the bit.
    pub fn sun(&self, world: Vec3) -> f32 {
        lit(world.y, self.footprint.between(&self.caster, world))
    }

    /// What it takes in memory.
    pub fn bytes(&self) -> usize {
        let rows: usize = self.lines.iter().flatten().map(|r| size_of::<Row>() + 4 * (r.high.len() + r.low.len())).sum();
        rows + 4 * (self.near.len() + self.far.len() + self.caster.len())
    }

    /// Samples in the world box `lo..=hi`, and no others, were edited, as `edits` has them now.
    /// The lowest and highest value of `C`, old or new, where it changed.
    pub fn edited(&mut self, edits: &EditBits, lo: IVec3, hi: IVec3) -> Option<(f32, f32)> {
        let step = self.footprint.step();
        let zero = self.footprint.world(IVec2::ZERO).x;
        let first = |v: i32| (v - zero + step - 1).div_euclid(step);
        let mut touched = Vec::new();
        for v in first(lo.z)..first(hi.z + 1) {
            for u in first(lo.x)..first(hi.x + 1) {
                self.edited_column(edits, IVec2::new(u, v), hi.y, &mut touched);
            }
        }
        touched.sort_unstable();
        touched.dedup();
        let mut range = None;
        for i in touched {
            let (old, new) = (self.caster[i], self.cast_on(i));
            if new != old {
                self.caster[i] = new;
                let (lo, hi) = range.unwrap_or((f32::MAX, f32::MIN));
                range = Some((old.min(new).min(lo), old.max(new).max(hi)));
            }
        }
        range
    }

    /// Takes in column `(u, v)`'s new top, edited no higher than `highest`; `touched` gets the
    /// footprint's columns whose shadow may be another.
    fn edited_column(&mut self, edits: &EditBits, c: IVec2, highest: i32, touched: &mut Vec<usize>) {
        let (u, d) = (c.x, c.x + c.y);
        if d < self.area.d_first || d > self.area.d_last {
            return;
        }
        let line = (d - self.area.d_first) as usize;
        let Some((height, old)) = self.lines[line].iter().find_map(|r| r.index(u).and_then(|i| Some((r.high[i], *r.low.get(i)?)))) else { return };
        let top = if old == height { highest_rock(height) } else { (old - 0.5) as i32 };
        if highest < top {
            return;
        }
        // Over its last top it was open, and is where nothing was edited.
        let new = dug_top_from(edits, self.footprint.world(c), height, highest).unwrap_or(height);
        if new == old {
            return;
        }
        for row in &mut self.lines[line] {
            if let Some(low) = row.index(u).and_then(|i| row.low.get_mut(i)) {
                *low = new;
            }
        }
        let step = self.footprint.step() as f32;
        for k in 1..=NEAR {
            let Some(i) = self.index(c + IVec2::new(k, -k)) else { continue };
            let below = k as f32 * step;
            // Higher, it may be the highest now; lower, only if it was.
            if new - below > self.near[i] {
                self.near[i] = new - below;
                touched.push(i);
            } else if old - below >= self.near[i] {
                self.near[i] = self.near_of(self.column(i));
                touched.push(i);
            }
        }
        if d % EVERY != 0 {
            return;
        }
        let edit_reach = EDIT_REACH as i32 / self.footprint.step();
        for b in 0..self.bands.len() {
            let Band { from, to, apart } = self.bands[b];
            if from >= edit_reach || u.rem_euclid(apart) != 0 {
                continue;
            }
            // Places `u + k` on the diagonal that read it: twice that, as `w` is by halves.
            let (first, last) = (d + self.w_first(), d + self.w_first() + self.across() as i32 - 1);
            for twice in first.max(2 * (u + from) + 1)..=last.min(2 * (u + to.min(edit_reach))) {
                let w = twice - d;
                let slot = (w - self.w_first()) as usize + self.across() * (line / EVERY as usize);
                if self.far[slot].is_nan() {
                    continue;
                }
                let below = (twice - 2 * u) as f32 * 0.5 * step;
                if new - below > self.far[slot] {
                    self.far[slot] = new - below;
                } else if old - below >= self.far[slot] {
                    self.far[slot] = self.far_of(d, w);
                } else {
                    continue;
                }
                touched.extend((d - EVERY + 1..d + EVERY).filter(|own| (own + w) % 2 == 0).filter_map(|own| self.index(IVec2::new((own + w) / 2, (own - w) / 2))));
            }
        }
    }

    fn index(&self, c: IVec2) -> Option<usize> {
        let at = c - self.footprint.min;
        (at.cmpge(IVec2::ZERO).all() && at.cmplt(self.footprint.n.as_ivec2()).all()).then(|| at.x as usize + self.footprint.n.x as usize * at.y as usize)
    }

    fn column(&self, i: usize) -> IVec2 {
        let n = self.footprint.n.x as usize;
        self.footprint.min + IVec2::new((i % n) as i32, (i / n) as i32)
    }

    fn w_first(&self) -> i32 {
        self.area.lo.x - self.area.hi.y
    }

    /// How many `w` the footprint has.
    fn across(&self) -> usize {
        (self.area.hi.x - self.area.lo.y - self.w_first() + 1) as usize
    }

    fn near_of(&self, c: IVec2) -> f32 {
        let row = &self.lines[(c.x + c.y - self.area.d_first) as usize][0];
        let end = (c.x - row.first) as usize;
        let step = self.footprint.step() as f32;
        (1..=NEAR as usize).fold(f32::MIN, |top, k| top.max(row.low[end - k] - k as f32 * step))
    }

    fn far_of(&self, d: i32, w: i32) -> f32 {
        let step = self.footprint.step() as f32;
        let edit_reach = EDIT_REACH / step;
        let rows = &self.lines[(d - self.area.d_first) as usize][1..];
        self.bands.iter().zip(rows).fold(f32::MIN, |top, (band, row)| {
            band.read_from(d + w).fold(top, |top, m| {
                let (i, k) = ((m - row.first) as usize, (d + w - 2 * m * band.apart) as f32 * 0.5);
                let height = if k <= edit_reach { row.low[i] } else { row.high[i] };
                top.max(height - k * step)
            })
        })
    }

    /// `C` of column `i`, from what the steps cast on it.
    fn cast_on(&self, i: usize) -> f32 {
        let c = self.column(i);
        let (d, w) = (c.x + c.y, c.x - c.y);
        let at = |d: i32| self.far[(w - self.w_first()) as usize + self.across() * ((d - self.area.d_first) / EVERY) as usize];
        let (under, past) = (d.div_euclid(EVERY) * EVERY, d.rem_euclid(EVERY));
        let away = if past == 0 { at(under) } else { at(under).lerp(at(under + EVERY), past as f32 / EVERY as f32) };
        self.near[i].max(away)
    }
}
