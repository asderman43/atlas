//! The large-scale shape of the land at a column: heights, biomes, and where caves may be.
//!
//! Written once for any number of columns at a time ([`Lanes`]); what a term is worth is
//! worked out only where its weight isn't 0, so a new region or biome costs nothing elsewhere.
//! [`WorldGen::shape`] is one column of it.

use super::*;
use crate::{lanes::Lanes, noise::{fbm2_of as fbm2, ridged2_of as ridged2}};

/// [`Shape`], of [`Lanes::N`] columns.
#[derive(Clone, Copy)]
pub(super) struct Shapes<V> {
    pub height: V,
    pub rock: V,
    pub cave: V,
    pub patch: V,
    pub deep: V,
    pub entrance: V,
    pub ravine: [V; 3],
    pub frozen: V,
    pub stony: V,
    pub biome: Biomes<V>,
}

/// [`Biome`], of [`Lanes::N`] columns.
#[derive(Clone, Copy)]
pub(super) struct Biomes<V> {
    pub desert: V,
    pub savanna: V,
    pub tundra: V,
    pub lush: V,
    pub plains: V,
    pub autumn: V,
}

impl<V: Lanes> Shapes<V> {
    /// The shapes one by one, the first [`Lanes::N`] of `to`.
    #[inline(always)]
    pub fn store(&self, to: &mut [Shape]) {
        let b = &self.biome;
        let all = [
            self.height, self.rock, self.cave, self.patch, self.deep, self.entrance, self.ravine[0], self.ravine[1], self.ravine[2], self.frozen, self.stony,
            b.desert, b.savanna, b.tundra, b.lush, b.plains, b.autumn,
        ];
        let mut v = [[0.0f32; 8]; 17];
        for (v, x) in v.iter_mut().zip(all) {
            x.store(v);
        }
        for (i, to) in to.iter_mut().enumerate().take(V::N) {
            let f = |k: usize| v[k][i];
            *to = Shape {
                height: f(0),
                rock: f(1),
                cave: f(2),
                patch: f(3),
                deep: f(4),
                entrance: f(5),
                ravine: Vec3::new(f(6), f(7), f(8)),
                frozen: f(9),
                stony: f(10),
                biome: Biome { desert: f(11), savanna: f(12), tundra: f(13), lush: f(14), plains: f(15), autumn: f(16) },
            };
        }
    }
}

#[inline(always)]
pub(super) fn lerp<V: Lanes>(a: V, b: V, t: V) -> V {
    a + (b - a) * t
}

#[inline(always)]
pub(super) fn smoothstep<V: Lanes>(e0: V, e1: V, x: V) -> V {
    let t = ((x - e0) / (e1 - e0)).max(V::all(0.0)).min(V::all(1.0));
    t * t * (V::all(3.0) - V::all(2.0) * t)
}

/// [`smoothstep`] between two constants.
#[inline(always)]
pub(super) fn step<V: Lanes>(e0: f32, e1: f32, x: V) -> V {
    smoothstep(V::all(e0), V::all(e1), x)
}

/// Places pushed about by [`WorldGen::warped`].
struct Warped<V> {
    x: V,
    z: V,
    seed: u32,
}

impl<V: Lanes> Warped<V> {
    /// Noise there, `scale` units a wave.
    #[inline(always)]
    fn slow(&self, scale: f32, octaves: u32, salt: u32) -> V {
        fbm2(self.x / V::all(scale), self.z / V::all(scale), octaves, self.seed + salt)
    }
}

/// `$value` in the lanes where `$weight` is over 0, else 0; not worked out if there are none.
/// (A macro: a closure isn't always inlined, and if it isn't it is not compiled for AVX2.)
macro_rules! where_over_0 {
    ($weight:expr, $value:expr) => {{
        let on = $weight.gt(V::all(0.0));
        if V::any(on) { V::pick(on, $value, V::all(0.0)) } else { V::all(0.0) }
    }};
}

