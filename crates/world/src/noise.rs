//! Small deterministic gradient noise, so the generator needs no dependency.
//!
//! Integer hashing throughout: the same world position gives the same value
//! on every call, which is what lets chunks generated on demand meet the
//! dense window bit for bit.

use crate::lanes::{Lanes, Whole};

/// A 32-bit integer hash (lowbias32).
pub fn hash(x: u32) -> u32 {
    hash_of(x)
}

/// [`hash`], a lane each.
#[inline(always)]
pub(crate) fn hash_of<W: Whole>(x: W) -> W {
    let x = x.xor(x.shr::<16>());
    let x = x.times(W::all(0x7feb_352d));
    let x = x.xor(x.shr::<15>());
    let x = x.times(W::all(0x846c_a68b));
    x.xor(x.shr::<16>())
}

/// What a lattice point's place is multiplied by along each axis: the products and the seed's
/// hash, xored and hashed, are its hash. `perlin2` is at y 0.
pub(crate) const LATTICE: [u32; 3] = [0x8da6_b343, 0xd816_3841, 0xcb1a_b31f];

/// The hash of a lattice point: what `perlin2` (at y 0) and `perlin3`
/// compute per corner, folded there so each axis and the seed hash once.
#[cfg(test)]
fn lattice(x: i32, y: i32, z: i32, seed: u32) -> u32 {
    hash((x as u32).wrapping_mul(LATTICE[0]) ^ (y as u32).wrapping_mul(LATTICE[1]) ^ (z as u32).wrapping_mul(LATTICE[2]) ^ hash(seed))
}

/// A seed's share of a lattice point's hash.
pub(crate) fn lattice_seed(seed: u32) -> u32 {
    hash(seed)
}

/// Quintic fade: zero first and second derivatives at the lattice.
#[inline(always)]
pub(crate) fn fade_of<V: Lanes>(t: V) -> V {
    t * t * t * (t * (t * V::all(6.0) - V::all(15.0)) + V::all(10.0))
}

#[cfg(test)]
fn fade(t: f32) -> f32 {
    fade_of(t)
}

#[inline(always)]
fn lerp<V: Lanes>(a: V, b: V, t: V) -> V {
    a + (b - a) * t
}

/// The gradients of `perlin2`, by a hash's top three bits.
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

/// [`GRAD2`] by axis, to look up a lane each.
const GRAD2_ALONG: [[f32; 8]; 2] = {
    let mut out = [[0.0; 8]; 2];
    let mut i = 0;
    while i < 8 {
        (out[0][i], out[1][i]) = GRAD2[i];
        i += 1;
    }
    out
};

/// 2D gradient (Perlin) noise, in about `[-1, 1]`.
pub fn perlin2(x: f32, z: f32, seed: u32) -> f32 {
    perlin2_of(x, z, seed)
}

/// [`perlin2`], a lane each.
#[inline(always)]
pub(crate) fn perlin2_of<V: Lanes>(x: V, z: V, seed: u32) -> V {
    let (x0, z0) = (x.floor(), z.floor());
    let (fx, fz) = (x - x0, z - z0);
    let all = V::Whole::all;
    let (dx, dz) = ([fx, fx - V::all(1.0)], [fz, fz - V::all(1.0)]);
    let (u, v) = (fade_of(fx), fade_of(fz));
    // Neighbouring columns mostly lie in one cell of a slow noise: its corners once for all.
    let (cx, cz) = (x0.first(), z0.first());
    if V::N > 1 && V::bits(V::and(V::and(x0.le(V::all(cx)), V::all(cx).le(x0)), V::and(z0.le(V::all(cz)), V::all(cz).le(z0)))) == (1 << V::N) - 1 {
        let (hx, hz) = ((cx as i32 as u32).wrapping_mul(LATTICE[0]), (cz as i32 as u32).wrapping_mul(LATTICE[2]));
        let (xs, zs, seed) = ([hx, hx.wrapping_add(LATTICE[0])], [hz, hz.wrapping_add(LATTICE[2])], hash(seed));
        let top = lerp(corner2_of(xs[0] ^ zs[0] ^ seed, dx[0], dz[0]), corner2_of(xs[1] ^ zs[0] ^ seed, dx[1], dz[0]), u);
        let bottom = lerp(corner2_of(xs[0] ^ zs[1] ^ seed, dx[0], dz[1]), corner2_of(xs[1] ^ zs[1] ^ seed, dx[1], dz[1]), u);
        return lerp(top, bottom, v) * V::all(std::f32::consts::SQRT_2);
    }
    // As `lattice` at y 0, worked out once: (a + 1)·m = a·m + m.
    let (hx, hz) = (x0.whole().times(all(LATTICE[0])), z0.whole().times(all(LATTICE[2])));
    let xs = [hx, hx.plus(all(LATTICE[0]))];
    let zs = [hz.xor(all(hash(seed))), hz.plus(all(LATTICE[2])).xor(all(hash(seed)))];
    let top = lerp(corner2(xs[0], zs[0], dx[0], dz[0]), corner2(xs[1], zs[0], dx[1], dz[0]), u);
    let bottom = lerp(corner2(xs[0], zs[1], dx[0], dz[1]), corner2(xs[1], zs[1], dx[1], dz[1]), u);
    lerp(top, bottom, v) * V::all(std::f32::consts::SQRT_2)
}

