//! What the camera can see of the terrain, without the engine
//! (`docs/culling.md`, `docs/visibility.md`). Pure: the game's
//! `src/visibility/` runs it on its pool and applies the answers.
//!
//! - [`occlusion`]: each node's open spaces and occluder boxes, the cave
//!   walk between spaces, and the horizon.
//! - [`occluder`]: occlusion by rock, from a depth cube round the eye.

pub mod occluder;
pub mod occlusion;
