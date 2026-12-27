//! The large-scale shape of the land at a column: heights, biomes, and where caves may be.
//!
//! Written once for any number of columns at a time ([`Lanes`]); what a term is worth is
//! worked out only where its weight isn't 0, so a new region or biome costs nothing elsewhere.
//! [`WorldGen::shape`] is one column of it.

use super::{height::Raised, *};
use crate::lanes::Lanes;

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

/// `$value` in the lanes where `$weight` is over 0, else 0; not worked out if there are none.
/// (A macro: a closure isn't always inlined, and if it isn't it is not compiled for AVX2.)
macro_rules! where_over_0 {
    ($weight:expr, $value:expr) => {{
        let on = $weight.gt(V::all(0.0));
        if V::any(on) { V::pick(on, $value, V::all(0.0)) } else { V::all(0.0) }
    }};
}

pub(super) use where_over_0;

impl WorldGen {
    /// The shape of the columns `(x, z)`, in world samples.
    #[inline(always)]
    pub(super) fn shapes<V: Lanes>(&self, x: V, z: V) -> Shapes<V> {
        let Raised { height, q, from_window, land, far, massif, mesa, local, mountain, biome } = self.raised::<V, true>(x, z);
        let (s, c) = (self.seed, V::all);
        let (one, half, zero) = (c(1.0), c(0.5), c(0.0));
        let (qx, qz) = (q.x, q.z);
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

    /// The climate at `p` (`docs/design/biomes.md`): heat and moisture from slow
    /// noises a few km across (on the same warped coordinates as the
    /// shape, so regions and biomes share their wobble), both 0.5 within
    /// 600 of the start and easing to their own values by 1500.
    pub fn climate(&self, p: Vec2) -> Climate {
        let (qx, qz) = self.warped(p.x, p.y);
        let [heat, moist] = self.climates(qx, qz, step(1500.0, 600.0, self.away(p.x, p.y)));
        Climate { heat, moist }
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