impl WorldGen {
    /// The shape of the columns `(x, z)`, in world samples.
    #[inline(always)]
    pub(super) fn shapes<V: Lanes>(&self, x: V, z: V) -> Shapes<V> {
        let s = self.seed;
        let c = V::all;
        let (one, half, zero) = (c(1.0), c(0.5), c(0.0));
        let (qx, qz) = self.warped(x, z);
        let q = Warped { x: qx, z: qz, seed: s };
        let from_window = self.away(x, z);
        let near = step(1500.0, 600.0, from_window);
        let around = step(260.0, 110.0, from_window);

        // Regions (`docs/design/regions.md`): slow fields that weight the terms
        // below, so a journey crosses plains, uplands, ranges and mesa
        // country instead of one mix everywhere. Near the window they give
        // way to the old weights, so the start stays as it was.
        // `wild`: 0 for low, gentle plains, 1 for rough uplands.
        let wild = step(-0.25, 0.25, q.slow(7000.0, 2, 71));
        // Long mountain chains: crests of a slow ridged noise.
        let range = step(0.55, 0.9, ridged2(qx / c(6000.0), qz / c(6000.0), 2, s + 73));

        // Land, 0 on the lowlands to 1 inland; the window is always inland.
        // Continents tens of km across, with ragged edges.
        let continent = q.slow(9000.0, 6, 3) + c(0.1);
        let land = step(-0.12, 0.18, continent.max(c(0.6) * near));
        let calm = c(0.45) + c(0.55) * step(140.0, 420.0, from_window);
        let roughness = lerp(lerp(c(0.45), c(1.7), wild), one, near);
        let hills = calm * (c(8.0) * roughness * q.slow(190.0, 3, 4) + c(2.5) * q.slow(45.0, 2, 5));
        let base = lerp(c(BASE_LEVEL - 11.0), c(BASE_LEVEL + 7.0), land) + land * hills;

        // Mountains: massifs that grow taller away from the window, terraced
        // where a regional mask says mesa; and the window's own smaller
        // peaks, always terraced.
        // Away from the start, massifs rise along the ranges (the massif
        // noise shapes peaks along them), plus a few lone ones in the wilds.
        let massif_noise = q.slow(950.0, 3, 11);
        let lone = step(-0.05, 0.35, massif_noise);
        let regional = (range * step(-0.35, 0.15, massif_noise)).max(c(0.35) * lone * wild);
        let massif = lerp(regional, lone, near) * land;
        let tall = c(40.0) + c(330.0) * step(250.0, 1400.0, from_window);
        let massif = where_over_0!(massif, massif * tall * ridged2(qx / c(330.0), qz / c(330.0), 5, s + 23).each(|r| r.powf(1.3)));
        // A narrow transition: half-terraced hills grow risers that are
        // neither cliff nor slope.
        let mesa = where_over_0!(massif, {
            let mesa = step(0.2, 0.26, q.slow(700.0, 2, 41));
            where_over_0!(mesa, mesa * lerp(step(0.0, 0.2, q.slow(4000.0, 2, 79)), one, near))
        });
        // Only real heights terrace: low swells stay smooth hills.
        let terraced = mesa * step(4.0, 14.0, massif);
        let on = terraced.gt(zero);
        let massif = if V::any(on) {
            let ledge = c(4.5) + c(3.5) * (half + half * (qx / c(500.0)).perlin2(qz / c(500.0), s + 43));
            V::pick(on, lerp(massif, self.terrace(massif, ledge, qx, qz), terraced), massif)
        } else {
            massif
        };
        let local = where_over_0!(around, {
            let local = around * step(0.05, 0.3, fbm2(x / c(110.0) + c(13.0), z / c(110.0) - c(7.0), 3, s + 31));
            let local = local * c(34.0) * (c(0.3) + c(0.8) * ridged2(x / c(38.0), z / c(38.0), 3, s + 37));
            self.terrace(local, c(5.0), qx, qz)
        });
        // Great peaks: knife-edged crests of a sharper ridged noise, raised
        // where a range runs high and the massif noise agrees, far from the
        // start only. Added after the terraces: peaks aren't mesas.
        let far = step(1200.0, 2400.0, from_window);
        let peak_mask = step(0.3, 0.8, range) * step(-0.25, 0.25, massif_noise) * land * far;
        let peaks = where_over_0!(peak_mask, {
            // Broad bodies (a slow noise) with ridged crests on them: a
            // sharp ridged noise alone made a forest of needles.
            let body = step(-0.15, 0.55, q.slow(700.0, 3, 153));
            let crest = ridged2(qx / c(380.0), qz / c(380.0), 4, s + 151);
            peak_mask * c(PEAK_HEIGHT) * body * (c(0.55) + c(0.45) * crest.each(|r| r.powf(1.5)))
        });
        let mountain = massif.max(local) + peaks;
        // Meadows: high grassy plateaus between the ranges, on a gentle
        // swell of their own; the land ramps up to them over a few hundred
        // units.
        let meadow = where_over_0!(far, step(0.25, 0.5, q.slow(3500.0, 2, 167)) * (one - range) * land * far);
        let on = meadow.gt(zero);
        let base = if V::any(on) {
            let plateau = c(MEADOW.0) + c(MEADOW.1 - MEADOW.0) * (half + half * q.slow(900.0, 2, 169)) + hills;
            V::pick(on, lerp(base, base.max(plateau), meadow), base)
        } else {
            base
        };

        // Biomes (`docs/design/biomes.md`): deserts grow dunes, long ridges
        // across a prevailing wind, wobbled so they curve and break.
        let biome = biomes(self.climates(qx, qz, near));
        let on = biome.desert.gt(zero);
        let base = if V::any(on) {
            let u = (qx * c(0.8) + qz * c(0.6)) / c(42.0) + c(1.6) * q.slow(260.0, 2, 185);
            let crest = half + half * (u * c(std::f32::consts::TAU)).each(f32::sin);
            let crest = crest * crest * crest;
            let tall = c(3.0) + c(6.0) * (half + half * q.slow(600.0, 2, 187));
            V::pick(on, base + biome.desert * land * step(BASE_LEVEL + 1.0, BASE_LEVEL + 6.0, base) * crest * tall, base)
        } else {
            base
        };

        // Summits ease off above 600, so nothing reaches `WORLD_TOP`.
        let raised = base + mountain;
        let on = raised.gt(c(600.0));
        let height = if V::any(on) { V::pick(on, c(600.0) + c(90.0) * ((raised - c(600.0)) / c(90.0)).each(f32::tanh), raised) } else { raised };
        // Kinds of mountain, by slow regions.
        let frozen = where_over_0!(far, far * step(0.15, 0.4, q.slow(5000.0, 2, 171)));
        let stony = where_over_0!(far, far * (one - frozen) * step(0.2, 0.45, q.slow(4500.0, 2, 173)));

        // Rock: terraces, and peaks above a ragged rock line.
        let steep = step(2.0, 8.0, mountain);
        let peaked = where_over_0!(steep, {
            let rock_line = c(70.0) + c(25.0) * (qx / c(160.0)).perlin2(qz / c(160.0), s + 59);
            smoothstep(rock_line - c(6.0), rock_line + c(6.0), height) * steep
        });
        let rock = (mesa * step(0.5, 2.5, massif)).max(step(0.5, 2.5, local)).max(peaked);

        // Caves.
        let high = step(BASE_LEVEL + 4.0, BASE_LEVEL + 10.0, height);
        let cave = where_over_0!(high, c(0.11) * step(0.15, 0.45, q.slow(350.0, 2, 61)) * high);

        // Deep caves, entrances and ravines: away from the start only, and
        // for ravines on land.
        let deep = step(300.0, 450.0, from_window);
        let high = deep * step(BASE_LEVEL + 10.0, BASE_LEVEL + 16.0, height);
        let entrance = where_over_0!(high, deep * step(0.42, 0.58, q.slow(260.0, 2, 141)) * step(BASE_LEVEL + 10.0, BASE_LEVEL + 16.0, height));
        let mask = where_over_0!(deep * land, deep * land * step(0.15, 0.4, q.slow(3000.0, 2, 137)));
        let on = mask.gt(zero);
        let ravine = if V::any(on) {
            let line = (qx / c(800.0)).perlin2(qz / c(800.0), s + 131).abs() * c(800.0) / c(1.6);
            let half_width = mask * (c(4.0) + c(6.0) * (half + half * (qx / c(300.0)).perlin2(qz / c(300.0), s + 139)));
            let depth = c(30.0) + c(50.0) * (half + half * (qx / c(500.0)).perlin2(qz / c(500.0), s + 143));
            [V::pick(on, line, zero), V::pick(on, half_width, zero), V::pick(on, depth, zero)]
        } else {
            [zero; 3]
        };

        Shapes { height, rock, cave, patch: q.slow(25.0, 2, 67), deep, entrance, ravine, frozen, stony, biome }
    }

