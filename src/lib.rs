//! Atlas: the game. A generated voxel world streamed round a noclip
//! camera at LOD, editable where the camera is, drawn with Bevy.
//!
//! The engine-free parts are crates of their own (`crates/`):
//! `atlas_voxel` (samples), `atlas_mesh` (the mesher), `atlas_world`
//! (generator, window, LOD, saves), `atlas_visibility` (what can be seen).
//! This crate puts them on screen and in the player's hands.

pub mod app;
pub mod dev;
pub mod loading;
pub mod persist;
pub mod play;
pub mod render;
pub mod settings;
pub mod terrain;
pub mod ui;
pub mod visibility;
