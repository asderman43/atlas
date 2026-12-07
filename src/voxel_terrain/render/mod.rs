//! Terrain rendering: the triplanar material and its textures.

pub mod terrain_material;
pub mod textures;
pub mod sky;
pub mod trees;
pub mod impostors;
pub mod cave;
pub mod torches;
pub mod climate;
pub mod daylight;
pub mod weather;
pub mod fireflies;

use bevy::prelude::{Camera3d, With};

/// The player's camera.
pub type MainCamera = With<Camera3d>;
