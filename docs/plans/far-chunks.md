---
status: agreed
updated: 2026-12-31
---

# Far chunks: no culling from 1 to 5 km

The user, 2026-12-26: far chunks as in [ideas](ideas.md) b, only the visible ones; past 1 km something
precomputed instead of the culling; no seams between chunks of one level; a cheap copy saved to disk; see to 5 km.

## Now

- **Agreed 2026-12-26** ("Yes, build it"): `VIEW` may change, the disk was left out at first. The code that picks the levels isn't touched, and
  caves aren't cut out of the meshes.
- **All five tasks done.** The disk copy came last (the user, 2026-12-26: "generated once then its saved").
  It doesn't make a start sooner: near chunks take the time.
- Since then the view distance is a setting, 8 km by default ([decision](../decisions/2026-12-26-far-chunks.md)).
- 2026-12-31: a level more (7, from 7.7 km) and a view to 24 km, the default still 8. Not flown fast at 16 km or more.
- The edge at the horizon stays ([rendering](../memory/rendering.md)): asked, the user didn't mind.

## Tasks

1. [x] **Far chunks without the fan** (implementer). Nothing in `crates/`.
   - `src/visibility/far.rs`: `is_far(key)`, level 4 and up, with the why, and what follows from it.
   - `Sight` (`sight.rs`): to the fan every far chunk is **open air**, from the pass its key first is in `chunks` until it leaves them: `turn` sends
     `Learned(key, Air)` and `Forget` for those that came and went. `learned` and `forget` keep `known`, `air` and `rock` true for a far chunk
     as now, but send the fan nothing. Air, not left out: a line that finds no chunk ends there, and would lose near chunks behind.
   - `rank`: a far chunk in view is 1, whether another level is drawn there or not (behind near ones in sight, level with near ones that show another level); out of view as now.
   - `cull_terrain`: a far chunk is never hidden.
   - `TerrainLod::out_of_sight`: a wanted far chunk is out of sight only if it is wholly under the ground and has no edits: its top (`key.max().y`) at least 4 under
     `bounds.lowest_ground(key)`. If that isn't known yet, it is built. All other far ones are never out of sight.
   - Tests, in the app (`src/visibility/world_tests`): at rest every wanted far chunk with a surface that isn't under the ground is there and not
     hidden; one under the ground is not there; digging down into one makes it be built. And in `sight.rs`: the rank; the fan never asks for a far chunk nor meets one.
   - Check: `cargo test --release --lib visibility`, `cargo test -p atlas`.
   - **Departed from, the same day:** the under-the-ground rule in `out_of_sight`, and its tests, were dropped. It left holes.
2. [x] **5 km** (implementer). `VIEW` 5000 and its comment, `FOG`'s end 4800 and every place that repeats 3200, and the climate map (`src/render/terrain/climate.rs`): 512 texels of 16 are 4096 to each side, less `REBAKE` 1500, so only 2600 are sure. `TEXEL` 32 gives 6692; the shader must follow.
   - Check: `cargo test -p atlas-world -p atlas-visibility -p atlas`; the coordinator's pictures.
3. [x] **Measured** (coordinator): pictures, `pops`, a flight, frame time, memory, against the build before.
4. [x] **Docs** (docs-writer): `culling.md`, `lod-streaming.md`, `rendering.md`, a decision page, `ideas.md`.

