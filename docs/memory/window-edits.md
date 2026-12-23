---
status: current
updated: 2026-12-23
code: [crates/world/src/terrain.rs, crates/world/src/edits.rs, src/terrain/window.rs]
---

# The moving window and edits

**Check a change with:** `cargo test -p atlas-world`, `cargo test -p atlas`.

`Terrain` is window-local, everything else is world coordinates (`voxel.md`). Saving: `saves.md`.

- **Chunks.**
  - `world/terrain.rs` holds the window: one dense grid, `WINDOW_CHUNKS` = 4×2×4, at a world chunk origin (`Terrain::new_at`, `origin()`); its methods take window-local coordinates. Chunk buffers are `CHUNK = 64`, laid out at a stride of `STRIDE = 60`, and own the cells based at `APRON..size-APRON` with `APRON = 2`.
- **Edits and the moving window.** `world/edits.rs`: `EditStore`, every edited sample in world coordinates (16³ `Arc` bricks). The window is a cache (generator + store): any terrain change must be `record`ed or it is lost on a move. `Window::follow` moves it by whole chunks when the camera focus is >90 units from its centre, and between non-overlapping height bands (origin y a multiple of its 2 chunks) 16 units past its band, or at once into the band holding the generated surface over the focus (a hole dug just under a band floor kept the ground above outside the window), down to band −1 (holds `DEEP_FLOOR`). `terrain/window.rs` `follow_camera_with_window` builds the new window (`build_window`: generator + a copy of the edits) on the async pool, then swaps it in: edits made meanwhile are laid over it, `TerrainLod::set_window`.
