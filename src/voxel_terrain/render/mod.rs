//! Terrain rendering: the triplanar material and its textures.

pub mod terrain_material;
pub mod textures;
pub mod sea;
pub mod sky;
pub mod trees;
pub mod impostors;
pub mod cave;
pub mod torches;
pub mod climate;
pub mod daylight;
pub mod weather;
pub mod fireflies;

use bevy::prelude::{Camera3d, Component, With, Without};

/// The camera that traces the water at reduced resolution (`demo.rs`,
/// `water.wgsl`'s HIT pass): a second `Camera3d`, rendering the brick boxes
/// alone into an image the main view shades from.
#[derive(Component)]
pub struct WaterCamera;

/// The player's camera: every `Camera3d` but the [`WaterCamera`].
pub type MainCamera = (With<Camera3d>, Without<WaterCamera>);
