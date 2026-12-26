//! No patch: the fine chunk's samples on a face set to what the coarse one has there, in
//! between by its lines. How far its border then still is from the coarse one's. (Research only.)

use atlas_mesh::transition::{plane_axes, Sheet};
use atlas_voxel::{crossing_t, Sample, VoxelBuffer, APRON};
use bevy_math::Vec2;

/// The coarse face's density at fine `(u, v)`, bilinear.
fn between(coarse: &Sheet, u: usize, v: usize) -> u8 {
    let d = |i: usize, j: usize| coarse.get(i, j).density() as f32;
    let (i, j) = (u / 2, v / 2);
    let (i2, j2) = (u.div_ceil(2), v.div_ceil(2));
    ((d(i, j) + d(i2, j) + d(i, j2) + d(i2, j2)) / 4.0).round() as u8
}

pub fn bend(buffer: &mut VoxelBuffer, face: usize, coarse: &Sheet) {
    let [au, av] = plane_axes(face / 2);
    let n = 2 * coarse.n - 1;
    let mut p = [if face.is_multiple_of(2) { APRON } else { APRON + n - 1 }; 3];
    for v in 0..n {
        for u in 0..n {
            (p[au], p[av]) = (u + APRON, v + APRON);
            let s = buffer.get(p[0], p[1], p[2]);
            let material = if s.is_solid() { s.material() } else { coarse.get(u / 2, v / 2).material() };
            buffer.set(p[0], p[1], p[2], Sample::new(between(coarse, u, v), material));
        }
    }
}

/// The crossings round a square of samples (side `scale` at `at`), in pairs: the contour in it.
fn contour(c: [Sample; 4], at: Vec2, scale: f32) -> Vec<[Vec2; 2]> {
    const AT: [Vec2; 4] = [Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(1.0, 1.0), Vec2::new(0.0, 1.0)];
    let mut crossings = Vec::new();
    for k in 0..4 {
        let next = (k + 1) % 4;
        if c[k].is_solid() != c[next].is_solid() {
            let (lo, hi) = if k < 2 { (k, next) } else { (next, k) };
            crossings.push((c[k].is_solid(), at + scale * (AT[lo] + (AT[hi] - AT[lo]) * crossing_t(c[lo].density(), c[hi].density()))));
        }
    }
    // Round an empty stretch: from where it starts to where it ends.
    let start = crossings.iter().position(|c| c.0).unwrap_or(0);
    let n = crossings.len();
    (0..n / 2).map(|k| [crossings[(start + 2 * k) % n].1, crossings[(start + 2 * k + 1) % n].1]).collect()
}

/// Of the bent face's crossings: how many there are, how many lie over a thousandth of a cell off
/// the coarse contour, and the furthest, in fine cells.
pub fn off(coarse: &Sheet) -> (usize, usize, f32) {
    let n = 2 * coarse.n - 1;
    let fine = Sheet { n, samples: (0..n * n).map(|i| Sample::new(between(coarse, i % n, i / n), coarse.samples[0].material())).collect() };
    let square = |s: &Sheet, u: usize, v: usize| [s.get(u, v), s.get(u + 1, v), s.get(u + 1, v + 1), s.get(u, v + 1)];
    let mut out = (0, 0, 0.0f32);
    for v in 0..n - 1 {
        for u in 0..n - 1 {
            let (i, j) = (u / 2, v / 2);
            let lines = contour(square(coarse, i, j), Vec2::new(2.0 * i as f32, 2.0 * j as f32), 2.0);
            for p in contour(square(&fine, u, v), Vec2::new(u as f32, v as f32), 1.0).into_iter().flatten() {
                let far = lines.iter().map(|[a, b]| {
                    let d = *b - *a;
                    let t = if d.length_squared() > 0.0 { ((p - *a).dot(d) / d.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
                    (*a + d * t).distance(p)
                }).fold(2.0, f32::min);
                out = (out.0 + 1, out.1 + (far > 1e-3) as usize, out.2.max(far));
            }
        }
    }
    out
}
