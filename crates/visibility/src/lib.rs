//! What the camera can see of the terrain, without the engine
//! (`docs/culling.md`, `docs/visibility.md`). Pure: the game's
//! `src/visibility/` runs it on its pool and applies the answers.
//!
//! Everything here reads a node's [`atlas_mesh::Masks`], made once per
//! build for the mesher and the culling alike.
//!
//! - [`regions`]: a node's open regions, by runs of open cells.
//! - [`occlusion`]: each node's open spaces and occluder boxes, the cave
//!   walk between spaces, and the horizon.
//! - [`occluder`]: occlusion by rock, from a depth cube round the eye.

pub mod occluder;
pub mod occlusion;
pub mod regions;
