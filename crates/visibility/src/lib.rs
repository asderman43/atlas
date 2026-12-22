//! What the camera can see of the terrain, without the engine
//! (`docs/culling.md`, `docs/visibility.md`). Pure: the game's
//! `src/visibility/` runs it on its pool and applies the answers.
//!
//! Everything here reads a node's [`atlas_mesh::Masks`], made once per
//! build for the mesher and the culling alike.
//!
//! - [`regions`]: a node's open regions, by runs of open cells.
//! - [`pieces`]: parts of a node; the game only asks which buried nodes to
//!   build ([`pieces::stand_in_faces`]).
//! - [`occlusion`]: each node's open spaces and roofs, and the cave walk
//!   between spaces (the reference).
//! - [`packed`]: the walk's spaces in 16 or 32 bytes, on flat arrays.
//! - [`graph`]: which spaces meet, worked out once: the walk as a graph.
//! - [`octants`]: per octant which faces a straight line can join, and
//!   the walk that follows them.
//! - [`zones`]: per node its zones' full faces, and the zone walk.
//! - [`shadows`]: the full faces as walls, in a small map round the eye.
//! - [`sight`]: the graph walk carrying the directions a line of sight can
//!   still take, narrowed at each link's portal.
//! - [`inside`]: which faces a straight line can leave a node by.

pub mod graph;
pub mod inside;
pub mod occlusion;
pub mod octants;
pub mod packed;
pub mod pieces;
pub mod regions;
pub mod shadows;
pub mod sight;
pub mod zones;
