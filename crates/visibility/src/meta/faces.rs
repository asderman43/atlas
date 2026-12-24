//! Metadata that only knows a chunk by its faces: where a line comes in, and where it
//! would go out.

use bevy_math::prelude::*;

use atlas_mesh::Masks;
use atlas_voxel::APRON;

use super::{Meta, Pass, CELLS};

/// The face a point on the chunk's box lies on, and its tile there.
fn tile(p: Vec3, n: usize) -> (usize, usize) {
    let size = CELLS as f32;
    let (mut face, mut best) = (0, f32::INFINITY);
    for f in 0..6 {
        let off = if f % 2 == 0 { p[f / 2] } else { size - p[f / 2] };
        if off < best {
            (face, best) = (f, off);
        }
    }
    let (u, v) = ([1, 0, 0][face / 2], [2, 2, 1][face / 2]);
    let at = |x: f32| ((x * n as f32 / size).max(0.0) as usize).min(n - 1);
    (face, at(p[u]) + n * at(p[v]))
}

/// Whether a line from `a` to `b` (owned cells) meets a solid sample, one at a time.
fn blocked(masks: &Masks, a: Vec3, b: Vec3) -> bool {
    let n = (a.distance(b)).ceil().max(1.0) as usize;
    let step = (b - a) / n as f32;
    let mut p = a + APRON as f32 + 0.5;
    for _ in 0..=n {
        let s = p.as_uvec3();
        if masks.row(s.y as usize & 63, s.z as usize & 63) >> (s.x & 63) & 1 != 0 {
            return true;
        }
        p += step;
    }
    false
}

/// For each two of the 6 T² face tiles, a bit: some straight line joins them. `T = 1` is
/// Minecraft's fifteen bits, but by straight lines, not by air.
pub struct Shafts<const T: usize> {
    open: Box<[u64]>,
}

/// Lines tried for each two tiles.
const LINES: usize = 12;

impl<const T: usize> Shafts<T> {
    const TILES: usize = 6 * T * T;

    fn index(a: usize, b: usize) -> usize {
        let (a, b) = (a.min(b), a.max(b));
        b * (b - 1) / 2 + a
    }

    fn place(tile: usize, u: f32, v: f32) -> Vec3 {
        let (face, i) = (tile / (T * T), tile % (T * T));
        let size = CELLS as f32 / T as f32;
        let mut p = Vec3::ZERO;
        p[face / 2] = if face % 2 == 0 { 0.0 } else { CELLS as f32 };
        p[[1, 0, 0][face / 2]] = ((i % T) as f32 + u) * size;
        p[[2, 2, 1][face / 2]] = ((i / T) as f32 + v) * size;
        p
    }
}

impl<const T: usize> Meta for Shafts<T> {
    fn of(masks: &Masks) -> Self {
        let mut open = vec![0u64; (Self::TILES * (Self::TILES - 1) / 2).div_ceil(64)];
        for b in 1..Self::TILES {
            for a in (0..b).filter(|a| a / (T * T) != b / (T * T)) {
                let through = (0..LINES).any(|i| {
                    let r = |k: usize| ((i * k + a * 7 + b * 3) as f32 * 0.618_034 + 0.5 / LINES as f32).fract();
                    !blocked(masks, Self::place(a, (i as f32 + 0.5) / LINES as f32, r(1)), Self::place(b, r(2), r(5)))
                });
                if through {
                    let i = Self::index(a, b);
                    open[i >> 6] |= 1 << (i & 63);
                }
            }
        }
        Shafts { open: open.into() }
    }

    fn bytes(&self) -> usize {
        self.open.len() * 8
    }

    fn pass(&self, a: Vec3, d: Vec3, length: f32, inside: bool) -> Pass {
        // It can't be said where the eye's own chunk stops a line.
        if inside {
            return Pass { meets: true, stops: false, at_once: false, at: 0.0 };
        }
        let ((fa, ta), (fb, tb)) = (tile(a, T), tile(a + d * length, T));
        let (a, b) = (fa * T * T + ta, fb * T * T + tb);
        let i = if a == b { return Pass::default() } else { Self::index(a, b) };
        let stops = self.open[i >> 6] >> (i & 63) & 1 == 0;
        Pass { meets: stops, stops, at_once: false, at: 0.0 }
    }
}

/// Three pictures of the chunk, T×T, along each axis, a bit: every line straight along it
/// meets something solid. A line is taken by the axis it runs most along.
pub struct Cards<const T: usize> {
    shut: Box<[u64]>,
}

impl<const T: usize> Meta for Cards<T> {
    fn of(masks: &Masks) -> Self {
        let mut shut = vec![0u64; (3 * T * T).div_ceil(64)];
        let b = CELLS / T;
        for i in 0..3 * T * T {
            let (axis, u, v) = (i / (T * T), i % T * b, i / T % T * b);
            let all = (v..v + b).all(|v| (u..u + b).all(|u| {
                (0..CELLS).any(|w| {
                    let c = [[w, u, v], [u, w, v], [u, v, w]][axis];
                    masks.row(c[1] + APRON, c[2] + APRON) >> (c[0] + APRON) & 1 != 0
                })
            }));
            shut[i >> 6] |= (all as u64) << (i & 63);
        }
        Cards { shut: shut.into() }
    }

    fn bytes(&self) -> usize {
        self.shut.len() * 8
    }

    fn pass(&self, a: Vec3, d: Vec3, length: f32, inside: bool) -> Pass {
        if inside {
            return Pass { meets: true, stops: false, at_once: false, at: 0.0 };
        }
        let e = d.abs();
        let axis = if e.x >= e.y && e.x >= e.z { 0 } else if e.y >= e.z { 1 } else { 2 };
        let at = |x: f32| ((x * T as f32 / CELLS as f32).max(0.0) as usize).min(T - 1);
        let (u, v) = ([1, 0, 0][axis], [2, 2, 1][axis]);
        // In the middle of its way through.
        let p = a + d * length * 0.5;
        let i = at(p[u]) + T * at(p[v]) + T * T * axis;
        let stops = self.shut[i >> 6] >> (i & 63) & 1 != 0 && length > CELLS as f32 * 0.5;
        Pass { meets: stops, stops, at_once: false, at: 0.0 }
    }
}
