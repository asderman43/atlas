//! The world without the engine: generation, the editable window, edits,
//! LOD selection, sky light, foliage placement and saves. Pure: the game
//! wraps it in systems. (What can be seen is `atlas-visibility`.)

pub mod edits;
pub mod far;
pub mod foliage;
pub mod light;
pub mod generator;
mod lanes;
pub mod lod;
pub mod nest;
pub mod noise;
pub mod regions;
pub mod save;
pub mod terrain;
#[cfg(test)]
mod golden;
