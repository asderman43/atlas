---
status: current
updated: 2027-01-01
code: [crates/world/src/terrain.rs, crates/world/src/edits.rs, src/terrain/window.rs, crates/world/src/lod.rs, src/play/tools.rs, src/play/cursor.rs]
---

# The moving window and edits

**Check a change with:** `cargo test -p atlas-world`, `cargo test -p atlas`.

Saving: `saves.md`. Coordinate and sample conventions: `voxel.md`.

## The window

- `Terrain` (`crates/world/src/terrain.rs`) is one dense grid of `WINDOW_CHUNKS` = 4×2×4 chunks (`crates/world/src/generator.rs`) at a world chunk origin (`Terrain::new_at`).
- Chunk buffers are `CHUNK = 34` samples a side, `VOXEL = 2` world units apart at level 0, laid out at a stride of `STRIDE = 30` cells, and own the cells based at `APRON..size-APRON`, with `APRON = 2` samples. World chunk `c` owns the world box from `c * 60 + 2` (`CHUNK_UNITS = 60`, `ORIGIN = 2`, both in units), not from `c * 60`.
- The window is 124 × 64 × 124 samples (`STRIDE` per chunk plus the aprons), about 1.9 MB.
- `lod::Window` (`crates/world/src/lod.rs`) says where the window is. `TerrainLod::window` and the `Terrain` resource are swapped together and must agree.
- The samples are shared copy-on-write (`Arc`): a clone is free until one copy is written.
- A move copies what the old window held, edits and all, and makes only the rest (`WorldGen::generate_moved`). The old one is shared with the task meanwhile, so the first edit during a move copies it on the main thread, once a move (about 1.9 MB; time it with `the_first_edit_of_a_move_timed`).

## Coordinates

There are two spaces, and a place that mixes them compiles. *World units:* every point, length and box outside a buffer. *Samples:* places in a buffer or in `Terrain`'s grid, and only those.

- **Window-local samples:** `Terrain::get`, `set`, `dims`, the sample boxes `brush` returns, `chunks_containing` takes and `EditStore::record` takes. `chunk_buffer` takes a window-local chunk.
- **World:** `Terrain::density_at`, `raycast`, `brush` and `brush_fits` take world points and lengths; `origin` is the world place of sample 0 (`origin_chunk` is a chunk number). `EditStore`, `NodeKey`, `TerrainLod::edited`, `NodeKey::level_zero_reading`, `PendingMove::edited`, `copy_box`.
- Between them: `Terrain::world_of`, `sample_of`, and `world_box` for a box.
- `EditStore::get` and `set` take world places on the lattice (multiples of `VOXEL`, `debug_assert`ed); it numbers its bricks by sample.
- `Window::local` turns a world `NodeKey` into a local chunk. `NodeKey::chunk(c)` uses `c` as the world index, so it is right only for a window at the world origin.

## Edits

- `EditStore` (`crates/world/src/edits.rs`) holds every sample edited this session, by world place, in 16³-sample `Arc` bricks (32 units a side). Under them it holds the loaded save's chunks (`saved`). `get` and `samples` see only this session's edits.
- A chunk is the generator, then the saved chunk, then this session's edits. The window is a cache of that.
- **Every sample change must reach both the store and the window** (where the window holds it):
  - Not `record`ed: lost when the window moves.
  - Only in the store: the window's chunks remesh from its own samples, so it doesn't show, and a save can write the old samples.
- `record` marks every sample in the box as edited, changed or not.
- All writes to the store go through `set`, which also keeps the changed set and edit stamps that saving relies on.

The player's edit (`src/play/tools.rs` `edit`) does all of these. A new way of editing must too:

1. `brush`, then `record` its sample box, then turn it into world with `world_box` for the steps below. The brush speed (`BRUSH_RATE`) is divided by `VOXEL`, so that the ground moves as fast whatever the samples' spacing.
2. Keep the far patch and the window in step (`copy_box`).
3. Add `NodeKey::level_zero_reading(min, max)` to `DirtyChunks` (level 0 remesh).
4. Call `TerrainLod::edited(min, max)` (coarse nodes).
5. If a window move is pending, push the box to `PendingMove::edited`.
6. Do nothing while a load is pending (`PendingMove::load`).

- **Beyond the window**, or where `brush_fits` fails at its edge, the edit goes to the far patch (`src/play/cursor.rs` `FarPatch`): a second small `Terrain`, built in the background, with the store applied when it lands. `brush` past a `Terrain`'s edge cuts the sphere off flat.
- `remesh_dirty_chunks` starts a new batch only when none is in flight.
- Felled trees and torches are not samples and are not in `EditStore`.

## Moving

- `follow_camera_with_window` (`src/terrain/window.rs`) picks a focus: the culling's eye (`Culling::eye_for`), with its height capped at 8 above the generated surface.
- `Window::follow` moves by whole chunks:
  - Sideways, when the focus is more than 90 units (`FOLLOW`) from the centre on x or z.
  - Up or down, between non-overlapping height bands (origin y a multiple of 2 chunks), when the focus is more than 16 (`BAND_MARGIN`) past its band. It never goes below band −1, which holds `DEEP_FLOOR`.
  - At once, without the margin, into the band that holds both the focus and the generated surface over it. This brings the ground back into the window when climbing out of a hole dug just under a band floor.
- One move at a time. `build_window` (generator, then a copy of the store) runs on the async pool. The old window keeps taking edits.
- At the swap, if `PendingMove::edited` is not empty, the whole live store is applied to the new window. A change that skipped step 5 is missing from it.
- The swap then calls `TerrainLod::set_window` and compresses the chunks left behind from the old window (`compress_left`, see `saves.md`).
- A load (F9, `src/persist.rs`) uses the same path with `load: true`. The store is replaced at once, but the window holds the old world until the swap. All terrain nodes then rebuild, and nothing is compressed from the old window.

## What proves it

- `crates/world/src/lod.rs`: where the window goes (`the_window_follows_the_focus_by_whole_chunks`, `the_window_changes_band_with_hysteresis`, `the_window_takes_the_surface_band_at_once`), and that it matches chunks built outside it (`a_moved_window_matches_its_chunks_built_outside`, `a_chunk_beside_the_window_sees_its_edits`).
- `crates/world/src/edits.rs` and `terrain.rs` tests: the store and the brush.
- `src/visibility/world_tests.rs`: edits remeshed in the app.
- No test runs `follow_camera_with_window` or the `edit` system. Check a change to the swap or to the edit steps in the game.
