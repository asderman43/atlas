//! The world without the engine: generation, the editable window, edits,
//! LOD selection, culling, sky light, foliage placement and saves. Pure:
//! the game wraps it in systems.

pub mod edits;
pub mod foliage;
pub mod light;
pub mod generator;
pub mod lod;
pub mod noise;
pub mod occluder;
pub mod occlusion;
pub mod regions;
pub mod save;
pub mod terrain;
#[cfg(test)]
mod golden;
