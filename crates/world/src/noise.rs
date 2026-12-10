//! Small deterministic gradient noise, so the generator needs no dependency.
//!
//! Integer hashing throughout: the same world position gives the same value
//! on every call, which is what lets chunks generated on demand meet the
//! dense window bit for bit.

/// A 32-bit integer hash (lowbias32).
pub fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

/// The hash of a lattice point: what `perlin2` (at y 0) and `perlin3`
/// compute per corner, folded there so each axis and the seed hash once.
#[cfg(test)]
fn lattice(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    hash((x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ (z as u32).wrapping_mul(0xcb1a_b31f) ^ hash(seed))
}

/// Quintic fade: zero first and second derivatives at the lattice.
fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

const GRAD2: [(f32, f32); 8] = [
    (1.0, 0.0),
    (-1.0, 0.0),
    (0.0, 1.0),
    (0.0, -1.0),
    (std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2),
    (-std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2),
    (std::f32::consts::FRAC_1_SQRT_2, -std::f32::consts::FRAC_1_SQRT_2),
    (-std::f32::consts::FRAC_1_SQRT_2, -std::f32::consts::FRAC_1_SQRT_2),
];

/// 2D gradient (Perlin) noise, in about `[-1, 1]`.
pub fn perlin2(x: f32, z: f32, seed: u32) -> f32 {
    let (x0, z0) = (x.floor(), z.floor());
    let (fx, fz) = (x - x0, z - z0);
    let (ix, iz) = (x0 as i32, z0 as i32);
    // As `lattice` at y 0, worked out once (see `perlin3`).
    let (hx, hz, hs) = ((ix as u32).wrapping_mul(0x8da6_b343), (iz as u32).wrapping_mul(0xcb1a_b31f), hash(seed));
    let xs = [hx, hx.wrapping_add(0x8da6_b343)];
    let zs = [hz, hz.wrapping_add(0xcb1a_b31f)];
    let dot = |i: i32, k: i32| {
        let (gx, gz) = GRAD2[(hash(xs[i as usize] ^ zs[k as usize] ^ hs) >> 29) as usize];
        gx * (fx - i as f32) + gz * (fz - k as f32)
    };
    let (u, v) = (fade(fx), fade(fz));
    let top = lerp(dot(0, 0), dot(1, 0), u);
    let bottom = lerp(dot(0, 1), dot(1, 1), u);
    lerp(top, bottom, v) * std::f32::consts::SQRT_2
}

const GRAD3: [(f32, f32, f32); 16] = [
    (1.0, 1.0, 0.0),
    (-1.0, 1.0, 0.0),
    (1.0, -1.0, 0.0),
    (-1.0, -1.0, 0.0),
    (1.0, 0.0, 1.0),
    (-1.0, 0.0, 1.0),
    (1.0, 0.0, -1.0),
    (-1.0, 0.0, -1.0),
    (0.0, 1.0, 1.0),
    (0.0, -1.0, 1.0),
    (0.0, 1.0, -1.0),
    (0.0, -1.0, -1.0),
    (1.0, 1.0, 0.0),
    (-1.0, 1.0, 0.0),
    (0.0, -1.0, 1.0),
    (0.0, -1.0, -1.0),
];

/// 3D gradient (Perlin) noise, in about `[-1, 1]`.
pub fn perlin3(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
    let (fx, fy, fz) = (x - x0, y - y0, z - z0);
    let (ix, iy, iz) = (x0 as i32, y0 as i32, z0 as i32);
    // `lattice`, its per-axis products and the seed's hash worked out once
    // (wrapping arithmetic: (a + 1)·m = a·m + m), not per corner.
    let (hx, hy, hz) = ((ix as u32).wrapping_mul(0x8da6_b343), (iy as u32).wrapping_mul(0xd816_3841), (iz as u32).wrapping_mul(0xcb1a_b31f));
    let hs = hash(seed);
    let xs = [hx, hx.wrapping_add(0x8da6_b343)];
    let ys = [hy, hy.wrapping_add(0xd816_3841)];
    let zs = [hz, hz.wrapping_add(0xcb1a_b31f)];
    let dot = |i: i32, j: i32, k: i32| {
        let h = hash(xs[i as usize] ^ ys[j as usize] ^ zs[k as usize] ^ hs);
        let (gx, gy, gz) = GRAD3[(h >> 28) as usize];
        gx * (fx - i as f32) + gy * (fy - j as f32) + gz * (fz - k as f32)
    };
    let (u, v, w) = (fade(fx), fade(fy), fade(fz));
    let plane = |k: i32| {
        let a = lerp(dot(0, 0, k), dot(1, 0, k), u);
        let b = lerp(dot(0, 1, k), dot(1, 1, k), u);
        lerp(a, b, v)
    };
    lerp(plane(0), plane(1), w)
}

/// A bound on `perlin3`'s slope along any one axis: `|∂n/∂x| ≤ 3.75` (and
/// the same for y and z), so along a line parallel to an axis the noise
/// moves at most this much per noise unit. The generator uses it to prove
/// a cave's cheap reject for the samples near one whose noise it worked
/// out, without the noise (`generator.rs` `Last`).
///
/// Derivation, for x (the gradients are the 12 cube edges' directions, a
/// set symmetric in the axes, so y and z alike): with `t = fx`, `u =
/// fade(t)` and `W_jk = w_j(fy)·w_k(fz)` the (convex) y and z weights,
/// `∂n/∂x = Σ W_jk E_jk` over the four x edges, where for the edge with
/// corner gradients `g0 = (a0, b0, c0)`, `g1 = (a1, b1, c1)`:
/// `E = a0·α(t) + a1·α(1−t) + fade'(t)·((b1−b0)·Y + (c1−c0)·Z)`, with
/// `α(t) = 1 − fade(t) − t·fade'(t)`, `Y = fy − j`, `Z = fz − k`. The two
/// corners' gradients are independent and each has exactly two nonzero ±1
/// components, so the most `|E|` can be is `M(|α(t)|) + M(|α(1−t)|)` with
/// `M(γ) = max(γ + fade'(t)·max(|Y|, |Z|), fade'(t)·(|Y| + |Z|))`; the
/// four edges' corners are distinct, so all reach it at once. Maximised
/// over the cell that is 3.75, at the cell's centre with every gradient
/// across x: `fade'(½) · 2 · (½ + ½)`. [`slope_bound`] bounds it over a box
/// of the cell; `the_slope_bound_holds` covers the cell with 256³ boxes
/// (their bounds' slack is what the 0.1 over 3.75 is for) and checks the
/// noise itself never steepens past 3.75.
pub const PERLIN3_SLOPE: f32 = 3.85;

/// An upper bound on `|∂n/∂x|` of `perlin3` (see [`PERLIN3_SLOPE`]) over
/// the box of a lattice cell where the fraction along the derivative's own
/// axis is in `t` and the other two are in `y` and `z` (each `[lo, hi]`
/// within `[0, 1]`). Each ingredient is bounded on its interval exactly
/// (`fade` is monotone, `fade'` peaks at ½, `α` falls to its minimum at ⅔
/// and rises again) and `M` grows with all of them, so the bound holds;
/// it tightens toward the true maximum as the box shrinks.
pub fn slope_bound(t: [f64; 2], y: [f64; 2], z: [f64; 2]) -> f64 {
    let fade = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let dfade = |t: f64| 30.0 * t * t * (1.0 - t) * (1.0 - t);
    let alpha = |t: f64| 1.0 - fade(t) - t * dfade(t);
    let alpha_max = |[a, b]: [f64; 2]| {
        let ends = alpha(a).abs().max(alpha(b).abs());
        if a <= 2.0 / 3.0 && 2.0 / 3.0 <= b { ends.max(alpha(2.0 / 3.0).abs()) } else { ends }
    };
    let f = if t[0] <= 0.5 && 0.5 <= t[1] { dfade(0.5) } else { dfade(t[0]).max(dfade(t[1])) };
    let (g0, g1) = (alpha_max(t), alpha_max([1.0 - t[1], 1.0 - t[0]]));
    // Per lattice side (j = 0, 1): the weight's and `|Y|`'s highest.
    let sides = |[a, b]: [f64; 2]| [(1.0 - fade(a), b), (fade(b), 1.0 - a)];
    let mut total = 0.0;
    for (wy, ya) in sides(y) {
        for (wz, za) in sides(z) {
            let m = |g: f64| (g + f * ya.max(za)).max(f * (ya + za));
            total += wy * wz * (m(g0) + m(g1));
        }
    }
    total
}

/// Rotates each octave's coordinates by about 37°, so the octaves' lattices
/// don't line up into a visible grid.
fn rotate(x: f32, z: f32) -> (f32, f32) {
    const C: f32 = 0.798_635_5;
    const S: f32 = 0.601_815_1;
    (C * x - S * z, S * x + C * z)
}

/// Fractal gradient noise, about `[-1, 1]`, with `octaves` octaves.
pub fn fbm2(x: f32, z: f32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut norm) = (0.0, 1.0, 0.0);
    let (mut x, mut z) = (x, z);
    for o in 0..octaves {
        sum += amp * perlin2(x, z, seed.wrapping_add(o * 101));
        norm += amp;
        amp *= 0.5;
        (x, z) = rotate(x * 2.03, z * 2.03);
    }
    sum / norm
}

