//! Voxel samples: the field the terrain is made of, and the rules everyone
//! reading it shares.
//!
//! A [`Sample`] is a `u16`: density `0..=`[`S_MAX`] in the low byte, a
//! [`Material`] in the high byte. Density `<= ISO` is **empty**, `> ISO` is
//! **solid**. Writers should give the surface a ramp a few samples wide
//! (an SDF-like field), not a hard 0/255 step: the mesher reads sub-cell
//! position and normals from the slope.
//!
//! Where the ground is between samples is defined here, once
//! ([`crossing_t`]): the terrain mesher puts its vertices there, and anything
//! else that has to meet the drawn ground exactly must use it.

use bevy_math::Vec3;

pub mod buffer;
pub mod material;

pub use buffer::{Sample, VoxelBuffer};
pub use material::{Material, CHANNELS};

/// Per-material blend weights, one per [`Material::channel`].
pub type Weights = [f32; CHANNELS];

/// The largest density: fully solid.
pub const S_MAX: u8 = 255;

/// The isolevel: a sample is solid when its density is `> ISO`.
///
/// Crossings are interpolated to `ISO + 0.5` ([`CROSSING`]), halfway between
/// the highest empty value and the lowest solid one, so every crossing lands
/// strictly inside its edge.
pub const ISO: u8 = 127;

/// The density crossings are interpolated to. See [`ISO`].
pub const CROSSING: f32 = ISO as f32 + 0.5;

/// Density change per sample of a well-formed surface ramp: crossing to full
/// over two samples. Generators and edit brushes use this.
pub const RAMP: f32 = 64.0;

/// A signed distance (in samples, positive inside the solid) as a density.
pub fn density_from_distance(d: f32) -> u8 {
    (CROSSING + d * RAMP).round().clamp(0.0, S_MAX as f32) as u8
}

/// Samples a chunk buffer carries beyond the cells it owns, on each side:
/// one for the far corner of its last cell, one more for the central
/// differences there.
pub const APRON: usize = 2;

/// Samples per axis of a chunk's buffer, apron included.
pub const CHUNK: usize = 64;

/// World units between the samples of a level-0 chunk. Places in a buffer are in samples, all
/// others in world units.
pub const VOXEL: i32 = 1;

/// The sample stride between chunk buffers of `size` samples, so that their
/// owned cells tile space exactly.
pub const fn chunk_stride(size: usize) -> usize {
    size - 2 * APRON
}

/// Where the surface crosses an edge between densities `from` and `to`, as a
/// fraction of the way from `from`. Only meaningful when exactly one side is
/// solid; then it is strictly inside (0, 1).
///
/// Linear, to [`CROSSING`].
pub fn crossing_t(from: u8, to: u8) -> f32 {
    (CROSSING - from as f32) / (to as f32 - from as f32)
}

/// The density gradient at a sample: central differences inside the buffer,
/// one-sided on its faces.
pub fn sample_gradient(buffer: &VoxelBuffer, x: usize, y: usize, z: usize) -> Vec3 {
    let n = buffer.size();
    let d = |x: usize, y: usize, z: usize| buffer.get(x, y, z).density() as f32;
    let along = |c: usize, at: &dyn Fn(usize) -> f32| {
        let (lo, hi) = (c.saturating_sub(1), (c + 1).min(n - 1));
        (at(hi) - at(lo)) / (hi - lo).max(1) as f32
    };
    Vec3::new(along(x, &|i| d(i, y, z)), along(y, &|i| d(x, i, z)), along(z, &|i| d(x, y, i)))
}

