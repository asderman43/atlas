//! Everything drawn: terrain, foliage, lights.

pub mod draw;
pub mod foliage;
pub mod light;
pub mod relight;
pub mod terrain;

use bevy::prelude::{Camera3d, With};

/// The player's camera.
pub type MainCamera = With<Camera3d>;
