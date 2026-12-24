//! A chunk as solid tiles on planes across it: N planes along each axis, N×N tiles a
//! plane, a bit each: every sample of the tile is solid. A line that crosses such a tile
//! stops: proven. Rock needs only be wide, not thick, to have one.

use bevy_math::prelude::*;

use atlas_mesh::Masks;

use super::{all_solid, any_cut, Meta, Pass, CELLS};

pub struct Slices<const N: usize> {
    /// Per axis, plane by plane; a plane's tiles along the other two axes in order.
    tiles: Box<[u64]>,
    surface: Box<[u64]>,
}

fn bit(of: &[u64], i: usize) -> bool {
    of[i >> 6] >> (i & 63) & 1 != 0
}

const OTHERS: [[usize; 2]; 3] = [[1, 2], [0, 2], [0, 1]];

impl<const N: usize> Meta for Slices<N> {
    fn of(masks: &Masks) -> Self {
        let b = CELLS / N;
        let (mut tiles, mut surface) = (vec![0u64; (3 * N * N * N).div_ceil(64)], vec![0u64; (N * N * N).div_ceil(64)]);
        for i in 0..N * N * N {
            let c = [i % N, i / N % N, i / (N * N)];
            for (axis, [u, v]) in OTHERS.into_iter().enumerate() {
                // The plane through the middle of the bricks.
                let (mut lo, mut hi) = (c.map(|v| v * b), c.map(|v| v * b + b));
                (lo[axis], hi[axis]) = (c[axis] * b + b / 2, c[axis] * b + b / 2);
                if all_solid(masks, lo, hi) {
                    let j = c[u] + N * (c[v] + N * (c[axis] + N * axis));
                    tiles[j >> 6] |= 1 << (j & 63);
                }
            }
            if any_cut(masks, c.map(|v| v * b), c.map(|v| v * b + b)) {
                surface[i >> 6] |= 1 << (i & 63);
            }
        }
        Slices { tiles: tiles.into(), surface: surface.into() }
    }

    fn bytes(&self) -> usize {
        (self.tiles.len() + self.surface.len()) * 8
    }

    fn pass(&self, a: Vec3, d: Vec3, length: f32, _inside: bool) -> Pass {
        let b = (CELLS / N) as f32;
        let mut stop = f32::INFINITY;
        for (axis, [u, v]) in OTHERS.into_iter().enumerate() {
            if d[axis].abs() < 1e-6 {
                continue;
            }
            let half = (CELLS / N / 2) as f32;
            let up = d[axis] > 0.0;
            let mut k = if up { ((a[axis] - half) / b).ceil() } else { ((a[axis] - half) / b).floor() };
            loop {
                let t = (k * b + half - a[axis]) / d[axis];
                if !(0.0..N as f32).contains(&k) || t > length.min(stop) {
                    break;
                }
                let p = (a + d * t) / b;
                let (i, j) = ((p[u].max(0.0) as usize).min(N - 1), (p[v].max(0.0) as usize).min(N - 1));
                if bit(&self.tiles, i + N * (j + N * (k as usize + N * axis))) {
                    stop = t;
                    break;
                }
                k += if up { 1.0 } else { -1.0 };
            }
        }
        // Surface on the way, half a brick at a time.
        let end = length.min(stop);
        let meets = (0..=(end / (b * 0.5)) as usize).any(|i| {
            let c = ((a + d * (i as f32 * b * 0.5).min(end)) / b).as_ivec3().clamp(IVec3::ZERO, IVec3::splat(N as i32 - 1));
            bit(&self.surface, (c.x + N as i32 * (c.y + N as i32 * c.z)) as usize)
        });
        Pass { meets, stops: stop.is_finite(), at_once: false, at: if stop.is_finite() { stop } else { 0.0 } }
    }
}