    /// `(x, z)` pushed about by a slow noise: what most noises are asked at.
    #[inline(always)]
    fn warped<V: Lanes>(&self, x: V, z: V) -> (V, V) {
        let (s, c) = (self.seed, V::all);
        let (px, pz) = (x / c(420.0), z / c(420.0));
        (x + fbm2(px, pz, 3, s + 1) * c(90.0), z + fbm2(px + c(5.2), pz + c(1.3), 3, s + 2) * c(90.0))
    }

    /// Distance from the window's centre.
    #[inline(always)]
    fn away<V: Lanes>(&self, x: V, z: V) -> V {
        let c = self.window_centre();
        let (dx, dz) = (x - V::all(c.x), z - V::all(c.y));
        (dx * dx + dz * dz).sqrt()
    }

    /// Heat and moisture at warped places, `near` the start by so much.
    #[inline(always)]
    fn climates<V: Lanes>(&self, qx: V, qz: V, near: V) -> [V; 2] {
        let (s, c) = (self.seed, V::all);
        let heat = c(0.5) + c(0.75) * fbm2(qx / c(5200.0) + c(31.0), qz / c(5200.0) - c(17.0), 3, s + 181);
        let moist = c(0.5) + c(0.75) * fbm2(qx / c(3900.0) - c(7.0), qz / c(3900.0) + c(23.0), 3, s + 183);
        let (zero, one) = (c(0.0), c(1.0));
        [lerp(heat.max(zero).min(one), c(0.5), near), lerp(moist.max(zero).min(one), c(0.5), near)]
    }

