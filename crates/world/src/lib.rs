//! The world without the engine: generation, the editable window, edits,
//! LOD selection, sky light, the land's shadow, foliage placement and saves. Pure: the game
//! wraps it in systems. (What can be seen is `atlas-visibility`.)

pub mod around;
pub mod edits;
pub mod far;
pub mod foliage;
pub mod land;
pub mod light;
pub mod generator;
mod lanes;
pub mod lod;
pub mod noise;
pub mod regions;
pub mod save;
pub mod sun;
pub mod terrain;
#[cfg(test)]
mod golden;
