//! Everything drawn: terrain, foliage, sky and weather, lights.

pub mod foliage;
pub mod light;
pub mod scale;
pub mod sky;
pub mod terrain;

use bevy::prelude::{Camera3d, With};

/// The player's camera.
pub type MainCamera = With<Camera3d>;
