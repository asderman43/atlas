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

/// Where the assets are. Bevy looks under `BEVY_ASSET_ROOT`, else
/// `CARGO_MANIFEST_DIR` (set by `cargo run`), else the binary's folder: a
/// binary started directly (`target/release/atlas`, a benchmark's copy)
/// would find no shaders and draw the terrain not at all. Then this
/// repository's `assets`, as built, is used.
pub fn asset_path() -> String {
    let set = |k: &str| std::env::var_os(k).is_some();
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("assets").is_dir())).unwrap_or(false);
    if set("BEVY_ASSET_ROOT") || set("CARGO_MANIFEST_DIR") || beside {
        "assets".into()
    } else {
        concat!(env!("CARGO_MANIFEST_DIR"), "/assets").into()
    }
}

/// The same folder as Bevy finds it, for files read without its asset server.
pub fn asset_dir() -> std::path::PathBuf {
    bevy::asset::io::file::FileAssetReader::get_base_path().join(asset_path())
}
