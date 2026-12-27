//! The heights a footprint's shadow is worked out from, in rows along the diagonals the sun shines
//! along, and what they cast: each height is held against all the columns it may shade at once.
//! Which columns these are is `sweep.rs`'s to say.

use bevy_math::prelude::*;

use crate::lanes::{on_lanes, Lanes};

use super::{known::Known, sweep::{Area, Band, Heights, EVERY}, EDIT_REACH, RAISED_FROM};

/// Columns `u = apart · (first + i)` of a diagonal, and where their heights are.
#[derive(Clone, Copy)]
pub(super) struct Row {
    pub(super) d: i32,
    /// The far band it is for.
    pub(super) band: Option<u8>,
    pub(super) apart: i32,
    pub(super) first: i32,
    at: u32,
    n: u32,
}

impl Row {
    pub(super) fn range(&self) -> std::ops::Range<usize> {
        self.at as usize..(self.at + self.n) as usize
    }

    /// Where the height of column `u` is, if the row has it.
    pub(super) fn index(&self, u: i32) -> Option<usize> {
        let i = u.div_euclid(self.apart) - self.first;
        (u.rem_euclid(self.apart) == 0 && (0..self.n as i32).contains(&i)).then_some(self.at as usize + i as usize)
    }

    /// The level's columns of the row.
    pub(super) fn columns(&self) -> impl Iterator<Item = IVec2> + use<> {
        let Row { d, apart, first, n, .. } = *self;
        (first..first + n as i32).map(move |m| IVec2::new(m * apart, d - m * apart))
    }
}

/// Every row a footprint's shadow is worked out from: of each diagonal the near steps', then, where
/// far steps are asked, one a band.
pub(super) struct Rows {
    rows: Vec<Row>,
    bands: Vec<Band>,
}

impl Rows {
    pub(super) fn of(area: &Area) -> Rows {
        let bands: Vec<Band> = Band::all(area.reach).collect();
        let (mut rows, mut at) = (Vec::with_capacity(area.line(area.d_last) * 3 + 8), 0);
        let mut add = |d, band, apart, first: i32, end: i32| {
            let n = (end - first).max(0) as u32;
            rows.push(Row { d, band, apart, first, at, n });
            at += n;
        };
        for d in area.d_first..=area.d_last {
            let (from, to) = area.on(d).map_or((0, 0), |(from, to)| (from - area.near(), to));
            add(d, None, 1, from, to);
            if d % EVERY == 0 {
                let (first, last) = area.taking(d);
                for (b, band) in bands.iter().enumerate() {
                    let (from, to) = if first > last { (0, 0) } else { (band.read_from(d + first).start, band.read_from(d + last).end) };
                    add(d, Some(b as u8), band.apart, from, to);
                }
            }
        }
        Rows { rows, bands }
    }

    pub(super) fn bytes(&self) -> usize {
        size_of_val(&self.rows[..])
    }

    pub(super) fn all(&self) -> &[Row] {
        &self.rows
    }

    pub(super) fn bands(&self) -> &[Band] {
        &self.bands
    }

    /// A line's rows.
    pub(super) fn of_line(&self, line: usize) -> &[Row] {
        let (each, far) = (self.bands.len(), line.is_multiple_of(EVERY as usize));
        let first = line + each * line.div_ceil(EVERY as usize);
        &self.rows[first..first + 1 + if far { each } else { 0 }]
    }

    /// Their heights, one row after another: those `known`, and the rest asked in one call. Then
    /// those of the footprint's own columns, x first, if it is tested over them.
    pub(super) fn heights(&self, area: &Area, heights: &Heights, known: Option<&Known>) -> (Vec<f32>, Vec<f32>) {
        let f = area.footprint;
        let raised = f.level >= RAISED_FROM;
        let own = || (area.lo.y..=area.hi.y).flat_map(|z| (area.lo.x..=area.hi.x).map(move |x| IVec2::new(x, z)));
        let count = self.rows.last().map_or(0, |r| r.range().end);
        let mut out = vec![f32::NAN; count + if raised { (f.n.x * f.n.y) as usize } else { 0 }];
        let open = known.map(|k| k.open(area, self, raised));
        if let Some(open) = &open {
            open.read(self, &mut out[..count]);
            if raised {
                open.read_own(area, &mut out[count..]);
            }
        }
        let (mut missing, mut places) = (Vec::new(), Vec::new());
        let columns = self.rows.iter().flat_map(Row::columns).chain(raised.then(own).into_iter().flatten());
        for ((i, h), c) in out.iter().enumerate().zip(columns) {
            if h.is_nan() {
                missing.push(i as u32);
                places.push(f.world(c).as_vec2());
            }
        }
        if !places.is_empty() {
            let mut found = Vec::with_capacity(places.len() + 8);
            heights(&places, &mut found);
            missing.iter().zip(found).for_each(|(&i, h)| out[i as usize] = h);
            if let Some(open) = &open {
                open.keep(self, &out[..count]);
                if raised {
                    open.keep_own(area, &out[count..]);
                }
            }
        }
        let own = out.split_off(count);
        (out, own)
    }
}

/// The heights a shadow is cast from: the generator's, and with what was dug, for those within an
/// edit's reach.
#[derive(Clone, Copy)]
pub(super) struct Tops<'a> {
    pub(super) high: &'a [f32],
    pub(super) low: Option<&'a [f32]>,
}

/// What is cast on places nothing was held against yet.
const NOTHING: f32 = f32::MIN;

