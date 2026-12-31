//! The large-scale shape of the land at a column: heights, biomes, and where caves may be.
//!
//! Written once for any number of columns at a time ([`Lanes`]); what a term is worth is
//! worked out only where its weight isn't 0, so a new region or biome costs nothing elsewhere.
//! [`WorldGen::shape`] is one column of it.

use super::{layers::Land, params, *};
use crate::{lanes::Lanes, noise::{fbm2_of as fbm2, ridged2_of as ridged2}};

/// [`Shape`], of [`Lanes::N`] columns.
#[derive(Clone, Copy)]
pub(super) struct Shapes<V> {
    pub height: V,
    pub rock: V,
    pub crag: V,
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
            b.desert, b.savanna, b.tundra, b.lush, b.plains, b.autumn, self.crag,
        ];
        let mut v = [[0.0f32; 8]; 18];
        for (v, x) in v.iter_mut().zip(all) {
            x.store(v);
        }
        for (i, to) in to.iter_mut().enumerate().take(V::N) {
            let f = |k: usize| v[k][i];
            *to = Shape {
                height: f(0),
                rock: f(1),
                crag: f(17),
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
        let Params { land: l, mountains: m, terms: t, biomes: b, caves: k, .. } = self.params();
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
        let wild = step(-0.25, 0.25, q.slow(l.wild_size, 2, 71));
        // Long mountain chains: crests of a slow ridged noise.
        let range = step(0.55, 0.9, ridged2(qx / c(m.range_size), qz / c(m.range_size), 2, s + 73));

        // Land, 0 on the lowlands to 1 inland; the window is always inland.
        // Continents tens of km across, with ragged edges.
        let continent = q.slow(l.continent_size, 6, 3) + c(l.inland);
        let land = step(-0.12, 0.18, continent.max(c(0.6) * near));
        let calm = c(0.45) + c(0.55) * step(140.0, 420.0, from_window);
        let roughness = lerp(lerp(c(l.roughness.0), c(l.roughness.1), wild), one, near);
        let hills = calm * (c(l.hill_height) * roughness * q.slow(l.hill_size, 3, 4) + c(l.bump_height) * q.slow(l.bump_size, 2, 5));
        let base = lerp(c(l.base_level - 11.0), c(l.base_level + 7.0), land) + land * hills;

        // Mountains: massifs that grow taller away from the window, terraced
        // where a regional mask says mesa; and the window's own smaller
        // peaks, always terraced.
        // Away from the start, massifs rise along the ranges (the massif
        // noise shapes peaks along them), plus a few lone ones in the wilds.
        let massif_noise = q.slow(m.massif_size, 3, 11);
        let lone = step(-0.05, 0.35, massif_noise);
        let regional = (range * step(-0.35, 0.15, massif_noise)).max(c(0.35) * lone * wild);
        let massif = if t.massifs { lerp(regional, lone, near) * land } else { zero };
        let tall = c(40.0) + c(m.massif_height) * step(250.0, 1400.0, from_window);
        let massif = where_over_0!(massif, massif * tall * ridged2(qx / c(m.ridge_size), qz / c(m.ridge_size), 5, s + 23).each(|r| r.powf(1.3)));
        // A narrow transition: half-terraced hills grow risers that are
        // neither cliff nor slope.
        let mesa = where_over_0!(if t.terraces { massif } else { zero }, {
            let mesa = step(m.mesa.0, m.mesa.1, q.slow(700.0, 2, 41));
            where_over_0!(mesa, mesa * lerp(step(0.0, 0.2, q.slow(4000.0, 2, 79)), one, near))
        });
        // Only real heights terrace: low swells stay smooth hills.
        let terraced = mesa * step(4.0, 14.0, massif);
        let on = terraced.gt(zero);
        let massif = if V::any(on) {
            let ledge = c(m.terrace.0) + c(m.terrace.1 - m.terrace.0) * (half + half * (qx / c(500.0)).perlin2(qz / c(500.0), s + 43));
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
        let peak_mask = if t.peaks { step(0.3, 0.8, range) * step(-0.25, 0.25, massif_noise) * land * far } else { zero };
        let peaks = where_over_0!(peak_mask, {
            // Broad bodies (a slow noise) with ridged crests on them: a
            // sharp ridged noise alone made a forest of needles.
            let body = step(-0.15, 0.55, q.slow(700.0, 3, 153));
            let crest = ridged2(qx / c(m.peak_size), qz / c(m.peak_size), 4, s + 151);
            peak_mask * c(m.peak_height) * body * (c(0.55) + c(0.45) * crest.each(|r| r.powf(1.5)))
        });
        let mountain = massif.max(local) + peaks;
        // Meadows: high grassy plateaus between the ranges, on a gentle
        // swell of their own; the land ramps up to them over a few hundred
        // units.
        let meadow = where_over_0!(if t.meadows { far } else { zero }, step(0.25, 0.5, q.slow(m.meadow_size, 2, 167)) * (one - range) * land * far);
        let on = meadow.gt(zero);
        let base = if V::any(on) {
            let plateau = c(m.meadow.0) + c(m.meadow.1 - m.meadow.0) * (half + half * q.slow(900.0, 2, 169)) + hills;
            V::pick(on, lerp(base, base.max(plateau), meadow), base)
        } else {
            base
        };

        // Biomes (`docs/design/biomes.md`): deserts grow dunes, long ridges
        // across a prevailing wind, wobbled so they curve and break.
        let biome = biomes(b, self.climates(qx, qz, near));
        let on = if t.dunes { biome.desert } else { zero }.gt(zero);
        let base = if V::any(on) {
            let u = (qx * c(0.8) + qz * c(0.6)) / c(b.dune_size) + c(1.6) * q.slow(260.0, 2, 185);
            let crest = half + half * (u * c(std::f32::consts::TAU)).each(f32::sin);
            let crest = crest * crest * crest;
            let tall = c(b.dune_height.0) + c(b.dune_height.1 - b.dune_height.0) * (half + half * q.slow(600.0, 2, 187));
            V::pick(on, base + biome.desert * land * step(l.base_level + 1.0, l.base_level + 6.0, base) * crest * tall, base)
        } else {
            base
        };

        let raised = base + mountain;
        let (raised, crag) = if self.params().layers.is_empty() {
            (raised, zero)
        } else {
            let (added, crag) = self.layered(qx, qz, Land { inland: land, mountain, biome: &biome });
            (raised + added, crag)
        };
        // Summits ease off above 600, so nothing reaches `WORLD_TOP`.
        let on = raised.gt(c(600.0));
        let height = if V::any(on) { V::pick(on, c(600.0) + c(90.0) * ((raised - c(600.0)) / c(90.0)).each(f32::tanh), raised) } else { raised };
        let height = height.max(c(LOWEST));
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
        let high = step(l.base_level + 4.0, l.base_level + 10.0, height);
        let cave = where_over_0!(high, c(k.shallow_width) * step(0.15, 0.45, q.slow(350.0, 2, 61)) * high);

        // Deep caves, entrances and ravines: away from the start only, and
        // for ravines on land.
        let deep = step(300.0, 450.0, from_window);
        let high = deep * step(l.base_level + 10.0, l.base_level + 16.0, height);
        let entrance = where_over_0!(high, deep * step(k.entrances.0, k.entrances.1, q.slow(260.0, 2, 141)) * step(l.base_level + 10.0, l.base_level + 16.0, height));
        let mask = where_over_0!(deep * land, deep * land * step(k.ravines.0, k.ravines.1, q.slow(3000.0, 2, 137)));
        let on = mask.gt(zero);
        let ravine = if V::any(on) {
            let line = (qx / c(800.0)).perlin2(qz / c(800.0), s + 131).abs() * c(800.0) / c(1.6);
            let half_width = mask * (c(k.ravine_width.0) + c(k.ravine_width.1 - k.ravine_width.0) * (half + half * (qx / c(300.0)).perlin2(qz / c(300.0), s + 139)));
            let depth = c(k.ravine_depth.0) + c(k.ravine_depth.1 - k.ravine_depth.0) * (half + half * (qx / c(500.0)).perlin2(qz / c(500.0), s + 143));
            [V::pick(on, line, zero), V::pick(on, half_width, zero), V::pick(on, depth, zero)]
        } else {
            [zero; 3]
        };

        Shapes { height, rock, crag, cave, patch: q.slow(25.0, 2, 67), deep, entrance, ravine, frozen, stony, biome }
    }

    /// `(x, z)` pushed about by a slow noise: what most noises are asked at.
    #[inline(always)]
    pub(super) fn warped<V: Lanes>(&self, x: V, z: V) -> (V, V) {
        let (s, c, l) = (self.seed, V::all, &self.params().land);
        let (px, pz) = (x / c(l.warp_size), z / c(l.warp_size));
        (x + fbm2(px, pz, 3, s + 1) * c(l.warp), z + fbm2(px + c(5.2), pz + c(1.3), 3, s + 2) * c(l.warp))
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
        let (s, c, b) = (self.seed, V::all, &self.params().biomes);
        let heat = c(b.heat) + c(b.contrast) * fbm2(qx / c(b.heat_size) + c(31.0), qz / c(b.heat_size) - c(17.0), 3, s + 181);
        let moist = c(b.moisture) + c(b.contrast) * fbm2(qx / c(b.moisture_size) - c(7.0), qz / c(b.moisture_size) + c(23.0), 3, s + 183);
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
pub(super) fn biomes<V: Lanes>(b: &params::Biomes, [heat, moist]: [V; 2]) -> Biomes<V> {
    let one = V::all(1.0);
    let hot = step(b.desert_heat.0, b.desert_heat.1, heat);
    let dry = step(b.desert_moisture.0, b.desert_moisture.1, moist);
    let desert = hot * dry;
    let tundra = step(b.tundra_heat.0, b.tundra_heat.1, heat);
    let savanna = step(b.savanna_heat.0, b.savanna_heat.1, heat) * (one - desert);
    let temperate = one - (desert + savanna + tundra).min(one);
    let lush = step(b.lush_moisture.0, b.lush_moisture.1, moist) * temperate;
    let plains = step(b.plains_moisture.0, b.plains_moisture.1, moist) * temperate;
    // Cool and moist: forests in autumn colours.
    let autumn = step(b.autumn_heat.0, b.autumn_heat.1, heat) * (one - tundra) * step(0.4, 0.5, moist);
    Biomes { desert, savanna, tundra, lush, plains, autumn }
}
