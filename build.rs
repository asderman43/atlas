//! Gives the game `ATLAS_FAR_SOURCES`: a hash of the sources that decide what a far chunk is
//! made of, by which those saved on disk are told apart (`src/terrain/stream/far.rs`).

use std::path::Path;

#[path = "crates/world/src/far/source_hash.rs"]
mod source_hash;

/// The crates that generate and mesh, the toolchain, the libraries' versions, and the two files of the game that say what
/// of it is made.
const SOURCES: [&str; 7] = ["crates/voxel", "crates/mesh", "crates/world", "rust-toolchain.toml", "Cargo.lock", "src/terrain/stream/make.rs", "src/terrain/stream/far.rs"];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    SOURCES.iter().for_each(|path| println!("cargo:rerun-if-changed={path}"));
    let root = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
    let hash = source_hash::hash(Path::new(&root), &SOURCES).expect("the sources can be read");
    println!("cargo:rustc-env=ATLAS_FAR_SOURCES={hash:016x}");
}
