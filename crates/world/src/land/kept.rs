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

use super::{edited::{dug_top_from, highest_rock}, known::Known, lit, rows::{Rows, Tops}, sweep::{between_lines, Area, Band, Heights, EVERY, NEAR}, Footprint, EDIT_REACH, RAISED_FROM};
use crate::{edits::bits::EditBits, generator::WorldGen};

pub struct KeptShadow {
    area: Area,
    rows: Rows,
    /// The generator's heights, row after row.
    high: Vec<f32>,
    /// With what was dug. (Out of an edit's reach nobody reads them.)
    low: Vec<f32>,
    /// The highest the near steps cast on each column, x first.
    near: Vec<f32>,
    /// The highest the far steps cast on a far diagonal at `w`, a line after another.
    far: Vec<f32>,
    caster: Vec<f32>,
}

impl KeptShadow {
    /// Of a level under [`RAISED_FROM`].
    pub fn new(gen: &WorldGen, footprint: Footprint, edits: &EditBits) -> Self {
        Self::over(&|at, out| gen.heights_at(at, out), footprint, edits, None)
    }

    pub(super) fn over(heights: &Heights, footprint: Footprint, edits: &EditBits, known: Option<&Known>) -> Self {
        debug_assert!(footprint.level < RAISED_FROM, "level {} is tested over its own ground too", footprint.level);
        let area = Area::new(footprint);
        let rows = Rows::of(&area);
        let (high, _) = rows.heights(&area, heights, known);
        let columns = rows.all().iter().flat_map(|r| r.columns());
        let low: Vec<f32> = columns.zip(&high).map(|(c, h)| dug_top_from(edits, footprint.world(c), *h, i32::MAX).unwrap_or(*h)).collect();
        let (near, far) = rows.cast(&area, Tops { high: &high, low: Some(&low) });
        let mut kept = KeptShadow { area, rows, high, low, caster: near.clone(), near, far };
        for i in 0..kept.caster.len() {
            kept.caster[i] = kept.cast_on(i);
        }
        kept
    }

    /// `C` of each column, x first.
    pub fn casters(&self) -> &[f32] {
        &self.caster
    }

    /// [`LandShadow::sun`](super::LandShadow::sun), to the bit.
    pub fn sun(&self, world: Vec3) -> f32 {
        lit(world.y, self.area.footprint.between(&self.caster, world))
    }

    /// What it takes in memory.
    pub fn bytes(&self) -> usize {
        4 * (self.high.len() + self.low.len() + self.near.len() + self.far.len() + self.caster.len()) + self.rows.bytes()
    }

    /// Samples in the world box `lo..=hi`, and no others, were edited, as `edits` has them now.
    /// The lowest and highest value of `C`, old or new, where it changed.
    pub fn edited(&mut self, edits: &EditBits, lo: IVec3, hi: IVec3) -> Option<(f32, f32)> {
        let step = self.area.footprint.step();
        let zero = self.area.footprint.world(IVec2::ZERO).x;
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
        let line = self.area.line(d);
        // (The near steps', and those of far ones an edit reaches: the others' `low` isn't read.)
        let edit_reach = EDIT_REACH as i32 / self.area.footprint.step();
        let reached = self.rows.of_line(line).iter().filter(|r| r.band.is_none_or(|b| self.rows.bands()[b as usize].from < edit_reach));
        let places: Vec<usize> = reached.filter_map(|r| r.index(u)).collect();
        let Some(&first) = places.first() else { return };
        let (height, old) = (self.high[first], self.low[first]);
        let top = if old == height { highest_rock(height) } else { (old - 0.5) as i32 };
        if highest < top {
            return;
        }
        // Over its last top it was open, and is where nothing was edited.
        let new = dug_top_from(edits, self.area.footprint.world(c), height, highest).unwrap_or(height);
        if new == old {
            return;
        }
        places.into_iter().for_each(|i| self.low[i] = new);
        let step = self.area.footprint.step() as f32;
        for k in 1..=NEAR {
            let Some(i) = self.index(c + IVec2::new(k, -k)) else { continue };
            let below = k as f32 * step;
            // Higher, it may be the highest now; lower, only if it was.
            if new - below > self.near[i] {
                self.near[i] = new - below;
                touched.push(i);
            } else if old - below >= self.near[i] {
                self.near[i] = self.near_of(self.area.column(i));
                touched.push(i);
            }
        }
        if d % EVERY != 0 {
            return;
        }
        let (w_first, w_last) = self.area.taking(d);
        for b in 0..self.rows.bands().len() {
            let Band { from, to, apart } = self.rows.bands()[b];
            if from >= edit_reach || u.rem_euclid(apart) != 0 {
                continue;
            }
            // Places `u + k` on the diagonal that read it: twice that, as `w` is by halves.
            let (first, last) = (d + w_first, d + w_last);
            for twice in first.max(2 * (u + from) + 1)..=last.min(2 * (u + to.min(edit_reach))) {
                let w = twice - d;
                let slot = (w - self.area.w_first()) as usize + self.area.across() * (line / EVERY as usize);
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
        let at = c - self.area.lo;
        (at.cmpge(IVec2::ZERO).all() && c.cmple(self.area.hi).all()).then(|| self.area.index(c))
    }

    fn near_of(&self, c: IVec2) -> f32 {
        let row = self.rows.of_line(self.area.line(c.x + c.y))[0];
        let end = row.range().start + (c.x - row.first) as usize;
        let step = self.area.footprint.step() as f32;
        (1..=NEAR as usize).fold(f32::MIN, |top, k| top.max(self.low[end - k] - k as f32 * step))
    }

    fn far_of(&self, d: i32, w: i32) -> f32 {
        let step = self.area.footprint.step() as f32;
        let edit_reach = EDIT_REACH / step;
        let rows = &self.rows.of_line(self.area.line(d))[1..];
        self.rows.bands().iter().zip(rows).fold(f32::MIN, |top, (band, row)| {
            band.read_from(d + w).fold(top, |top, m| {
                let (i, k) = (row.range().start + (m - row.first) as usize, (d + w - 2 * m * band.apart) as f32 * 0.5);
                let height = if k <= edit_reach { self.low[i] } else { self.high[i] };
                top.max(height - k * step)
            })
        })
    }

    /// `C` of column `i`, from what the steps cast on it.
    fn cast_on(&self, i: usize) -> f32 {
        self.near[i].max(between_lines(&self.area, &self.far, self.area.column(i)))
    }
}
