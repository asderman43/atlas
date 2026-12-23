---
status: current
updated: 2026-12-23
code: [src/play, src/dev, src/ui.rs]
---

# Camera, cursor and developer tools

**Check a change with:** `cargo test -p atlas`; a scripted run (`docs/guides/commands.md`).

Every `ATLAS_*` variable is read once in `src/dev/config.rs`; they are listed in `docs/guides/commands.md`. Recording and profiling: `docs/perf-tooling.md`.

- **Camera.** `play/camera.rs`: a noclip camera (`NoclipCamera` yaw/pitch/speed), off in `ATLAS_VIEW` runs so shots are the ones asked for; `cursor_ray` aims at the screen centre while the mouse is locked. The window follows the camera itself. The character (`player.rs`, `world/collide.rs`), the orbit camera and the procedural sound (`sound.rs`) were removed 2026-12-07 at the user's request ("we gonna experiment later"); they and their design notes (`docs/character.md`, `docs/sound.md`) are in git before commit c32a1c3.
- **Cursor.** `show_brush` draws a faint dome of the brush's size where E/R would act (window hits only, `Terrain::raycast`; red digging; hidden in screenshot runs). `play/cursor.rs` `cursor_hit`: the nearer of the window's raycast and `ground_hit` (height-field march outside the window box), refined in a cached `FarPatch` (2×2×2 chunks, generator + edits). Far edits are recorded in the store (window gets any overlap).
