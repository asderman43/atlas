//! A chunk as N³ bricks, a bit each: every sample in it is solid. A line stops at such a
//! brick: proven, whatever the brick's size. A second bit marks bricks the surface
//! passes through.

use bevy_math::prelude::*;

use atlas_mesh::Masks;

use super::{all_solid, any_cut, Meta, Pass, CELLS};

/// When a line has met a chunk's surface.
pub const TOUCH: u8 = 0;
/// Only where it stops, or passes a brick with surface that has no solid one beside it
/// (what is thin would never stop a line).
pub const STOP: u8 = 1;

#[derive(PartialEq, Eq)]
pub struct Bricks<const N: usize, const RULE: u8> {
    solid: Box<[u64]>,
    surface: Box<[u64]>,
}

fn bit(of: &[u64], i: usize) -> bool {
    of[i >> 6] >> (i & 63) & 1 != 0
}

impl<const N: usize, const RULE: u8> Bricks<N, RULE> {
    pub(super) fn solid(&self, i: usize) -> bool {
        bit(&self.solid, i)
    }

    pub(super) fn surface(&self, i: usize) -> bool {
        bit(&self.surface, i)
    }
}

impl<const N: usize, const RULE: u8> Meta for Bricks<N, RULE> {
    fn of(masks: &Masks) -> Self {
        let words = (N * N * N).div_ceil(64);
        let (mut solid, mut surface) = (vec![0u64; words], vec![0u64; words]);
        let b = CELLS / N;
        let each = |f: &mut dyn FnMut(usize, [usize; 3])| (0..N * N * N).for_each(|i| f(i, [i % N, i / N % N, i / (N * N)]));
        each(&mut |i, c| {
            let lo = c.map(|v| v * b);
            let hi = lo.map(|v| v + b);
            if all_solid(masks, lo, hi) {
                solid[i >> 6] |= 1 << (i & 63);
            } else if any_cut(masks, lo, hi) {
                surface[i >> 6] |= 1 << (i & 63);
            }
        });
        if RULE == STOP {
            let all = surface.clone();
            each(&mut |i, c| {
                let beside = |j: usize| {
                    let q = [c[0] + j % 3, c[1] + j / 3 % 3, c[2] + j / 9];
                    q.iter().all(|v| (1..=N).contains(v)) && bit(&solid, q[0] - 1 + N * (q[1] - 1 + N * (q[2] - 1)))
                };
                if bit(&all, i) && (0..27).any(beside) {
                    surface[i >> 6] &= !(1 << (i & 63));
                }
            });
        }
        Bricks { solid: solid.into(), surface: surface.into() }
    }

    fn pick(&self, random: [f32; 4]) -> Option<Vec3> {
        let start = (random[0] * (N * N * N) as f32) as usize;
        let words = self.surface.len();
        let (w, bits) = (0..=words).find_map(|i| {
            let w = (start / 64 + i) % words;
            let bits = self.surface[w] & if i == 0 { u64::MAX << (start % 64) } else { u64::MAX };
            (bits != 0).then_some((w, bits))
        })?;
        let i = w * 64 + bits.trailing_zeros() as usize;
        Some((Vec3::new((i % N) as f32, (i / N % N) as f32, (i / (N * N)) as f32) + Vec3::new(random[1], random[2], random[3])) * (CELLS / N) as f32)
    }

    fn pass_fine(&self, masks: &Masks, a: Vec3, d: Vec3, length: f32, inside: bool, meets: f32) -> (Pass, bool) {
        super::fine::pass(self, masks, a, d, length, inside, meets)
    }

    fn bytes(&self) -> usize {
        (self.solid.len() + self.surface.len()) * 8
    }

    fn pass(&self, a: Vec3, d: Vec3, length: f32, inside: bool) -> Pass {
        let scale = N as f32 / CELLS as f32;
        let (a, length) = (a * scale, length * scale);
        let mut c = a.floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(N as i32 - 1));
        let step = d.signum().as_ivec3();
        let each = d.abs().recip();
        let next = |i: usize| if d[i] == 0.0 { f32::INFINITY } else { ((c[i] + (d[i] > 0.0) as i32) as f32 - a[i]) / d[i] };
        let mut next = Vec3::new(next(0), next(1), next(2));
        let stride = IVec3::new(1, N as i32, (N * N) as i32);
        let mut i = c.dot(stride);
        let mut meets = false;
        let mut first = true;
        loop {
            if bit(&self.solid, i as usize) {
                return Pass { meets: meets || !first, stops: true, at_once: first || (inside && !meets), at: 0.0 };
            }
            meets |= bit(&self.surface, i as usize);
            first = false;
            let axis = if next.x <= next.y && next.x <= next.z { 0 } else if next.y <= next.z { 1 } else { 2 };
            if next[axis] >= length {
                break;
            }
            c[axis] += step[axis];
            if c[axis] < 0 || c[axis] >= N as i32 {
                break;
            }
            i += step[axis] * stride[axis];
            next[axis] += each[axis];
        }
        Pass { meets, stops: false, at_once: false, at: 0.0 }
    }
}
