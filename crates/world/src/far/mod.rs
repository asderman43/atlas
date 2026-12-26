//! Far chunks on disk: what is kept of one ([`FarChunk`]), as bytes (`codec`), and the folder of
//! files (`cache`). A far chunk is generated once; from then on it is read back. Which chunks are
//! far, and how one is made, is the game's to say (`src/terrain/stream/far.rs`).
//!
//! Only land nobody has changed is kept: the key of the folder is the seed and the sources that
//! make a chunk (`source_hash`, run by the game's `build.rs`), and edits are not in it.

mod cache;
mod codec;
#[cfg(test)]
mod source_hash;
#[cfg(test)]
mod tests;

pub use cache::FarCache;

use atlas_mesh::{caps::Outline, Packed};

use crate::foliage::Tree;

/// What is kept of a far chunk: no samples.
#[derive(Clone, Debug, PartialEq)]
pub enum FarChunk {
    /// No surface: all air.
    Air,
    /// No surface: all rock.
    Rock,
    Surface(Box<FarSurface>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct FarSurface {
    pub ground: Packed,
    /// Its six faces' (`caps`), in order.
    pub outlines: [Option<Outline>; 6],
    /// Its trees with nothing felled: the felled ones are left out after reading.
    pub trees: Vec<Tree>,
}
