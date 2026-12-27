//! Experiment (`experiment/grass-far`): grass as 8-byte records per node, for levels 0 to 2.
//!
//! Candidates lie on one grid for every level, each with a priority `u`; a node keeps those
//! under its share. So a coarse node's tufts are a subset of a finer node's, at the same places.

use bevy_math::prelude::*;

use super::{cell_hash, column_top, smoothstep, unit};
use crate::{
    generator::{Biome, WorldGen},
    lod::NodeKey,
    noise::{hash, perlin2},
};
use atlas_voxel::{Material, VoxelBuffer};

/// Mean share of candidates the patch noise keeps.
const PATCH: f32 = 0.65;
/// Side of the block that shares one biome.
const BIOME_BLOCK: f32 = 24.0;

/// A node's tufts, sorted by priority.
pub struct Records {
    /// `x12 | z12 | yaw4 | kind4`, `y16 | height4 | tint4 | priority8` (priority last).
    pub records: Vec<[u32; 2]>,
    /// The box of the roots, in buffer units.
    pub min: Vec3,
    pub max: Vec3,
}

/// The tufts of node `key`: `full` a square unit at level 0 next to the camera, of which the
/// node holds `keep` a square unit.
pub fn scatter(gen: &WorldGen, key: NodeKey, buffer: &VoxelBuffer, full: f32, keep: f32) -> Records {
    let (min, max) = (key.min(), key.max());
    let origin = key.sample_origin().as_vec3();
    let step = key.step() as f32;
    let n = buffer.size();
    let seed = gen.seed;
    let tops: Vec<Option<(f32, Material)>> = (0..n * n).map(|j| column_top(buffer, j % n, j / n)).collect();
    let mut biomes: bevy_platform::collections::HashMap<IVec2, Biome> = Default::default();
    let mut out: Vec<[u32; 2]> = Vec::new();
    let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
    // The grid: fine enough that the patches still leave `full`.
    let cell_size = (PATCH / full).sqrt();
    let share = (keep / full).min(1.0);
    let c0 = (min.xz().as_vec2() / cell_size).floor().as_ivec2();
    let c1 = (max.xz().as_vec2() / cell_size).ceil().as_ivec2();
    for cz in c0.y..c1.y {
        for cx in c0.x..c1.x {
            let cell = IVec2::new(cx, cz);
            let h = cell_hash(cell, seed, 0x9a55);
            let u = unit(hash(h ^ 0x9191));
            if u >= share {
                continue;
            }
            let p = (cell.as_vec2() + Vec2::new(unit(h), unit(hash(h ^ 0x77))) * 0.9 + 0.05) * cell_size;
            if p.x < min.x as f32 || p.x >= max.x as f32 || p.y < min.z as f32 || p.y >= max.z as f32 {
                continue;
            }
            let l = (p - origin.xz()) / step;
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
            let top = (t00.0 * (1.0 - f.x) + t10.0 * f.x) * (1.0 - f.y) + (t01.0 * (1.0 - f.x) + t11.0 * f.x) * f.y;
            let y = top * step + origin.y;
            if y < min.y as f32 || y >= max.y as f32 {
                continue;
            }
            let slope = Vec2::new(t10.0 - t00.0 + t11.0 - t01.0, t01.0 - t00.0 + t11.0 - t10.0).length() / 2.0;
            let patch = PATCH + 0.35 * perlin2(p.x / 23.0, p.y / 23.0, seed + 421);
            if unit(hash(h ^ 0x3131)) > patch * (1.0 - smoothstep(0.35, 0.8, slope)) {
                continue;
            }
            let block = (p / BIOME_BLOCK).floor().as_ivec2();
            let b = *biomes.entry(block).or_insert_with(|| gen.climate((block.as_vec2() + 0.5) * BIOME_BLOCK).biome());
            let flower = unit(hash(h ^ 0x5151)) < (0.035 + 0.14 * b.plains) * (1.0 - b.savanna);
            let dry = (((b.savanna + 0.4 * b.plains).min(1.0)) * 7.0).round() as u32;
            let height = (0.45 + 0.5 * unit(hash(h ^ 0x4141))) * (0.6 + 0.6 * patch) * (1.0 + 0.6 * b.savanna);
            let local = Vec3::new((p.x - origin.x) / step, top, (p.y - origin.z) / step);
            lo = lo.min(local);
            hi = hi.max(local);
            let q = |v: f32, bits: u32| (v.clamp(0.0, 1.0) * ((1u32 << bits) - 1) as f32).round() as u32;
            let a = q(local.x / 64.0, 12) | q(local.z / 64.0, 12) << 12 | (hash(h ^ 0x2121) & 15) << 24 | (flower as u32 | dry << 1) << 28;
            let c = q(local.y / 64.0, 16) | q(height / 2.0, 4) << 16 | (hash(h ^ 0x1111) & 15) << 20 | ((u / share * 256.0) as u32).min(255) << 24;
            out.push([a, c]);
        }
    }
    out.sort_unstable_by_key(|r| r[1] >> 24);
    Records { records: out, min: lo, max: hi }
}
