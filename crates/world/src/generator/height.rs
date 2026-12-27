//! How high the land is at a column, and what else of its shape follows from the same noises: the
//! first half of [`WorldGen::shapes`], and by itself what the land's shadow asks for, some ten
//! thousand columns at a time ([`WorldGen::heights_at`]).
//!
//! Most noises here only weigh others, by a [`step`] that is 0 or 1 nearly everywhere. Those are
//! asked for no more octaves than settle it ([`fbm2_past`]): the height comes out the same to the bit.

use super::{
    shape::{biomes, lerp, smoothstep, step, where_over_0, Biomes},
    *,
};
use crate::noise::{fbm2_of as fbm2, fbm2_past, ridged2_of as ridged2, ridged2_past};

/// Places pushed about by [`WorldGen::warped`].
pub(super) struct Warped<V> {
    pub x: V,
    pub z: V,
    seed: u32,
}

impl<V: Lanes> Warped<V> {
    /// Noise there, `scale` units a wave.
    #[inline(always)]
    pub fn slow(&self, scale: f32, octaves: u32, salt: u32) -> V {
        fbm2(self.x / V::all(scale), self.z / V::all(scale), octaves, self.seed + salt)
    }

    /// [`Warped::slow`] for a step between `edges` ([`fbm2_past`]).
    #[inline(always)]
    fn slow_past(&self, scale: f32, octaves: u32, salt: u32, edges: [f32; 2]) -> V {
        fbm2_past(self.x / V::all(scale), self.z / V::all(scale), octaves, self.seed + salt, edges)
    }
}

/// The land at [`Lanes::N`] columns, and what of it the rest of their shape goes by.
pub(super) struct Raised<V> {
    pub height: V,
    pub q: Warped<V>,
    pub from_window: V,
    pub land: V,
    /// 0 to 1 from 1200 to 2400 off the start.
    pub far: V,
    pub massif: V,
    pub mesa: V,
    pub local: V,
    pub mountain: V,
    pub biome: Biomes<V>,
}

on_lanes! {
    fn heights_among(gen: &WorldGen, at: &[Vec2], out: &mut Vec<f32>) -> () = heights_among_on
}

#[inline(always)]
fn heights_among_on<V: Lanes>(gen: &WorldGen, at: &[Vec2], out: &mut Vec<f32>) {
    let first = out.len();
    out.resize(first + at.len().next_multiple_of(V::N), 0.0);
    for (at, out) in at.chunks(V::N).zip(out[first..].chunks_mut(V::N)) {
        // (The last ones filled up with one of them.)
        let of = |i: usize| at.get(i).unwrap_or(&at[0]);
        gen.raised::<V, false>(V::from_fn(|i| of(i).x), V::from_fn(|i| of(i).y)).height.store(out);
    }
    out.truncate(first + at.len());
}

impl WorldGen {
    /// Appends the heights ([`Shape::height`]) of the columns `at`: a third of the work of their
    /// shapes, or less.
    pub fn heights_at(&self, at: &[Vec2], out: &mut Vec<f32>) {
        heights_among(self, at, out);
    }

    /// The land at the columns `(x, z)`, in world samples. Not `WHOLE`: of the biomes only deserts,
    /// which have dunes.
    #[inline(always)]
    pub(super) fn raised<V: Lanes, const WHOLE: bool>(&self, x: V, z: V) -> Raised<V> {
        let s = self.seed;
        let c = V::all;
        let (one, half, zero) = (c(1.0), c(0.5), c(0.0));
        let (qx, qz) = self.warped(x, z);
        let q: Warped<V> = Warped { x: qx, z: qz, seed: s };
        let from_window = self.away(x, z);
        let near = step(1500.0, 600.0, from_window);
        let around = step(260.0, 110.0, from_window);

        // Regions (`docs/design/regions.md`): slow fields that weight the terms
        // below, so a journey crosses plains, uplands, ranges and mesa
        // country instead of one mix everywhere. Near the window they give
        // way to the old weights, so the start stays as it was.
        // `wild`: 0 for low, gentle plains, 1 for rough uplands.
        let wild = step(-0.25, 0.25, q.slow_past(7000.0, 2, 71, [-0.25, 0.25]));
        // Long mountain chains: crests of a slow ridged noise.
        let range = step(0.55, 0.9, ridged2_past(qx / c(6000.0), qz / c(6000.0), 2, s + 73, [0.55, 0.9]));

        // Land, 0 on the lowlands to 1 inland; the window is always inland.
        // Continents tens of km across, with ragged edges.
        let inland = near.lt(c(0.3));
        let continent = if V::any(inland) { q.slow_past(9000.0, 6, 3, [-0.22, 0.08]) + c(0.1) } else { zero };
        let land = step(-0.12, 0.18, continent.max(c(0.6) * near));
        let calm = c(0.45) + c(0.55) * step(140.0, 420.0, from_window);
        let roughness = lerp(lerp(c(0.45), c(1.7), wild), one, near);
        let hills = where_over_0!(land, calm * (c(8.0) * roughness * q.slow(190.0, 3, 4) + c(2.5) * q.slow(45.0, 2, 5)));
        let base = lerp(c(BASE_LEVEL - 11.0), c(BASE_LEVEL + 7.0), land) + land * hills;

        // Mountains: massifs that grow taller away from the window, terraced
        // where a regional mask says mesa; and the window's own smaller
        // peaks, always terraced.
        // Away from the start, massifs rise along the ranges (the massif
        // noise shapes peaks along them), plus a few lone ones in the wilds.
        let massif_noise = where_over_0!(range + wild + near, q.slow_past(950.0, 3, 11, [-0.35, 0.35]));
        let lone = step(-0.05, 0.35, massif_noise);
        let regional = (range * step(-0.35, 0.15, massif_noise)).max(c(0.35) * lone * wild);
        let massif = lerp(regional, lone, near) * land;
        let tall = c(40.0) + c(330.0) * step(250.0, 1400.0, from_window);
        let massif = where_over_0!(massif, massif * tall * ridged2(qx / c(330.0), qz / c(330.0), 5, s + 23).each(|r| r.powf(1.3)));
        // A narrow transition: half-terraced hills grow risers that are
        // neither cliff nor slope.
        let mesa = where_over_0!(massif, {
            let mesa = step(0.2, 0.26, q.slow_past(700.0, 2, 41, [0.2, 0.26]));
            where_over_0!(mesa, mesa * lerp(step(0.0, 0.2, q.slow_past(4000.0, 2, 79, [0.0, 0.2])), one, near))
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
            let local = around * step(0.05, 0.3, fbm2_past(x / c(110.0) + c(13.0), z / c(110.0) - c(7.0), 3, s + 31, [0.05, 0.3]));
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
            let body = step(-0.15, 0.55, q.slow_past(700.0, 3, 153, [-0.15, 0.55]));
            let crest = ridged2(qx / c(380.0), qz / c(380.0), 4, s + 151);
            peak_mask * c(PEAK_HEIGHT) * body * (c(0.55) + c(0.45) * crest.each(|r| r.powf(1.5)))
        });
        let mountain = massif.max(local) + peaks;
        // Meadows: high grassy plateaus between the ranges, on a gentle
        // swell of their own; the land ramps up to them over a few hundred
        // units.
        let meadow = where_over_0!(far, step(0.25, 0.5, q.slow_past(3500.0, 2, 167, [0.25, 0.5])) * (one - range) * land * far);
        let on = meadow.gt(zero);
        let base = if V::any(on) {
            let plateau = c(MEADOW.0) + c(MEADOW.1 - MEADOW.0) * (half + half * q.slow(900.0, 2, 169)) + hills;
            V::pick(on, lerp(base, base.max(plateau), meadow), base)
        } else {
            base
        };

        // Biomes (`docs/design/biomes.md`): deserts grow dunes, long ridges
        // across a prevailing wind, wobbled so they curve and break.
        let biome = self.settled_biomes::<V, WHOLE>(qx, qz, near);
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
        Raised { height, q, from_window, land, far, massif, mesa, local, mountain, biome }
    }

