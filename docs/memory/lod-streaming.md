---
status: current
updated: 2026-12-23
code: [crates/world/src/lod.rs, crates/mesh/src/transition.rs, src/terrain/stream.rs]
---

# LOD, streaming and seams

**Check a change with:** `cargo test -p atlas-world`, `cargo test -p atlas`; pops with the `pops` example.

Reasoning: `docs/world-and-lod.md`, `docs/research/lod-seams.md`. What is built or hidden for being out of sight: `culling.md`.

## Nodes and seams

- **LOD** (`world/lod.rs`, pure, tested; `terrain/stream.rs`, ECS).
  - `NodeKey { level, index }`: a 64³ buffer at step `2^L`, owned cells starting at `index·60·2^L + APRON`, so children tile parents and level 0 is the window layout.
  - `select` splits by distance (`SPLIT`, `MERGE` hysteresis) and always splits nodes touching the window to level 0; `balance` then splits leaves until face neighbours are at most one level apart (`leaves_sharing_a_face_are_at_most_a_level_apart`). Roots are two rows (y index 0 and −1); `below_ground` (owned top ≤ `GROUND_FLOOR`) skips solid nodes unbuilt. `swap` retires old nodes only once all overlapping wanted nodes are built, and shows new ones only once no old overlapping node remains. Finished builds are installed up to `INSTALL_BUDGET` (3 ms) a frame; the rest wait, still holding their `IN_FLIGHT` slots.
  - Buffers: window chunks copy the dense grid; other level-0 nodes generate and lay the `EditStore`'s bricks over themselves (`edits::Overlay`), so edits show across the window edge and stay after it leaves; coarser nodes lay the edits on their lattice over, ramps rescaled to their step (`lay_over_step`). `BoundsCache` knows empty sky without generating it again.
  - Seams between levels: transition patches (`mesh/transition.rs`), one per face, built by the finer node (each a part of its own, `Part::seam`), shown only while the node across that face is drawn a level coarser (`TerrainLod::patched`, `update_seams`; hidden `OVERLAP_FRAMES` late). Nodes of one level meet exactly. While nodes load, two further apart can be drawn side by side for a moment, with an open seam. Every build makes patches for all faces, but an edit's remesh in the window only for the window's border faces (quicker; `Resident::faces`, `lacks_patches`). Their `Visibility` is theirs: the culling sets it only on parts with a space. `lod::tests::patches_close_the_seams_between_levels` ray-casts a real seam. There are no skirts (removed 2026-12-22 at the user's request: from cave ceilings they stood out of the ground); Lengyel's transition cells (`mesh/transvoxel/`) are to replace the patches. Edits remesh `NodeKey::level_zero_reading(min, max)` and mark coarse nodes stale (`TerrainLod::edited`); a build in flight that may have copied the samples before is put in place, then built again (`outdated`).

## Memory

- **Memory.** Terrain meshes are GPU-only (`render::terrain::material::terrain_mesh`: `RENDER_WORLD`, 24-byte packed vertices, flat-shaded copies welded, 16-bit indices where they fit; the entity gets its `Aabb` at spawn, since Bevy can't compute one later). Grass is built for every level-0 node, in its trees' mesh. A window move rebuilds only chunks lacking patches they now need (edited in the old window; those it left first: `TerrainLod::urgent`). Start-up installs nodes as they land (`TerrainLod::start_all`), so meshes never pile up in RAM. Run experiments in a cage (`systemd-run --user --scope -p MemoryMax=3G -p MemorySwapMax=0 ...`): an OOM once took the machine down.

## Replacing what is drawn

- **Replacing drawn entities:** a newly spawned or newly shown entity is drawn by Bevy only from the next frame. Replaced terrain stays drawn `OVERLAP_FRAMES` (3) beside its replacement (`TerrainLod::doomed`), or chunks blink out for a frame when moving fast. The culling's sight walk answers for an eye box swept along the camera's way (`EyeMotion::ahead`: thin, so the ground under level flight doesn't switch it off; shortened to what is open space ahead, `REACHES`) and falls back to the cave walk's answer once the eye leaves it (to nothing hidden if rock had shortened it, or the eye left its leaf).
- **Replacing a mesh:** insert the new mesh's `Aabb` with it (the stream spawns a rebuilt node's parts afresh, each with its box). Bevy only computes an `Aabb` for entities without one, so a swapped `Mesh3d` keeps the old box and gets frustum-culled wrongly.
