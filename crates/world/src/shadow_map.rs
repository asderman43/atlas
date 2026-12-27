//! Experiment: a world-anchored "shadow height" map. For every texel, the height under which the
//! sun is hidden, swept from the generator's surface heights. The sun's azimuth is the grid's
//! diagonal (-x, +z), so one diagonal line of texels is one sweep.

use bevy_math::Vec2;

use crate::generator::WorldGen;

/// Ground nowhere rises above this (`WORLD_TOP`): what bounds how far a caster can reach.
pub const TOP: f32 = 720.0;
/// Where ground starts, for the reach of the padding.
const LOW: f32 = 0.0;
/// Under everything.
pub const NONE: f32 = -10_000.0;

pub struct ShadowMap {
    /// World xz of texel (0, 0); texels are points, not cells.
    pub origin: Vec2,
    pub spacing: f32,
    pub side: usize,
    /// Per texel, `x + side * z`: the shadow height, and the ground's height.
    pub data: Vec<[f32; 2]>,
}

/// The ground's height at points `x0 + i * spacing` (i < w) by `z0 + j * spacing` (j < h),
/// row by row, on `threads` threads.
pub fn heights(gen: &WorldGen, at0: Vec2, spacing: f32, w: usize, h: usize, threads: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; w * h];
    let rows = h.div_ceil(threads.max(1)).max(1);
    std::thread::scope(|scope| {
        for (k, part) in out.chunks_mut(rows * w).enumerate() {
            scope.spawn(move || {
                let mut at = Vec::with_capacity(w);
                for (j, row) in part.chunks_mut(w).enumerate() {
                    at.clear();
                    at.extend((0..w).map(|i| at0 + Vec2::new(i as f32, (k * rows + j) as f32) * spacing));
                    for (v, s) in row.iter_mut().zip(gen.shapes_at(&at)) {
                        *v = s.height;
                    }
                }
            });
        }
    });
    out
}

/// `H(i, j) = max(h(i-1, j+1), H(i-1, j+1)) - drop`, in place of nothing: the sun is toward
/// -x, +z. `drop` is what a ray loses over one diagonal step.
pub fn sweep(h: &[f32], w: usize, rows: usize, drop: f32) -> Vec<f32> {
    let mut out = vec![NONE; w * rows];
    for j in (0..rows.saturating_sub(1)).rev() {
        let (done, above) = out.split_at_mut((j + 1) * w);
        let (row, above) = (&mut done[j * w..], &above[..w]);
        let hs = &h[(j + 1) * w..(j + 2) * w];
        for i in 1..w {
            row[i] = hs[i - 1].max(above[i - 1]) - drop;
        }
    }
    out
}

/// Texels of margin toward the sun: how far `TOP` can throw a shadow, along one axis.
pub fn margin(spacing: f32, tan_sun: f32) -> usize {
    (((TOP - LOW) / tan_sun) * std::f32::consts::FRAC_1_SQRT_2 / spacing).ceil() as usize + 1
}

impl ShadowMap {
    pub fn bake(gen: &WorldGen, origin: Vec2, spacing: f32, side: usize, tan_sun: f32, threads: usize) -> ShadowMap {
        let m = margin(spacing, tan_sun);
        let (w, rows) = (side + m, side + m);
        let at0 = origin - Vec2::new(m as f32 * spacing, 0.0);
        let h = heights(gen, at0, spacing, w, rows, threads);
        let shadow = sweep(&h, w, rows, drop(spacing, tan_sun));
        let mut data = Vec::with_capacity(side * side);
        for j in 0..side {
            data.extend((0..side).map(|i| {
                let k = j * w + i + m;
                [shadow[k], h[k]]
            }));
        }
        ShadowMap { origin, spacing, side, data }
    }

    /// Shadow height and ground height at world `p`, bilinear, clamped to the map.
    pub fn sample(&self, p: Vec2) -> [f32; 2] {
        let q = ((p - self.origin) / self.spacing).clamp(Vec2::ZERO, Vec2::splat((self.side - 1) as f32 - 0.001));
        let i = q.floor();
        let f = q - i;
        let k = i.x as usize + self.side * i.y as usize;
        let [a, b, c, d] = [k, k + 1, k + self.side, k + self.side + 1].map(|k| self.data[k]);
        std::array::from_fn(|n| {
            let (low, high) = (a[n] + (b[n] - a[n]) * f.x, c[n] + (d[n] - c[n]) * f.x);
            low + (high - low) * f.y
        })
    }
}

/// What the sun's ray loses over one diagonal step of the grid.
pub fn drop(spacing: f32, tan_sun: f32) -> f32 {
    spacing * std::f32::consts::SQRT_2 * tan_sun
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sweep is the highest of all texels sunward, less the sun's climb to them.
    #[test]
    fn the_sweep_is_the_brute_force_march() {
        let (w, rows, d) = (37, 29, 3.0);
        let h: Vec<f32> = (0..w * rows).map(|k| ((k * 7919 + 13) % 101) as f32).collect();
        let out = sweep(&h, w, rows, d);
        for j in 0..rows {
            for i in 0..w {
                let brute = (1..=i.min(rows - 1 - j)).map(|n| h[(j + n) * w + i - n] - n as f32 * d).fold(NONE, f32::max);
                // Past the edge the sweep starts from `NONE`, under all.
                if brute > NONE {
                    assert!((out[j * w + i] - brute).abs() < 1e-3, "({i}, {j}): {} not {brute}", out[j * w + i]);
                }
            }
        }
    }
}