    /// The biome weights at warped places, `near` the start by so much. Not `WHOLE`: the deserts'
    /// alone, the others 0.
    #[inline(always)]
    fn settled_biomes<V: Lanes, const WHOLE: bool>(&self, qx: V, qz: V, near: V) -> Biomes<V> {
        let (s, c) = (self.seed, V::all);
        let (zero, one) = (c(0.0), c(1.0));
        let none = Biomes { desert: zero, savanna: zero, tundra: zero, lush: zero, plains: zero, autumn: zero };
        if !V::any(near.lt(one)) {
            // Heat and moisture are 0.5.
            return none;
        }
        if V::any(near.gt(zero)) {
            let biome = biomes(self.climates(qx, qz, near));
            return if WHOLE { biome } else { Biomes { desert: biome.desert, ..none } };
        }
        // As `climates`, where what is over or under all biomes' edges is settled.
        let of = |noise: V| (c(0.5) + c(0.75) * noise).max(zero).min(one);
        let heat = |edges: [f32; 2]| of(fbm2_past(qx / c(5200.0) + c(31.0), qz / c(5200.0) - c(17.0), 3, s + 181, edges.map(|e| (e - 0.5) / 0.75)));
        let moist = |edges: [f32; 2]| of(fbm2_past(qx / c(3900.0) - c(7.0), qz / c(3900.0) + c(23.0), 3, s + 183, edges.map(|e| (e - 0.5) / 0.75)));
        if WHOLE {
            return biomes([heat([0.27, 0.68]), moist([0.33, 0.7])]);
        }
        let heat = heat([0.56, 0.66]);
        let hot = heat.gt(c(0.56));
        if V::any(hot) { Biomes { desert: biomes([heat, moist([0.39, 0.49])]).desert, ..none } } else { none }
    }

    /// `(x, z)` pushed about by a slow noise: what most noises are asked at.
    #[inline(always)]
    pub(super) fn warped<V: Lanes>(&self, x: V, z: V) -> (V, V) {
        let (s, c) = (self.seed, V::all);
        let (px, pz) = (x / c(420.0), z / c(420.0));
        (x + fbm2(px, pz, 3, s + 1) * c(90.0), z + fbm2(px + c(5.2), pz + c(1.3), 3, s + 2) * c(90.0))
    }

    /// Distance from the window's centre.
    #[inline(always)]
    pub(super) fn away<V: Lanes>(&self, x: V, z: V) -> V {
        let c = self.window_centre();
        let (dx, dz) = (x - V::all(c.x), z - V::all(c.y));
        (dx * dx + dz * dz).sqrt()
    }

    /// Heat and moisture at warped places, `near` the start by so much.
    #[inline(always)]
    pub(super) fn climates<V: Lanes>(&self, qx: V, qz: V, near: V) -> [V; 2] {
        let (s, c) = (self.seed, V::all);
        let heat = c(0.5) + c(0.75) * fbm2(qx / c(5200.0) + c(31.0), qz / c(5200.0) - c(17.0), 3, s + 181);
        let moist = c(0.5) + c(0.75) * fbm2(qx / c(3900.0) - c(7.0), qz / c(3900.0) + c(23.0), 3, s + 183);
        let (zero, one) = (c(0.0), c(1.0));
        [lerp(heat.max(zero).min(one), c(0.5), near), lerp(moist.max(zero).min(one), c(0.5), near)]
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
