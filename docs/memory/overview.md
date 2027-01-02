---
status: current
updated: 2027-01-02
code: [src/app.rs, src/terrain/stream.rs, src/terrain/stream/make.rs, crates/world/src/lib.rs]
---

# The game on one page

Start here when you don't know the code. It says what happens to a chunk and which file goes on
from there; it repeats no numbers that another memory file keeps.

**Check a change with:** the check of the memory file you end up in.

## The life of a chunk

| Step | What happens | Where | Read |
|---|---|---|---|
| 1. Wanted | The camera's place says which nodes at which level should be there | `crates/world/src/lod.rs` `select`, `balance` | `lod-streaming.md` |
| 2. Worth it | Near nodes no line of sight gets to are not built | `crates/visibility`, `src/visibility` | `culling.md` |
| 3. Queued | What is in view and missing goes first | `src/terrain/stream/order.rs` | `lod-streaming.md` |
| 4. Sampled | The generator fills a buffer from world position alone; edits are laid over it. Far ones may come from disk | `crates/world/src/generator.rs`, `edits.rs`, `src/terrain/stream/far.rs` | `generator.md`, `window-edits.md` |
| 5. Made | Solid bits, sky light, mesh, trees, outlines of the faces: a pure function, on a task | `src/terrain/stream/make.rs`, `crates/mesh` | `mesher.md`, `foliage.md` |
| 6. Put in place | On the frame's thread, a few milliseconds a frame at most | `src/terrain/stream.rs` `stream_terrain`, `install` | `lod-streaming.md` |
| 7. Drawn | Packed vertices, one texture array, our own shaders | `src/render`, `assets/shaders` | `rendering.md` |
| 8. Changed | Dig or build: recorded, then the chunks that read those samples are meshed again | `src/play/tools.rs`, `src/terrain/window.rs` | `window-edits.md` |
| 9. Kept | Visited and edited chunks go to the save | `src/persist.rs`, `crates/world/src/regions/` | `saves.md` |

## What holds it together

- **The ground is a function.** Any chunk can be thrown away and made again, on any thread, in any
  order. Only edits are state. Most of the design rests on this.
- **Three kinds of place for work:** the frame's thread (read, decide, hand out), the task pools
  (everything heavy), the graphics card (what is done for every vertex or pixel).
- **Dependencies point down only:** voxel, mesh, world, visibility, then the game (`structure.md`).
  The pure crates know nothing of Bevy, so they are tested in seconds.
- **Two spaces:** the window's samples and the world's units. Mixing them compiles (`window-edits.md`).

## What the game does not have

Water, sky dome, weather, a character, sound (`docs/decisions/`), and networking
(Stefan's notes say what to keep possible).
