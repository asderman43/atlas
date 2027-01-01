//! The grass tufts: on grass ground near the camera.

use bevy_math::prelude::*;

use super::{cell_hash, column_top, smoothstep, unit, CELL};
use crate::{
    generator::{Biome, WorldGen},
    lod::NodeKey,
    noise::{hash, perlin2},
};
use atlas_voxel::{Material, VoxelBuffer};

/// Grass tuft spacing, in world units.
pub const TUFT: f32 = 1.25;

/// A tuft of grass blades, or flowers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuft {
    /// Its root, on the ground, in world units.
    pub root: Vec3,
    /// Blade height, in world units.
    pub height: f32,
    pub yaw: f32,
    /// Colour variation, -1 to 1.
    pub tint: f32,
    /// A flower's colour index (0–3), if it is one.
    pub flower: Option<u8>,
    /// How dry the blades are, 0 (green) to 1 (straw): savanna and plains.
    pub dry: f32,
    /// A cluster of glowing cave mushrooms instead, of this hue (0–2).
    pub glow: Option<u8>,
}

/// The grass tufts of level-0 node `key` (buffer `buffer`, generator +
/// edits): on grass ground, the denser where the ground
/// is flatter, with a few flowers. Near the camera only (the window and
/// the ring round it).
pub fn grass(gen: &WorldGen, key: NodeKey, buffer: &VoxelBuffer) -> Vec<Tuft> {
    if key.level != 0 {
        return Vec::new();
    }
    let (min, max) = (key.min(), key.max());
    // The buffer's samples are `step` world units apart.
    let (origin, step) = (key.sample_origin(), key.step() as f32);
    let n = buffer.size();
    let seed = gen.seed;
    // The ground's top per buffer column, once.
    let tops: Vec<Option<(f32, Material)>> = (0..n * n).map(|j| column_top(buffer, j % n, j / n)).collect();
    // The biome per 6-unit block (the generator is slow per tuft).
    let mut biomes: bevy_platform::collections::HashMap<IVec2, Biome> = Default::default();
    let mut tufts = Vec::new();
    let (c0, c1) = ((min.xz().as_vec2() / TUFT).floor().as_ivec2(), (max.xz().as_vec2() / TUFT).ceil().as_ivec2());
    for cz in c0.y..c1.y {
        for cx in c0.x..c1.x {
            let cell = IVec2::new(cx, cz);
            let h = cell_hash(cell, seed, 0x9a55);
            let p = (cell.as_vec2() + Vec2::new(unit(h), unit(hash(h ^ 0x77))) * 0.9 + 0.05) * TUFT;
            if p.x < min.x as f32 || p.x >= max.x as f32 || p.y < min.z as f32 || p.y >= max.z as f32 {
                continue;
            }
            let l = (p - origin.xz().as_vec2()) / step;
            let (i, k) = (l.x.floor() as usize, l.y.floor() as usize);
            if i + 1 >= n || k + 1 >= n {
                continue;
            }
            let at = |a: usize, b: usize| tops[(i + a) + n * (k + b)];
            let (Some(t00), Some(t10), Some(t01), Some(t11)) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1)) else { continue };
            if [t00, t10, t01, t11].iter().any(|t| t.1 != Material::Grass) {
                continue;
            }
            let f = l - Vec2::new(i as f32, k as f32);
            let y = ((t00.0 * (1.0 - f.x) + t10.0 * f.x) * (1.0 - f.y) + (t01.0 * (1.0 - f.x) + t11.0 * f.x) * f.y) * step + origin.y as f32;
            if y < min.y as f32 || y >= max.y as f32 {
                continue;
            }
            // (Rise per unit: a sample over a sample.)
            let slope = Vec2::new(t10.0 - t00.0 + t11.0 - t01.0, t01.0 - t00.0 + t11.0 - t10.0).length() / 2.0;
            let r = unit(hash(h ^ 0x3131));
            // Thinner on slopes, and in patches.
            let patch = 0.65 + 0.35 * perlin2(p.x / 23.0, p.y / 23.0, seed + 421);
            if r > patch * (1.0 - smoothstep(0.35, 0.8, slope)) {
                continue;
            }
            let block = (p / CELL as f32).floor().as_ivec2();
            let b = *biomes.entry(block).or_insert_with(|| gen.climate((block.as_vec2() + 0.5) * CELL as f32).biome());
            let k = unit(hash(h ^ 0x5151));
            // Plains are full of flowers; the savanna has none.
            let flower = (k < (0.035 + 0.14 * b.plains) * (1.0 - b.savanna)).then(|| (hash(h ^ 0x6161) % 4) as u8);
            tufts.push(Tuft {
                root: Vec3::new(p.x, y, p.y),
                // Savanna grass grows tall.
                height: (0.45 + 0.5 * unit(hash(h ^ 0x4141))) * (0.6 + 0.6 * patch) * (1.0 + 0.6 * b.savanna),
                yaw: unit(hash(h ^ 0x2121)) * std::f32::consts::TAU,
                tint: unit(hash(h ^ 0x1111)) * 2.0 - 1.0,
                flower,
                dry: (b.savanna + 0.4 * b.plains).min(1.0),
                glow: None,
            });
        }
    }
    tufts
}
