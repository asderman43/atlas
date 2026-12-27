//! The glowing mushroom clusters on cave floors, near the camera.

use bevy_math::prelude::*;

use super::{cell_hash, smoothstep, unit, Tuft, CELL, NEAR};
use crate::{
    generator::WorldGen,
    lod::NodeKey,
    noise::{hash, perlin2},
};
use atlas_voxel::{crossing_t, size::VOXEL, Material, VoxelBuffer};

/// Glowing mushroom spacing, in world units.
pub const SHROOM: f32 = 2.5;

/// The glowing mushroom clusters of near node `key` (up to level [`NEAR`]) (buffer `buffer`):
/// in patches on cave floors, that is ground with rock over it (in the
/// buffer's column, or the generated surface well above a node whose top
/// a cave crosses). Near the camera only, like the grass.
pub fn mushrooms(gen: &WorldGen, key: NodeKey, buffer: &VoxelBuffer) -> Vec<Tuft> {
    if key.level > NEAR {
        return Vec::new();
    }
    let (min, max) = (key.low(), key.high());
    let (origin, step) = (key.place(), key.spacing());
    let n = buffer.size();
    let seed = gen.seed;
    // The generated surface per 6-unit block.
    let mut ground: bevy_platform::collections::HashMap<IVec2, f32> = Default::default();
    let mut found = Vec::new();
    let (c0, c1) = ((min.xz() / SHROOM).floor().as_ivec2(), (max.xz() / SHROOM).ceil().as_ivec2());
    for cz in c0.y..c1.y {
        for cx in c0.x..c1.x {
            let cell = IVec2::new(cx, cz);
            let h = cell_hash(cell, seed, 0x5a7e);
            let p = (cell.as_vec2() + Vec2::new(unit(h), unit(hash(h ^ 0x77))) * 0.9 + 0.05) * SHROOM;
            if p.x < min.x || p.x >= max.x || p.y < min.z || p.y >= max.z {
                continue;
            }
            // In patches: most of a cave has none.
            let patch = smoothstep(0.15, 0.45, perlin2(p.x / 19.0, p.y / 19.0, seed + 433));
            if unit(hash(h ^ 0x3131)) > gen.params().plants.mushrooms * patch {
                continue;
            }
            let l = (p - origin.xz()) / step;
            let (i, k) = (l.x.floor() as usize, l.y.floor() as usize);
            if i + 1 >= n || k + 1 >= n {
                continue;
            }
            let block = (p / CELL as f32).floor().as_ivec2();
            let surface = *ground.entry(block).or_insert_with(|| {
                let c = (block.as_vec2() + 0.5) * CELL as f32;
                gen.shape(c.x, c.y).height
            });
            let buried = origin.y + (n - 1) as f32 * step < surface - 6.0;
            // Floors down the column: solid under empty, at the cell and
            // its +x and +z neighbours alike (flat enough to stand on).
            let floor = |x: usize, y: usize, z: usize| buffer.get(x, y, z).is_solid() && !buffer.get(x, y + 1, z).is_solid();
            let mut covered = buried || buffer.get(i, n - 1, k).is_solid();
            let mut picked = None;
            for y in (1..n - 1).rev() {
                let s = buffer.get(i, y, k);
                if floor(i, y, k) && covered && floor(i + 1, y, k) && floor(i, y, k + 1) {
                    picked = Some((y, s));
                    // The deepest floor in reach of the hash's choice.
                    if unit(hash(h ^ (y as u32 * 0x9e37))) < 0.6 {
                        break;
                    }
                }
                if s.is_solid() {
                    covered = true;
                }
            }
            let Some((y, s)) = picked else { continue };
            if matches!(s.material(), Material::Grass | Material::Snow | Material::Sand) {
                continue;
            }
            let t = crossing_t(s.density(), buffer.get(i, y + 1, k).density());
            let root = Vec3::new(p.x, origin.y + y as f32 * step + t * step, p.y);
            // The block's middle can lie well over a chunk that is in the open here, on a cliff.
            let roofed = (y + 2..n).any(|y| buffer.get(i, y, k).is_solid());
            if !roofed && root.y >= gen.shape(p.x, p.y).height - VOXEL.min(1.0) {
                continue;
            }
            if root.y < min.y || root.y >= max.y {
                continue;
            }
            found.push(Tuft {
                root,
                height: 0.3 + 0.35 * unit(hash(h ^ 0x4141)),
                yaw: unit(hash(h ^ 0x2121)) * std::f32::consts::TAU,
                tint: unit(hash(h ^ 0x1111)) * 2.0 - 1.0,
                flower: None,
                dry: 0.0,
                // Mostly teal; violet and amber in their own patches.
                glow: Some(match perlin2(p.x / 61.0, p.y / 61.0, seed + 437) {
                    v if v > 0.3 => 1,
                    v if v < -0.35 => 2,
                    _ => 0,
                }),
            });
        }
    }
    found
}
