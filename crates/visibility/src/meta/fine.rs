//! A line through a chunk's own samples, cell by cell, but only in the bricks the surface
//! passes through: the chunk's bricks say where that is.
//!
//! Within a cell the surface is taken as where the eight samples, solid or not, blend to
//! a half: within half a cell of the mesh, neither early nor late as a rule.

use bevy_math::prelude::*;

use atlas_mesh::Masks;
use atlas_voxel::APRON;

use super::{bricks::Bricks, Pass, CELLS};

/// How solid a cell must be where a line passes for the line to have met its surface
/// (half stops it): lower counts what is passed closely as in sight too.
pub const MEETS: f32 = 0.35;

/// What a line does in one brick of cells, from `t` to `end`.
#[allow(clippy::too_many_arguments)]
fn cells(masks: &Masks, a: Vec3, d: Vec3, inverse: Vec3, mut t: f32, end: f32, lo: IVec3, side: i32, meets: f32) -> Pass {
    let mut pass = Pass::default();
    let start = t;
    let mut c = (a + d * (t + 1e-3)).floor().as_ivec3().clamp(lo, lo + side - 1);
    let step = d.signum().as_ivec3();
    let next = |i: usize| if d[i] == 0.0 { f32::INFINITY } else { ((c[i] + (d[i] > 0.0) as i32) as f32 - a[i]) * inverse[i] };
    let mut next = Vec3::new(next(0), next(1), next(2));
    let each = inverse.abs();
    loop {
        let axis = if next.x <= next.y && next.x <= next.z { 0 } else if next.y <= next.z { 1 } else { 2 };
        let out = next[axis].min(end);
        let rows = masks.quad(c.y as usize + APRON, c.z as usize + APRON).map(|r| (r >> (c.x as usize + APRON) & 3) as u32);
        let any = rows[0] | rows[1] | rows[2] | rows[3];
        if any != 0 {
            if rows[0] & rows[1] & rows[2] & rows[3] == 3 {
                return Pass { meets: true, stops: true, at_once: t == start, at: t };
            }
            let f = a + d * ((t + out) * 0.5) - c.as_vec3();
            let along = |r: u32| (r & 1) as f32 * (1.0 - f.x) + (r >> 1) as f32 * f.x;
            let solid = (along(rows[0]) * (1.0 - f.y) + along(rows[1]) * f.y) * (1.0 - f.z) + (along(rows[2]) * (1.0 - f.y) + along(rows[3]) * f.y) * f.z;
            pass.meets |= solid >= meets;
            if solid >= 0.5 {
                pass.stops = true;
                pass.at_once = t == start;
                pass.at = t;
                return pass;
            }
        }
        if next[axis] >= end {
            return pass;
        }
        t = out;
        c[axis] += step[axis];
        if c[axis] < lo[axis] || c[axis] >= lo[axis] + side {
            return pass;
        }
        next[axis] += each[axis];
    }
}

/// [`super::Meta::pass`] of `bricks` with the samples at hand. The second answer: whether
/// it passed a brick with surface, so the samples were needed.
#[allow(clippy::too_many_arguments)]
pub fn pass<const N: usize, const R: u8>(bricks: &Bricks<N, R>, masks: &Masks, a: Vec3, d: Vec3, length: f32, inside: bool, meets: f32) -> (Pass, bool) {
    let b = (CELLS / N) as f32;
    let (mut c, step) = ((a / b).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(N as i32 - 1)), d.signum().as_ivec3());
    let inverse = d.recip();
    let next = |i: usize| if d[i] == 0.0 { f32::INFINITY } else { ((c[i] + (d[i] > 0.0) as i32) as f32 * b - a[i]) * inverse[i] };
    let mut next = Vec3::new(next(0), next(1), next(2));
    let each = inverse.abs() * b;
    let stride = IVec3::new(1, N as i32, (N * N) as i32);
    let mut i = c.dot(stride);
    let (mut out, mut needed) = (Pass::default(), false);
    let (mut t, mut first) = (0.0, !inside);
    loop {
        if bricks.solid(i as usize) {
            return (Pass { meets: out.meets || !first, stops: true, at_once: first || t == 0.0, at: t }, needed);
        }
        let axis = if next.x <= next.y && next.x <= next.z { 0 } else if next.y <= next.z { 1 } else { 2 };
        let end = next[axis].min(length);
        if bricks.surface(i as usize) {
            needed = true;
            let p = cells(masks, a, d, inverse, t, end, c * (CELLS / N) as i32, (CELLS / N) as i32, meets);
            out.meets |= p.meets;
            if p.stops {
                out.stops = true;
                out.at = p.at;
                // In its first cell, at the eye.
                out.at_once = p.at_once && inside && t == 0.0;
                return (out, needed);
            }
        }
        first = false;
        if next[axis] >= length {
            return (out, needed);
        }
        t = end;
        c[axis] += step[axis];
        if c[axis] < 0 || c[axis] >= N as i32 {
            return (out, needed);
        }
        i += step[axis] * stride[axis];
        next[axis] += each[axis];
    }
}
