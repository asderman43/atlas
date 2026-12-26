//! What the camera can see of the terrain, without the engine (`docs/memory/culling.md`).
//! Pure: the game's `src/visibility/` runs it in the background.
//!
//! One question for caves, hills and mountains, at every level: does a line from the eye
//! get there? [`fan`] sends the lines; [`words`] is what each chunk keeps of its samples to
//! answer them, some 2.7 KB, and all that is kept of a chunk out of sight.
//!
//! - [`crests`]: a chunk's highest ground, to aim at.
//! - [`grid`]: the chunks of every level, found by place.
//! - [`objects`]: trees and what else stands or hangs, drawn by the chunks they touch.

pub mod crests;
pub mod fan;
pub mod grid;
pub mod objects;
pub mod words;

/// Owned cells a side of a chunk.
pub const CELLS: usize = atlas_world::terrain::STRIDE;

/// What a line does in a chunk.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pass {
    /// It meets some of the chunk's surface.
    pub meets: bool,
    /// It goes no further.
    pub stops: bool,
    /// It stopped where it came in: what stopped it is the chunk before's surface.
    pub at_once: bool,
    /// How far along it stopped, in cells, from where it came in.
    pub at: f32,
}