/// Ridged multifractal in `[0, 1]`: sharp crests where the noise crosses
/// zero. Each octave is weighted by the one before, so detail gathers on the
/// crests and the valleys between them stay smooth.
pub fn ridged2(x: f32, z: f32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut norm, mut weight) = (0.0, 1.0, 0.0, 1.0);
    let (mut x, mut z) = (x, z);
    for o in 0..octaves {
        let mut n = 1.0 - perlin2(x, z, seed.wrapping_add(o * 977)).abs().min(1.0);
        n *= n;
        n *= weight;
        weight = (n * 1.8).clamp(0.0, 1.0);
        sum += amp * n;
        norm += amp;
        amp *= 0.5;
        (x, z) = rotate(x * 2.1, z * 2.1);
    }
    sum / norm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_deterministic_and_in_range() {
        for i in 0..2000 {
            let (x, z) = (i as f32 * 0.37 - 300.0, i as f32 * 0.71 - 500.0);
            let v = fbm2(x, z, 4, 7);
            assert!((-1.0..=1.0).contains(&v), "{v}");
            assert_eq!(v, fbm2(x, z, 4, 7));
            assert!((-1.0..=1.0).contains(&perlin2(x, z, 3)));
            assert!((-1.05..=1.05).contains(&perlin3(x, z * 0.3, x * 0.5, 3)));
            assert!((0.0..=1.0).contains(&ridged2(x, z, 4, 1)));
        }
    }

    #[test]
    fn gradient_noise_is_zero_on_the_lattice_and_continuous() {
        assert_eq!(perlin2(3.0, -4.0, 1), 0.0);
        assert_eq!(perlin3(3.0, -4.0, 5.0, 1), 0.0);
        for i in 0..500 {
            let x = i as f32 * 0.013 - 2.0;
            assert!((perlin2(x, 0.4, 2) - perlin2(x + 1e-3, 0.4, 2)).abs() < 0.01);
            assert!((perlin3(x, 0.4, 1.7, 2) - perlin3(x + 1e-3, 0.4, 1.7, 2)).abs() < 0.01);
        }
    }

    /// `PERLIN3_SLOPE` bounds the noise's slope along each axis: over the
    /// cell in 256³ boxes by [`slope_bound`], and by finite differences of
    /// the noise itself, densely, along each axis.
    #[test]
    fn the_slope_bound_holds() {
        const N: usize = 256;
        let box_of = |i: usize| [i as f64 / N as f64, (i + 1) as f64 / N as f64];
        let mut worst = 0.0f64;
        for i in 0..N {
            for j in 0..N {
                for k in 0..N {
                    worst = worst.max(slope_bound(box_of(i), box_of(j), box_of(k)));
                }
            }
        }
        assert!(worst < PERLIN3_SLOPE as f64, "slope bound {worst}");
        // A box's bound tends to the true slope: 3.75 at the centre.
        assert!((slope_bound([0.5; 2], [0.5; 2], [0.5; 2]) - 3.75).abs() < 1e-9);
        let mut steepest = 0.0f32;
        let h = 1.0 / 512.0;
        for i in 0..200_000u32 {
            let r = |k: u32| (hash(i.wrapping_mul(3).wrapping_add(k)) >> 8) as f32 / (1u32 << 24) as f32;
            let p = [r(0) * 200.0 - 100.0, r(1) * 200.0 - 100.0, r(2) * 200.0 - 100.0];
            let seed = i % 7;
            let n = perlin3(p[0], p[1], p[2], seed);
            for axis in 0..3 {
                let mut q = p;
                q[axis] += h;
                // The step as taken, after rounding.
                let slope = (perlin3(q[0], q[1], q[2], seed) - n).abs() / (q[axis] - p[axis]);
                steepest = steepest.max(slope);
            }
        }
        println!("steepest finite difference {steepest}, bound over boxes {worst}");
        assert!(steepest <= 3.75 + 0.01, "{steepest}");
        // Random points rarely line up all four edges' gradients.
        assert!(steepest > 2.5, "{steepest}");
    }

    /// The folded corner hashes are `lattice`'s exactly, so the world
    /// generates bit for bit as before (wrapping arithmetic, across zero
    /// and the i32 edge too).
    #[test]
    fn folded_corner_hashes_match_the_lattice() {
        let reference3 = |x: f32, y: f32, z: f32, seed: u32| {
            let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
            let (fx, fy, fz) = (x - x0, y - y0, z - z0);
            let (ix, iy, iz) = (x0 as i32, y0 as i32, z0 as i32);
            let dot = |i: i32, j: i32, k: i32| {
                let (gx, gy, gz) = GRAD3[(lattice(ix.wrapping_add(i), iy.wrapping_add(j), iz.wrapping_add(k), seed) >> 28) as usize];
                gx * (fx - i as f32) + gy * (fy - j as f32) + gz * (fz - k as f32)
            };
            let (u, v, w) = (fade(fx), fade(fy), fade(fz));
            let plane = |k: i32| lerp(lerp(dot(0, 0, k), dot(1, 0, k), u), lerp(dot(0, 1, k), dot(1, 1, k), u), v);
            lerp(plane(0), plane(1), w)
        };
        let reference2 = |x: f32, z: f32, seed: u32| {
            let (x0, z0) = (x.floor(), z.floor());
            let (fx, fz) = (x - x0, z - z0);
            let (ix, iz) = (x0 as i32, z0 as i32);
            let dot = |i: i32, k: i32| {
                let (gx, gz) = GRAD2[(lattice(ix.wrapping_add(i), 0, iz.wrapping_add(k), seed) >> 29) as usize];
                gx * (fx - i as f32) + gz * (fz - k as f32)
            };
            let (u, v) = (fade(fx), fade(fz));
            lerp(lerp(dot(0, 0), dot(1, 0), u), lerp(dot(0, 1), dot(1, 1), u), v) * std::f32::consts::SQRT_2
        };
        for i in 0..5000 {
            let t = i as f32;
            let (x, y, z) = (t * 0.37 - 900.0, t * 0.11 - 300.0, -t * 0.53 + 700.0);
            let seed = i as u32 * 7919;
            assert_eq!(perlin3(x, y, z, seed).to_bits(), reference3(x, y, z, seed).to_bits());
            assert_eq!(perlin2(x, z, seed).to_bits(), reference2(x, z, seed).to_bits());
        }
        let edge = i32::MAX as f32 - 200.0;
        assert_eq!(perlin3(edge, -edge, 0.5, 3).to_bits(), reference3(edge, -edge, 0.5, 3).to_bits());
    }
}
