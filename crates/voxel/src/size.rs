//! How the world is cut up: `assets/world/chunks.yaml`, read when this is compiled (`build.rs`).
//!
//! - [`CHUNK`]: samples a side of a chunk's buffer, 32 or 64.
//! - [`VOXEL`]: world units from one sample to the next; a power of two, so that places on the
//!   lattice are exact.
//! - [`LEVELS`]: levels of detail, `0..LEVELS`.

include!(concat!(env!("OUT_DIR"), "/sizes.rs"));

/// Samples to a world unit.
pub const PER_UNIT: f32 = 1.0 / VOXEL;

/// Whether samples lie as they did before these were settings: saves say so by saying nothing, and
/// tests that name places sample by sample ask it.
pub const AS_EVER: bool = CHUNK == 64 && VOXEL == 1.0;

/// So many samples, in world units: also where a sample is, from the number it has along an axis.
#[inline(always)]
pub const fn units(samples: i32) -> f32 {
    samples as f32 * VOXEL
}

/// The level whose chunks are about as wide, in world units, as those of `level` are with chunks
/// of 64 and voxels of 1: what is bound to a distance and not to a number of samples goes by it.
pub const fn level_as_wide(level: u8) -> u8 {
    let mut out = level as i32 + if CHUNK == 32 { 1 } else { 0 };
    let mut voxel = VOXEL;
    while voxel < 1.0 {
        (voxel, out) = (voxel * 2.0, out + 1);
    }
    while voxel > 1.0 {
        (voxel, out) = (voxel * 0.5, out - 1);
    }
    if out < 0 { 0 } else { out as u8 }
}
