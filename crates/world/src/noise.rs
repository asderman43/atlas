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
