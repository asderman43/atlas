---
status: current
updated: 2026-12-25
code: [src/play, src/dev, src/ui.rs]
verified: 3fa6afb0c900
---

# Camera, cursor and developer tools

**Check a change with:** `cargo test -p atlas`; a scripted run (`docs/guides/commands.md`).

Every `ATLAS_*` variable is read once in `src/dev/config.rs`; they are listed in `docs/guides/commands.md`. Recording and profiling: `docs/guides/perf-tooling.md`.

- **Camera.** `play/camera.rs`: a noclip camera (`NoclipCamera` yaw/pitch/speed), off in `ATLAS_VIEW` runs, so shots are the ones asked for, and in replay runs; `cursor_ray` aims at the screen centre while the mouse is locked. The window follows the camera itself, or the eye the culling is frozen at (F4, `Culling::eye_for`). There is no character, orbit camera or sound (`docs/decisions/2026-12-07-no-character-or-sound.md`).
- **Cursor.** `show_brush` draws a faint dome of the brush's size where E/R would act (window hits only, `Terrain::raycast`; red digging; hidden in screenshot runs). `play/cursor.rs` `cursor_hit`: the nearer of the window's raycast and `ground_hit` (height-field march outside the window box), refined in a cached `FarPatch` (2×2×2 chunks, generator + edits). Far edits are recorded in the store (window gets any overlap).
