//! Where trees grow (`docs/design/foliage.md`): a pure function of world position,
//! like the generator, so every LOD node, every rebuild and every reload
//! agrees without storing anything but the trees felled.
//!
//! One candidate per [`CELL`]-unit cell, jittered. A forest field decides
//! which stand, from climate and terrain, as real forests do: a slow
//! moisture field; thinning toward
//! the tree line and on steep or rocky ground; clearings cut by a second,
//! faster field. Its edge is a short ramp, so forests have edges rather
//! than fading out, and meadows keep a few lone trees.
//!
//! The ground is the node's own buffer (generator + edits), so a tree
//! stands on what is drawn: dig under it and it goes; a tree needs grass at
//! its root and the generator's surface there (no trees on cave floors or
//! on what you built). Coarse nodes keep a lattice subset of the
//! candidates, at most `(240/CELL)²` per node: the same trees as near,
//! fewer, drawn wider.

mod forest;
mod grass;
mod mushrooms;
mod rim;
mod tree;
pub use forest::{forest, place, stand, thinning, Stand};
pub use grass::{grass, Tuft, TUFT};
pub use mushrooms::{mushrooms, SHROOM};
pub use rim::reaching;
pub use tree::{Felled, Kind, Tree};

use bevy_math::prelude::*;

use super::noise::hash;
use atlas_voxel::{crossing_t, size::level_as_wide, Material, VoxelBuffer};

/// Candidate cell size, in world units.
pub const CELL: i32 = 6;

/// The coarsest level with grass and mushrooms, and whose trees can be felled: chunks up to 60 units
/// wide (level 0, by default), or the finest there are.
pub const NEAR: u8 = level_as_wide(0);

/// Whether a chunk of `level` has grass and mushrooms ([`NEAR`]).
pub const fn is_near(level: u8) -> bool {
    level < NEAR + 1
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / (1u32 << 24) as f32
}

fn cell_hash(cell: IVec2, seed: u32, salt: u32) -> u32 {
    hash((cell.x as u32).wrapping_mul(0x8da6_b343) ^ (cell.y as u32).wrapping_mul(0xd816_3841) ^ hash(seed ^ salt))
}

/// The ground of a buffer column (sample `x, z`): its top surface in
/// buffer units, and the material under it. `None` if the column is solid
/// at the buffer's top (the ground goes on above) or has no ground.
fn column_top(buffer: &VoxelBuffer, x: usize, z: usize) -> Option<(f32, Material)> {
    let n = buffer.size();
    if buffer.get(x, n - 1, z).is_solid() {
        return None;
    }
    for y in (0..n - 1).rev() {
        let s = buffer.get(x, y, z);
        if s.is_solid() {
            let above = buffer.get(x, y + 1, z).density();
            let t = crossing_t(s.density(), above);
            return Some((y as f32 + t, s.material()));
        }
    }
    None
}

#[cfg(test)]
mod tests;
