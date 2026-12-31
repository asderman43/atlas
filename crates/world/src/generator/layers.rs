//! Noise layers added to the land: the list `layers` of `assets/world/generation.yaml`.
//!
//! A layer is a noise of -1 to 1 or 0 to 1, put through its curve if it has one (`curve.rs`),
//! times its height, times how much a place is of where it applies. A layer with `rock` also says
//! how craggy the place is, and where a column there turns out steep it is rock
//! ([`WorldGen::rock_at`]). All go into the height of [`Shape`](super::Shape), before the summits' easing and
//! the lowest ground: the quick and the plain way of filling, and what is said to be all rock or
//! all air, know the land by the heights of its columns alone, so none of them has to know of
//! layers. No layers, the same world as without this file.

use super::{
    curve::Cubic,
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

/// A wobble of 1 pushes the curve's input by so much of the finer noise,
const WOBBLE: f32 = 0.25;
/// whose waves are so many times shorter than the layer's size.
const FINER: f32 = 6.0;

/// In a world with layers, the most rock makes the ground rough straight up, in units. Roughness
/// pushes the surface by `cliff_roughness · rock` across it, so `√(1 + slope²)` times that
/// upwards, and on a wall the columns have nothing there to hold it: it would hang in the air.
pub(super) const REACH: f32 = 5.0;

/// A layer at a place, as [`WorldGen::layer_at`] gives it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayerPlace {
    /// What goes into the curve: the noise, wobbled.
    pub input: f32,
    /// What the layer adds to the height where it applies wholly.
    pub height: f32,
    /// How much that rises a unit, as a column at step 1 takes it.
    pub slope: f32,
}

impl WorldGen {
    /// `layer` at the places `at`, for maps and curves (`crates/lab`): it need not be one of
    /// this world's.
    pub fn layer_at(&self, layer: &Layer, at: &[Vec2]) -> Vec<LayerPlace> {
        traced(self, layer, layer.curve.cubic().as_ref(), at)
    }

    /// How much of a column is rock, whose ground rises by `slope` a unit at its own step: the
    /// land's own, and where a layer's place is steep, whatever made it so. With layers, no more
    /// than keeps its roughness within [`REACH`].
    pub(super) fn rock_at(&self, shape: &Shape, slope: f32) -> f32 {
        if !self.params().layers.iter().any(|l| l.active) {
            return shape.rock;
        }
        let rock = shape.rock.max(shape.crag * step(0.9, 1.5, slope));
        let rough = self.params().ground.cliff_roughness;
        if rough > 0.0 { rock.min(REACH / (rough * (1.0 + slope * slope).sqrt())) } else { rock }
    }

    /// What the layers add to the height at the places `(qx, qz)`, pushed about as the land is,
    /// and how craggy they make them: the most of a layer's `rock` times where it applies.
    #[inline(always)]
    pub(super) fn layered<V: Lanes>(&self, qx: V, qz: V, land: Land<V>) -> (V, V) {
        let (c, b) = (V::all, land.biome);
        let one = c(1.0);
        let (mut sum, mut crag) = (c(0.0), c(0.0));
        for (layer, curve) in self.params().layers.iter().zip(&self.rules.curves).filter(|(l, _)| l.active) {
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
                let (_, value) = self.curved(layer, curve.as_ref(), qx, qz);
                sum = V::pick(on, sum + weight * c(layer.height) * value, sum);
                crag = V::pick(on, crag.max(c(layer.rock) * weight), crag);
            }
        }
        (sum, crag)
    }

    /// The curve's input at `(qx, qz)`, wobbled, and what it gives.
    #[inline(always)]
    fn curved<V: Lanes>(&self, layer: &Layer, curve: Option<&Cubic>, qx: V, qz: V) -> (V, V) {
        let n = self.noise_of(layer, qx, qz);
        let Some(curve) = curve else {
            return (n, n);
        };
        let n = if layer.wobble > 0.0 {
            let (finer, seed) = (V::all(FINER / layer.size), self.seed_of(layer) + 67);
            n + V::all(WOBBLE * layer.wobble) * fbm2(qx * finer, qz * finer, 2, seed)
        } else {
            n
        };
        (n, curve.at(n))
    }

    #[inline(always)]
    fn seed_of(&self, layer: &Layer) -> u32 {
        self.seed + 3001 + layer.pattern * 131
    }

    #[inline(always)]
    fn noise_of<V: Lanes>(&self, layer: &Layer, qx: V, qz: V) -> V {
        let (c, seed) = (V::all, self.seed_of(layer));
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

on_lanes! {
    fn traced(gen: &WorldGen, layer: &Layer, curve: Option<&Cubic>, at: &[Vec2]) -> Vec<LayerPlace> = traced_on
}

#[inline(always)]
fn traced_on<V: Lanes>(gen: &WorldGen, layer: &Layer, curve: Option<&Cubic>, at: &[Vec2]) -> Vec<LayerPlace> {
    let mut out = Vec::with_capacity(at.len());
    for at in at.chunks(V::N) {
        // (The last ones filled up with one of them.)
        let of = |i: usize| at.get(i).unwrap_or(&at[0]);
        let (x, z) = (V::from_fn(|i| of(i).x), V::from_fn(|i| of(i).y));
        let (mut input, mut value) = (V::all(0.0), [V::all(0.0); 5]);
        // The place, and a unit on and back along x and z: the slope as a column takes it.
        // (A loop, so that the noises are inlined once.)
        for (i, (dx, dz)) in [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)].into_iter().enumerate() {
            let (qx, qz) = gen.warped(x + V::all(dx), z + V::all(dz));
            let (n, v) = gen.curved(layer, curve, qx, qz);
            value[i] = v;
            if i == 0 {
                input = n;
            }
        }
        let half = V::all(layer.height * 0.5);
        let (gx, gz) = (half * (value[1] - value[2]), half * (value[3] - value[4]));
        let (value, slope) = (value[0], (gx * gx + gz * gz).sqrt());
        let mut v = [[0.0f32; 8]; 3];
        for (v, x) in v.iter_mut().zip([input, V::all(layer.height) * value, slope]) {
            x.store(v);
        }
        out.extend((0..at.len()).map(|i| LayerPlace { input: v[0][i], height: v[1][i], slope: v[2][i] }));
    }
    out
}
