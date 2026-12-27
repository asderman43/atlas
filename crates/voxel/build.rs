//! Makes the constants of `assets/world/chunks.yaml` (`src/size.rs`). Constants, because the
//! mesher and the culling are several times quicker for a size known when they are compiled.
//!
//! `ATLAS_CHUNKS=FILE` builds with another file, for tests of other sizes.

use std::path::PathBuf;

fn main() {
    let game = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo")).join("../../assets/world/chunks.yaml");
    let file = std::env::var("ATLAS_CHUNKS").map_or(game, PathBuf::from);
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=ATLAS_CHUNKS");
    println!("cargo:rerun-if-changed={}", file.display());
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let sizes = sizes(&text).unwrap_or_else(|e| panic!("\n\n{}: {e}\n\n", file.display()));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo")).join("sizes.rs");
    std::fs::write(out, sizes).expect("the build folder can be written");
}

/// The constants' code, or what is wrong. One `name: value` a line, a comment after ` #`.
fn sizes(text: &str) -> Result<String, String> {
    let (mut chunk, mut voxel, mut levels) = (64u32, 1.0f32, 7u32);
    let mut said = Vec::new();
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.split(" #").next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('#') || line == "---" {
            continue;
        }
        let at = format!("line {}", i + 1);
        let (name, value) = line.split_once(':').map(|(n, v)| (n.trim(), v.trim())).ok_or(format!("{at}: expected name: value"))?;
        if said.contains(&name) {
            return Err(format!("{at}: {name} is there twice"));
        }
        said.push(name);
        let wrong = |expected: &str| format!("{at}: {name}: \"{value}\" won't do: expected {expected}");
        match name {
            "chunk_size" => chunk = value.parse().ok().filter(|v| [32, 64].contains(v)).ok_or(wrong("32 or 64"))?,
            "voxel_size" => voxel = value.parse().ok().filter(|v| [0.25, 0.5, 1.0, 2.0].contains(v)).ok_or(wrong("0.25, 0.5, 1 or 2"))?,
            "levels" => levels = value.parse().ok().filter(|v| (4..=8).contains(v)).ok_or(wrong("a whole number from 4 to 8"))?,
            _ => return Err(format!("{at}: unknown value {name}; there are chunk_size, voxel_size and levels")),
        }
    }
    // The largest chunks hold the land's whole height, and few enough of them the view.
    let widest = |levels: u32| (chunk - 4) as f32 * voxel * (1 << (levels - 1)) as f32;
    if widest(levels) < 800.0 {
        let enough = (levels..=8).find(|l| widest(*l) >= 800.0).expect("8 are enough for every size");
        return Err(format!("levels: {levels} are too few for chunks of {chunk} with voxels of {voxel}: at least {enough}"));
    }
    Ok(format!("pub const CHUNK: usize = {chunk};\npub const VOXEL: f32 = {voxel:?};\npub const LEVELS: u8 = {levels};\n"))
}