/// A corner's share of `perlin2`, one corner for all lanes: its place and seed, multiplied and
/// xored, and the way from it.
#[inline(always)]
fn corner2_of<V: Lanes>(point: u32, dx: V, dz: V) -> V {
    let (gx, gz) = GRAD2[(hash(point) >> 29) as usize];
    V::all(gx) * dx + V::all(gz) * dz
}

/// A corner's share of `perlin2`: its hash's parts, and the way from it. (A function, like all
/// here: a closure can't be made to be inlined, and is not compiled for AVX2 if it isn't.)
#[inline(always)]
fn corner2<V: Lanes>(x: V::Whole, z: V::Whole, dx: V, dz: V) -> V {
    let h = hash_of(x.xor(z)).shr::<29>();
    V::look(&GRAD2_ALONG[0], h) * dx + V::look(&GRAD2_ALONG[1], h) * dz
}

/// The gradients of `perlin3`, by a hash's top four bits: a cube's twelve edges, four of them
/// twice.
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

/// [`GRAD3`] by axis, its first and last eight apart, to look up a lane each.
const GRAD3_ALONG: [[[f32; 8]; 2]; 3] = {
    let mut out = [[[0.0; 8]; 2]; 3];
    let mut i = 0;
    while i < 16 {
        (out[0][i / 8][i % 8], out[1][i / 8][i % 8], out[2][i / 8][i % 8]) = GRAD3[i];
        i += 1;
    }
    out
};

/// The gradient at the lattice points whose places and seed, multiplied and xored, are `point`.
#[inline(always)]
pub(crate) fn gradients_of<V: Lanes>(point: V::Whole) -> [V; 3] {
    let i = hash_of(point).shr::<28>();
    let high = V::all(7.5).lt(V::of(i));
    [look16(&GRAD3_ALONG[0], high, i), look16(&GRAD3_ALONG[1], high, i), look16(&GRAD3_ALONG[2], high, i)]
}

#[inline(always)]
fn look16<V: Lanes>(table: &[[f32; 8]; 2], high: V::Mask, i: V::Whole) -> V {
    V::pick(high, V::look(&table[1], i), V::look(&table[0], i))
}

/// 3D gradient (Perlin) noise, in about `[-1, 1]`.
pub fn perlin3(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    perlin3_of(x, y, z, seed)
}

/// [`perlin3`], a lane each.
#[inline(always)]
pub(crate) fn perlin3_of<V: Lanes>(x: V, y: V, z: V, seed: u32) -> V {
    let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
    let (fx, fy, fz) = (x - x0, y - y0, z - z0);
    let all = V::Whole::all;
    // `lattice`, its per-axis products and the seed's hash worked out once
    // (wrapping arithmetic: (a + 1)·m = a·m + m), not per corner.
    let (hx, hy) = (x0.whole().times(all(LATTICE[0])), y0.whole().times(all(LATTICE[1])));
    let hz = z0.whole().times(all(LATTICE[2]));
    let (xs, ys) = ([hx, hx.plus(all(LATTICE[0]))], [hy, hy.plus(all(LATTICE[1]))]);
    let zs = [hz.xor(all(hash(seed))), hz.plus(all(LATTICE[2])).xor(all(hash(seed)))];
    let one = V::all(1.0);
    let (dx, dy, dz) = ([fx, fx - one], [fy, fy - one], [fz, fz - one]);
    let (u, v, w) = (fade_of(fx), fade_of(fy), fade_of(fz));
    lerp(plane3(xs, ys, zs[0], dx, dy, dz[0], u, v), plane3(xs, ys, zs[1], dx, dy, dz[1], u, v), w)
}

/// The four corners of `perlin3` on one side in z, blended.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn plane3<V: Lanes>(xs: [V::Whole; 2], ys: [V::Whole; 2], z: V::Whole, dx: [V; 2], dy: [V; 2], dz: V, u: V, v: V) -> V {
    let a = lerp(corner3(xs[0].xor(ys[0]).xor(z), dx[0], dy[0], dz), corner3(xs[1].xor(ys[0]).xor(z), dx[1], dy[0], dz), u);
    let b = lerp(corner3(xs[0].xor(ys[1]).xor(z), dx[0], dy[1], dz), corner3(xs[1].xor(ys[1]).xor(z), dx[1], dy[1], dz), u);
    lerp(a, b, v)
}