    /// The climate at `p` (`docs/design/biomes.md`): heat and moisture from slow
    /// noises a few km across (on the same warped coordinates as the
    /// shape, so regions and biomes share their wobble), both 0.5 within
    /// 600 of the start and easing to their own values by 1500.
    pub fn climate(&self, p: Vec2) -> Climate {
        let (qx, qz) = self.warped(p.x, p.y);
        let [heat, moist] = self.climates(qx, qz, step(1500.0, 600.0, self.away(p.x, p.y)));
        Climate { heat, moist }
    }

    /// Terraces `raw` into flat ledges `step` apart with steep risers. The
    /// ledge edges are pushed around by noise, so they aren't contour rings,
    /// and the riser's share of each step varies.
    #[inline(always)]
    fn terrace<V: Lanes>(&self, raw: V, ledge: V, qx: V, qz: V) -> V {
        let (s, c) = (self.seed, V::all);
        let jitter = c(0.4) * ledge * fbm2(qx / c(70.0), qz / c(70.0), 2, s + 47) * smoothstep(c(0.0), ledge, raw);
        let u = (raw + jitter).max(c(0.0)) / ledge;
        let edge = c(0.78) + c(0.1) * (qx / c(200.0)).perlin2(qz / c(200.0), s + 53);
        // (`u` is never negative, so its floor is its whole part.)
        let rise = ((u - u.floor() - edge) / (c(1.0) - edge)).max(c(0.0));
        (u.floor() + rise) * ledge
    }
}

/// The biome weights of a climate `[heat, moist]`. Each is 0 at the start's (0.5, 0.5).
#[inline(always)]
pub(super) fn biomes<V: Lanes>([heat, moist]: [V; 2]) -> Biomes<V> {
    let one = V::all(1.0);
    let hot = step(0.56, 0.66, heat);
    let dry = step(0.49, 0.39, moist);
    let desert = hot * dry;
    let tundra = step(0.36, 0.27, heat);
    let savanna = step(0.6, 0.68, heat) * (one - desert);
    let temperate = one - (desert + savanna + tundra).min(one);
    let lush = step(0.6, 0.7, moist) * temperate;
    let plains = step(0.42, 0.33, moist) * temperate;
    // Cool and moist: forests in autumn colours.
    let autumn = step(0.47, 0.41, heat) * (one - tundra) * step(0.4, 0.5, moist);
    Biomes { desert, savanna, tundra, lush, plains, autumn }
}
