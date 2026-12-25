---
status: current
updated: 2026-12-25
code: [src/render, assets/shaders]
verified: 53ed47ccd644
---

# Rendering: vertices, textures, light

**Check a change with:** `cargo test -p atlas`; a fixed `ATLAS_VIEW` screenshot against one from before (`image_diff`).

Look: `docs/design/art-direction.md`. Trees: `foliage.md`. Frame rate: `docs/research/frame-pacing.md`.

- **Terrain vertices are packed** (`terrain_mesh`): position `Float32x3` at 0 (the depth/shadow prepasses use Bevy's own shader), `ATTRIBUTE_TERRAIN_NORMAL` `Snorm8x4` (xyz smooth normal, zero when flat; w = flat), `ATTRIBUTE_TERRAIN_WEIGHTS` and `ATTRIBUTE_TERRAIN_WEIGHTS2` `Unorm8x4` (channels 0–3, 4–7; `Weights` is `[f32; CHANNELS]`, 8, one per solid `Material`). In the fragment the second set rides in `world_tangent` (`VERTEX_TANGENTS` def; Bevy reads tangents only for normal maps). `terrain.wgsl` has its own vertex shader (`TerrainMaterial` specialises the main pass only) and takes flat normals from `dpdx`/`dpdy`: `n = normal + flat · face` is exactly the old per-copy normal. The mesher's `Surface` is unchanged (the tests read it).
- **Textures.** `render/terrain/textures.rs` puts a height map in each layer's alpha; `terrain.wgsl` height-blends materials, anti-tiles (ragged patches, each with its own variant of 4, orientation of 8 and whole-texel offset; layer = material × 4 + variant) and turns grass to dirt on slopes.
- **Lighting is off** (the user, 2026-12-24: the game gets a model of its own). Terrain, trees and cards are `unlit` materials, their textures' own colour in the fog; no sun, shadows, ambient, lantern or cave fog. Don't tune the old light. `render/light/mod.rs` `lit`: `ATLAS_EXP=lit` runs it, as the next point describes.
- **Light, with `ATLAS_EXP=lit`.** `terrain.wgsl` adds a hemisphere fill after PBR lighting (constant). Caves are dark (`docs/design/caves-and-mountains.md` §3 "As built"): `world/light.rs` `sky_light` per node buffer (BFS from sky, −1 per sample, `FULL` 15; outside the mesher), per vertex in the terrain normal's w (±1..127), scaling ambient (`diffuse_occlusion`) and the fill. `render/light/cave.rs`: the lantern (point light at the camera) and cave fog, both by `enclosure` (share of a 5×5 grid with a solid sample above it in the window, `under_rock`), eased.
- **Lit or not.** Far plane 12 000 (`app.rs` `FAR`). Ores are shader-only specks in rock by depth (coal, iron, gold, diamond; `docs/design/caves-and-mountains.md` "Ores"). Shader noise hashes integers (`ihash`), in every shader: `fract(sin(..))` shards at large coordinates (it broke terrain.wgsl's macro noise into squares).
- **No sky, day-night, weather, fireflies or animals** (`docs/decisions/2026-12-12-no-sky-or-weather.md`). With `ATLAS_EXP=lit` the sun is fixed at `app.rs` `SUN` and ambient is 900. Fog `FOG` (260–3200) and `ClearColor` its colour, so far terrain fades into the background; `cave::DayFog` is fixed (day). Saves still carry a time of day (v14), written as `persist::SAVED_TIME` and ignored on load.