impl Rows {
    /// The highest the near steps cast on each column of the footprint, x first, and the far ones on
    /// each place of the far lines, by `w` ([`Area::w_first`] on). Of these only the ones that take
    /// from the line ([`Area::taking`]) are whole.
    pub(super) fn cast(&self, area: &Area, tops: Tops) -> (Vec<f32>, Vec<f32>) {
        let n = area.footprint.n;
        let far_lines = if self.bands.is_empty() { 0 } else { area.line(area.d_last) / EVERY as usize + 1 };
        let (mut near, mut far) = (vec![NOTHING; (n.x * n.y) as usize], vec![NOTHING; area.across() * far_lines]);
        cast_lines(self, area, tops, &mut near, &mut far);
        (near, far)
    }
}

on_lanes! {
    fn cast_lines(rows: &Rows, area: &Area, tops: Tops, near: &mut [f32], far: &mut [f32]) -> () = cast_lines_on
}

#[inline(always)]
fn cast_lines_on<V: Lanes>(rows: &Rows, area: &Area, tops: Tops, near: &mut [f32], far: &mut [f32]) {
    let (n, across) = (area.footprint.n.x as usize, area.across());
    let mut room = Vec::new();
    // Whole lanes, so some places over.
    let mut on_line = vec![0.0; area.footprint.n.x.min(area.footprint.n.y) as usize + V::N];
    let mut places = vec![V::all(0.0); across.div_ceil(V::N)];
    for d in area.d_first..=area.d_last {
        let line = area.line(d);
        if let Some((from, to)) = area.on(d) {
            let count = (to - from + 1) as usize;
            near_line::<V>(rows.of_line(line)[0], area, tops, &mut room, &mut on_line[..count.next_multiple_of(V::N)]);
            // (One on along x is one back along z.)
            let first = area.index(IVec2::new(from, d - from));
            on_line[..count].iter().enumerate().for_each(|(i, top)| near[first + i - i * n] = *top);
        }
        if !far.is_empty() && line.is_multiple_of(EVERY as usize) {
            far_line::<V>(rows, area, line, tops, &mut places);
            let mut last = [0.0; 8];
            for (places, out) in places.iter().zip(far[across * (line / EVERY as usize)..][..across].chunks_mut(V::N)) {
                places.store(&mut last);
                out.copy_from_slice(&last[..out.len()]);
            }
        }
    }
}

/// The highest that the columns before each of a line's cast on it, a step lower each.
/// (Functions, not closures: these aren't inlined for sure, and then not compiled for AVX2.)
#[inline(always)]
fn near_line<V: Lanes>(row: Row, area: &Area, tops: Tops, room: &mut Vec<f32>, out: &mut [f32]) {
    let (steps, reach) = (area.near() as usize, (EDIT_REACH / area.footprint.step() as f32) as usize);
    out.fill(NOTHING);
    let near = steps.min(if tops.low.is_some() { reach } else { steps });
    near_steps::<V>(&tops.low.unwrap_or(tops.high)[row.range()], area, 1..near + 1, room, out);
    if near < steps {
        near_steps::<V>(&tops.high[row.range()], area, near + 1..steps + 1, room, out);
    }
}

#[inline(always)]
fn near_steps<V: Lanes>(heights: &[f32], area: &Area, of: std::ops::Range<usize>, room: &mut Vec<f32>, out: &mut [f32]) {
    let (steps, step) = (area.near() as usize, area.footprint.step() as f32);
    room.clear();
    room.extend_from_slice(heights);
    room.resize(steps + out.len(), NOTHING);
    for (i, out) in out.chunks_exact_mut(V::N).enumerate() {
        let mut top = V::load(out);
        for k in of.clone() {
            top = top.max(V::load(&room[steps + V::N * i - k..]) - V::all(k as f32 * step));
        }
        top.store(out);
    }
}

/// The highest the far steps cast on each place of a far line.
#[inline(always)]
fn far_line<V: Lanes>(rows: &Rows, area: &Area, line: usize, tops: Tops, out: &mut [V]) {
    for out in out.iter_mut() {
        *out = V::all(NOTHING);
    }
    let half_step = 0.5 * area.footprint.step() as f32;
    let reach = (2.0 * EDIT_REACH / area.footprint.step() as f32) as i32;
    for (row, band) in rows.of_line(line)[1..].iter().zip(&rows.bands) {
        let (from, to) = (2 * band.from + 1, 2 * band.to);
        // Up to where a dug column counts as dug.
        let low = tops.low.filter(|_| from <= reach).map(|low| (low, to.min(reach)));
        for (m, i) in (row.first..).zip(row.range()) {
            // Half steps from the column to the place at the first `w`; each next one is one more.
            let zero = row.d + area.w_first() - 2 * m * band.apart;
            if let Some((low, to)) = low {
                far_steps(low[i], zero, from, to, half_step, out);
            }
            let from = low.map_or(from, |(_, to)| to + 1);
            if from <= to {
                far_steps(tops.high[i], zero, from, to, half_step, out);
            }
        }
    }
}

/// What a column of height `h` casts on the places from `from` to `to` half steps from it.
#[inline(always)]
fn far_steps<V: Lanes>(h: f32, zero: i32, from: i32, to: i32, half_step: f32, out: &mut [V]) {
    let (a, b) = ((from - zero).max(0), (to - zero).min((V::N * out.len()) as i32 - 1));
    if a > b {
        return;
    }
    let ramp = V::load(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
    let (h, half_step, from, to) = (V::all(h), V::all(half_step), V::all(from as f32), V::all(to as f32));
    for k in a as usize / V::N..=b as usize / V::N {
        let half = V::all((zero + (V::N * k) as i32) as f32) + ramp;
        let on = V::and(from.le(half), half.le(to));
        out[k] = out[k].max(V::pick(on, h - half * half_step, V::all(NOTHING)));
    }
}
