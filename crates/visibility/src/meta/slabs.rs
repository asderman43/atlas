//! A chunk as T×T columns, each with the thickest run of heights at which all of the
//! column is solid. A line that gets into a run stops: proven.

use bevy_math::prelude::*;

use atlas_mesh::Masks;

use super::{all_solid, any_cut, Meta, Pass, CELLS};

pub struct Slabs<const T: usize> {
    /// Per column, the run's first and last sample height (`from > to`: none), and the
    /// cells the surface lies between.
    runs: Box<[[u8; 4]]>,
}

impl<const T: usize> Meta for Slabs<T> {
    fn of(masks: &Masks) -> Self {
        let b = CELLS / T;
        let runs = (0..T * T).map(|i| {
            let (x, z) = (i % T * b, i / T * b);
            let mut best = [1u8, 0];
            let mut from = None;
            for y in 0..=CELLS + 1 {
                let solid = y <= CELLS && all_solid(masks, [x, y, z], [x + b, y, z + b]);
                match (solid, from) {
                    (true, None) => from = Some(y),
                    (false, Some(f)) => {
                        if best[0] > best[1] || y - 1 - f > (best[1] - best[0]) as usize {
                            best = [f as u8, y as u8 - 1];
                        }
                        from = None;
                    }
                    _ => {}
                }
            }
            let cut = |y: &usize| any_cut(masks, [x, *y, z], [x + b, *y + 1, z + b]);
            let (lo, hi) = ((0..CELLS).find(cut).unwrap_or(CELLS), (0..CELLS).rev().find(cut).map_or(0, |y| y + 1));
            [best[0], best[1], lo as u8, hi as u8]
        });
        Slabs { runs: runs.collect() }
    }

    fn bytes(&self) -> usize {
        self.runs.len() * 4
    }

    fn pass(&self, a: Vec3, d: Vec3, length: f32, inside: bool) -> Pass {
        let b = (CELLS / T) as f32;
        let mut t = 0.0f32;
        let mut meets = false;
        while t < length {
            let p = a + d * (t + 1e-3);
            let c = [p.x, p.z].map(|v| ((v / b).max(0.0) as usize).min(T - 1));
            let edge = |v: f32, d: f32, c: usize| if d == 0.0 { f32::INFINITY } else { ((c + (d > 0.0) as usize) as f32 * b - v) / d };
            let out = edge(a.x, d.x, c[0]).min(edge(a.z, d.z, c[1])).max(t + 1e-2).min(length);
            let [from, to, lo, hi] = self.runs[c[0] + T * c[1]].map(|v| v as f32);
            let (y0, y1) = (a.y + d.y * t, a.y + d.y * out);
            let (low, high) = (y0.min(y1), y0.max(y1));
            if from < to && low < to && high > from {
                let at_once = t == 0.0 && !inside && (from..=to).contains(&y0);
                return Pass { meets: meets || !at_once, stops: true, at_once, at: t };
            }
            meets |= low <= hi && high >= lo;
            t = out;
        }
        Pass { meets, stops: false, at_once: false, at: t }
    }
}
