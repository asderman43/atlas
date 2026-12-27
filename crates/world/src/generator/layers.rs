//! Noise layers added to the land: the list `layers` of `assets/world/generation.yaml`.
//!
//! A layer is a noise of -1 to 1 or 0 to 1, times its height, times how much a place is of where
//! it applies. All go into the height of [`Shape`](super::Shape), before the summits' easing and
//! the lowest ground: the quick and the plain way of filling, and what is said to be all rock or
//! all air, know the land by the heights of its columns alone, so none of them has to know of
//! layers. No layers, the same world as without this file.

use super::{
    params::{Layer, Noise, Where},
    shape::{lerp, step, Biomes},
    *,
};
use crate::noise::{fbm2_of as fbm2, ridged2_of as ridged2};

/// What a layer may be bound to, of [`Lanes::N`] columns.
pub(super) struct Land<'a, V> {
    /// 0 on the lowlands to 1 inland.
    pub inland: V,
    /// What mountains add here.
    pub mountain: V,
    pub biome: &'a Biomes<V>,
}

impl WorldGen {
    /// What the layers add to the height at the places `(qx, qz)`, pushed about as the land is.
    #[inline(always)]
    pub(super) fn layered<V: Lanes>(&self, qx: V, qz: V, land: Land<V>) -> V {
        let (c, b) = (V::all, land.biome);
        let one = c(1.0);
        let mut sum = c(0.0);
        for layer in self.params().layers.iter().filter(|l| l.active) {
            let weight = match layer.place {
                Where::Everywhere => one,
                Where::Lowland => one - land.inland,
                Where::Inland => land.inland,
                Where::Mountains => step(4.0, 30.0, land.mountain),
                Where::Meadows => (one - (b.desert + b.savanna + b.tundra + b.lush + b.plains)).max(c(0.0)),
                Where::Autumn => b.autumn,
                Where::Lush => b.lush,
                Where::Plains => b.plains,
                Where::Savanna => b.savanna,
                Where::Desert => b.desert,
                Where::Tundra => b.tundra,
            };
            let on = weight.gt(c(0.0));
            if V::any(on) {
                sum = V::pick(on, sum + weight * c(layer.height) * self.noise_of(layer, qx, qz), sum);
            }
        }
        sum
    }

    #[inline(always)]
    fn noise_of<V: Lanes>(&self, layer: &Layer, qx: V, qz: V) -> V {
        let (c, seed) = (V::all, self.seed + 3001 + layer.pattern * 131);
        let (x, z) = (qx / c(layer.size), qz / c(layer.size));
        match layer.kind {
            Noise::Hills => fbm2(x, z, 3, seed),
            Noise::Ridges => ridged2(x, z, 4, seed),
            Noise::Plateaus => step(-0.05, 0.15, fbm2(x, z, 2, seed)),
            Noise::Waves => {
                // As the dunes: long crests across a wind, wobbled so that they curve and break.
                let u = x * c(0.8) + z * c(0.6) + c(1.6) * fbm2(x / c(6.0), z / c(6.0), 2, seed);
                let crest = lerp(c(0.5), c(1.0), (u * c(std::f32::consts::TAU)).each(f32::sin));
                crest * crest * crest
            }
        }
    }
}
