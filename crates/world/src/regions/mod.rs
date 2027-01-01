//! Chunks saved whole, as Minecraft does: every chunk the window has held
//! (and every chunk edited from afar) is written with all its samples, so
//! the world you explored stays as it was even if the generator changes.
//!
//! A chunk is a level-0 node's owned box: `STRIDE`³ samples, [`VOXEL`](crate::terrain::VOXEL)
//! world units apart, from `index · CHUNK_UNITS + ORIGIN`. Stored as two planes (the
//! densities, then the materials, which repeat far more than interleaved
//! samples do), and for a chunk holding edits a third, which samples are
//! edits (0/1), zlib-compressed. Chunks are grouped in **region files** of
//! [`REGION`]×[`REGION`] chunk columns, every height:
//!
//! ```text
//! <save>.regions/r.<rx>.<rz>.bvr:
//! "BVRG" version:u32 count:u32 (x:i32 y:i32 z:i32 offset:u64 length:u32 flags:u32)* blobs
//! ```
//!
//! `flags` bit 0: the chunk holds edits (version 1 had no flags). Versions
//! 1 and 2 hold chunks of twice the resolution: they are read, made into
//! today's on loading (`before.rs`), and never written into. A region
//! file is rewritten whole (a temporary file renamed over it), keeping the
//! blobs of the chunks not written again.
//!
//! Loading reads the blobs into a [`ChunkStore`], compressed, and nothing
//! more: a saved chunk is decoded when something is built from it, and
//! then it is used as saved, in place of the generator (window, level-0
//! chunks, the cursor's patch). Coarse LOD blocks lay only the edited
//! samples over the generator, on their lattice, as they do this session's
//! edits: a saved sample's density ramp ends a unit from the surface, so
//! at a coarse step the whole chunk would put the surface mid-cell (and the
//! rest is the generator's own, unless it changed since, when far views
//! show the new generator there until they come near). A save writes a chunk without
//! new edits back as the blob it was loaded as.

use std::{
    path::PathBuf,
};

use bevy_math::prelude::*;

use super::{
    terrain::STRIDE,
};

mod before;
mod codec;
mod files;
mod jobs;
mod saves;
mod store;
pub(crate) use before::upgrade;
pub use codec::{decode, decode_edited, encode, encode_edited, Blob};
pub use files::{rename_new, SavedChunk};
pub use jobs::{chunk_samples, encode_jobs, owned_of, ChunkJob, ChunkSource};
pub use saves::{ChunkSaves, READY_BYTES};
pub use store::{ChunkStore, Decoded};

const MAGIC: &[u8; 4] = b"BVRG";
const VERSION: u32 = 3;

/// Chunk columns per region side.
pub const REGION: i32 = 32;

/// Samples in a chunk.
const VOLUME: usize = STRIDE * STRIDE * STRIDE;

/// The chunk owning world place `p`.
pub fn chunk_of(p: IVec3) -> IVec3 {
    super::lod::NodeKey::holding(p, 0).index
}

/// A save's region files.
pub struct Regions {
    pub dir: PathBuf,
}

impl Regions {
    /// The region files' version, as written.
    pub const VERSION: u32 = VERSION;
}

#[cfg(test)]
mod tests;
