//! Trees and bushes near and in the middle distance: an entity a tree on a shared model mesh,
//! all with one material, so each shape is stored once and drawn with few orders. Far trees are
//! cards (`impostors.rs`).
//!
//! - [`library`]: the models, as plain data.
//! - [`textures`]: their pictures as one array.
//! - [`material`]: the meshes and the material, made at start-up.
//! - [`instances`]: a group's trees as a component, and the entities that grow from it.

pub mod instances;
pub mod library;
pub mod material;
pub mod textures;

pub use instances::{Instance, TreeInstances};
pub use material::{ModelMaterial, ModelsPlugin};
