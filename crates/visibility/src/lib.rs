//! What the camera can see of the terrain, without the engine
//! (`docs/culling.md`). Pure: the game's `src/visibility/` runs it each frame.
//!
//! - [`solids`]: lines of sight through the chunks' solid samples.
//! - [`seen`]: which chunks are in sight: those a line gets to the surface of.
//! - [`far`]: the horizon walk: which far chunks are there at all.

pub mod far;
pub mod meta;
pub mod seen;
pub mod solids;