5. [x] **Far chunks on disk** (implementer). A far chunk is generated once: samples, flying edges, shown, all else dropped, the finished mesh saved. From then
   on it is read back, and nothing is generated.
   - **What a file holds** (`crates/world/src/far/`, pure, tested there): all air, all rock, or a surface: the ground (`Packed`), the six outlines (`Outline`), and the
     trees as `place` gives them with nothing felled. No samples, no `Words`: the fan never asks for a far chunk's.
   - **Where:** `data/cache/far/<key>/<level>/<x>.<y>.<z>.bin`, zlib at its fastest, a checksum over the content. Written beside and renamed, as `array.rs` does. A
     missing, short, damaged or foreign file means the chunk is made again and written over; never a panic, whatever the bytes.
   - **The key:** the seed, a format version, and a hash made by a `build.rs` of the sources that decide the result (`crates/voxel`, `crates/mesh`,
     `crates/world`, line ends evened out) `rust-toolchain.toml` and `Cargo.lock`. Folders of other keys are deleted in the background at the start: only folders in `cache/far/`
     named as a key is.
   - **Only untouched land:** a chunk with edits in reach is neither read nor written. Trees are saved unfelled and the felled ones left out after reading.
   - **Not on a frame:** read in the chunk's own build task; written in a task of its own after the chunk is handed over, so that showing it doesn't wait.
   - **Limit:** 2 GB. Past it nothing more is written, with one line in the log. A failed write is one warning, not one a chunk.
   - Off in tests unless one asks for it, and with `--experiment nofarcache`.
   - Tests: read back equals made, for chunks with and without surface; every cut-off length and a flipped byte anywhere is refused; an edited chunk leaves no file and reads none;
     a felled tree stays felled from the cache; the hash changes with a source file.
   - Check: `cargo test --workspace`; the coordinator times a first against a second start.

## What there was before

- `select` gives level 4 from about 1 km, 5 from 2 km, 6 from 4 km, up to `VIEW` (3400). Fog ends at 3200.
- The fan's lines decide what is built and drawn at every distance.
- Two chunks of one level already meet without a cap; caps are made only where the level changes, or where samples differ after digging.
- A build already works out whether a chunk lies wholly under the ground (`Built::buried`).

## Measured

A throwaway program over the real generator, untouched land, 2026-12-26: start, hills, mountain, peak, desert. Levels by plain
distance, close to what `select` gives, 1 to 5 km, caves included:

| whole ring | |
|---|---|
| meshes | 54 to 76 |
| triangles | 0.95 to 1.5 M |
| making one chunk (level 4) | about 6.5 ms |

About a quarter to a third of that is in front of the camera: 0.3 to 0.5 M triangles (*estimated*).

**Precomputed tables of what is visible from where:** what any eye in a 240-unit cell could see by the height of the land, level 4 only. On low ground
14 to 15 of the 25 columns in front of the camera; in mountains, or from 150 up, nearly all. A few cheap draws saved, for a
table a cell, made anew after digging. **Not worth it.**

Not measured: the graphics card's time, and dug land.

## The design: what is visible past 1 km

"Far" is level 4 and coarser. `select` never gives those nearer than 960 units.

1. **Nothing is precomputed.** The plan first had one fact a chunk, "wholly under the ground, never drawn". It was built and dropped:
   ravines and cave mouths run down into most of those chunks ([decision](../decisions/2026-12-26-far-chunks.md)).
2. **Every far chunk is built and none hidden.** Bevy leaves out what is outside the camera, depth what a hill hides.
3. **To the fan every far chunk is open air.** Its lines go through, meet nothing and ask for nothing. In view it is built after the near ones in sight.
4. **Seams:** the rule stays. None between two chunks of one level; caps only at the changes, near 1, 2 and 4 km.
5. **5 km:** `VIEW` 5000, the fog's end 4800, the climate map's texel 32. How levels are picked stays as it is.
6. **On disk:** task 5. It sets aside "meshes on disk: no, of no chunk" ([chunk-records](chunk-records.md)), for far chunks only.

## How it is checked

- **Tests:** every far chunk with a surface is there and drawn, those under the ground and after a change too; no line meets or asks for a far one.
- **Pictures, a flight, frame time, memory** against the build before: numbers in the [decision](../decisions/2026-12-26-far-chunks.md).
  The graphics card is roughly 0.3 to 0.6 ms slower, so the target "no slower" isn't met.

## Risks

- **More is built than before:** far chunks behind hills and under the ground too, and more mesh memory.
- **Pixels** drawn behind hills cost the graphics card time.