#[inline(always)]
fn corner3<V: Lanes>(point: V::Whole, dx: V, dy: V, dz: V) -> V {
    let [gx, gy, gz] = gradients_of::<V>(point);
    gx * dx + gy * dy + gz * dz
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
#[inline(always)]
fn rotate<V: Lanes>(x: V, z: V) -> (V, V) {
    let (c, s) = (V::all(0.798_635_5), V::all(0.601_815_1));
    (c * x - s * z, s * x + c * z)
}

/// Fractal gradient noise, about `[-1, 1]`, with `octaves` octaves.
pub fn fbm2(x: f32, z: f32, octaves: u32, seed: u32) -> f32 {
    fbm2_of(x, z, octaves, seed)
}

/// [`fbm2`], a lane each.
#[inline(always)]
pub(crate) fn fbm2_of<V: Lanes>(x: V, z: V, octaves: u32, seed: u32) -> V {
    let (mut sum, mut amp, mut norm) = (V::all(0.0), 1.0, 0.0);
    let (mut x, mut z) = (x, z);
    for o in 0..octaves {
        sum = sum + V::all(amp) * x.perlin2(z, seed.wrapping_add(o * 101));
        norm += amp;
        amp *= 0.5;
        (x, z) = rotate(x * V::all(2.03), z * V::all(2.03));
    }
    sum / V::all(norm)
}

/// A noise value past every edge it is asked about.
const PAST: f32 = 9.0;
/// Room for the rounding of a sum of octaves.
const ROUNDING: f32 = 1e-3;

/// [`fbm2`] for a [`step`](crate::generator) between two `edges`: once every lane is sure to end
/// under the first or over the last, the octaves left are not asked and it is far under or over them.
/// Else it is `fbm2`'s, to the bit. (`perlin2` is never past 1: at a cell's middle, all four
/// gradients toward it.)
#[inline(always)]
pub(crate) fn fbm2_past<V: Lanes>(x: V, z: V, octaves: u32, seed: u32, edges: [f32; 2]) -> V {
    let whole = 2.0 - 0.5f32.powi(octaves as i32 - 1);
    let (mut sum, mut amp, mut norm) = (V::all(0.0), 1.0, 0.0);
    let (mut x, mut z) = (x, z);
    for o in 0..octaves {
        sum = sum + V::all(amp) * x.perlin2(z, seed.wrapping_add(o * 101));
        norm += amp;
        amp *= 0.5;
        let left = whole - norm + ROUNDING;
        if o + 1 < octaves {
            let under = sum.lt(V::all(edges[0] * whole - left));
            if V::bits(V::or(under, V::all(edges[1] * whole + left).lt(sum))) == (1u32 << V::N) - 1 {
                return V::pick(under, V::all(-PAST), V::all(PAST));
            }
        }
        (x, z) = rotate(x * V::all(2.03), z * V::all(2.03));
    }
    sum / V::all(norm)
}

/// [`ridged2`] for a step between two `edges`, as [`fbm2_past`]. Each octave adds between nothing
/// and its amplitude.
#[inline(always)]
pub(crate) fn ridged2_past<V: Lanes>(x: V, z: V, octaves: u32, seed: u32, edges: [f32; 2]) -> V {
    let whole = 2.0 - 0.5f32.powi(octaves as i32 - 1);
    let first = V::all(1.0) - x.perlin2(z, seed).abs().min(V::all(1.0));
    let first = first * first;
    let under = first.lt(V::all(edges[0] * whole - (whole - 1.0) - ROUNDING));
    if V::bits(V::or(under, V::all(edges[1] * whole + ROUNDING).lt(first))) == (1u32 << V::N) - 1 {
        return V::pick(under, V::all(-PAST), V::all(PAST));
    }
    ridged2_of(x, z, octaves, seed)
}

/// Ridged multifractal in `[0, 1]`: sharp crests where the noise crosses
/// zero. Each octave is weighted by the one before, so detail gathers on the
/// crests and the valleys between them stay smooth.
pub fn ridged2(x: f32, z: f32, octaves: u32, seed: u32) -> f32 {
    ridged2_of(x, z, octaves, seed)
}

/// [`ridged2`], a lane each.
#[inline(always)]
pub(crate) fn ridged2_of<V: Lanes>(x: V, z: V, octaves: u32, seed: u32) -> V {
    let (zero, one) = (V::all(0.0), V::all(1.0));
    let (mut sum, mut amp, mut norm, mut weight) = (zero, 1.0, 0.0, one);
    let (mut x, mut z) = (x, z);
    for o in 0..octaves {
        let n = one - x.perlin2(z, seed.wrapping_add(o * 977)).abs().min(one);
        let n = n * n;
        let n = n * weight;
        weight = (n * V::all(1.8)).max(zero).min(one);
        sum = sum + V::all(amp) * n;
        norm += amp;
        amp *= 0.5;
        (x, z) = rotate(x * V::all(2.1), z * V::all(2.1));
    }
    sum / V::all(norm)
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
