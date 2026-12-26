---
status: agreed
updated: 2026-12-26
---

# Far chunks: no culling from 1 to 5 km

The user, 2026-12-26: far chunks as in [ideas](ideas.md) b, only the visible ones; past 1 km something
precomputed instead of the culling; no seams between chunks of one level; a cheap copy saved to disk; see to 5 km.

## Now

- **Agreed 2026-12-26** ("Yes, build it"): `VIEW` may change, the disk is left out for now. The code that picks the levels isn't touched, and
  caves aren't cut out of the meshes.
- Built: task 1. Next: task 2, then pictures and timings.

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
2. [ ] **5 km** (implementer). `VIEW` 5000 and its comment, `FOG`'s end 4800 and every place that repeats 3200, and the climate map (`src/render/terrain/climate.rs`): 512 texels of 16 are 4096 to each side, less `REBAKE` 1500, so only 2600 are sure. `TEXEL` 32 gives 6692; the shader must follow.
   - Check: `cargo test -p atlas-world -p atlas-visibility -p atlas`; the coordinator's pictures.
3. [ ] **Measured** (coordinator): pictures, `pops`, a flight, frame time, memory, against the build before.
4. [ ] **Docs** (docs-writer): `culling.md`, `lod-streaming.md`, `rendering.md`, a decision page, `ideas.md`.

## What exists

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

1. **One fact a chunk, worked out once when it is built: has it open ground?** One wholly under the ground (`buried`) is never drawn. That is all that
   is precomputed.
2. **Each frame: is its box in front of the camera?** Bevy does this already for every mesh.
3. **Drawn if both.** What a hill hides is drawn too, and thrown away by depth. So are the caves inside a chunk.
4. **To the fan every far chunk is open air.** Its lines go through, meet nothing and ask for nothing. Every far chunk with open ground is built, in view first.
5. **Seams:** the rule stays. None between two chunks of one level; caps only at the changes, near 1, 2 and 4 km.
6. **5 km:** `VIEW` from 3400 to 5000 and the fog's end from 3200 to 4800. `VIEW` is one number in `lod.rs`; how levels are picked stays as it is.
   The near land gets a little clearer. Pictures for the user first.
7. **On disk, if wanted:** `data/cache/far/`, a file a chunk: packed ground, outlines, trees, and the fact of point 1. Its key is the seed and a hash of the
   source that decides the land and the mesh; another key, a bad checksum or no file means it is made again. Dug or felled chunks are
   never kept there. It sets aside "meshes on disk: no" ([chunk-records](chunk-records.md)) for far chunks.

## What the disk brings

Little: the whole ring is some 0.4 to 0.5 s of one thread's work (*estimated* from level 4), about 0.1 s on four. It is the last step.

## Order

1. Far chunks drawn by the two tests; the fan stopped at them.
2. `VIEW` and the fog. Pictures.
3. Measure; the memory files and a decision page.
4. The disk, if wanted.

## How it is checked

- **Tests:** a far chunk with open ground is always built and drawn; one under the ground never; no line meets or asks for a far one; digging into a
  far chunk makes the fact anew.
- **Pictures** from the ground, a hill and a peak against `--all-chunks` with the culling off: no holes.
- **`pops`** over a flight across 1 km; **`chunk_speed -- late`**: near chunks no later than now.
- **Frame time and mesh memory** at 1080p before and after. Target: no slower than now.

## Risks

- **More is built than now:** far chunks behind hills too. They must queue behind near ones in sight.
- **A cave mouth** that leads down into a chunk under the ground shows a hole at its back, 1 km away or more.
- **Pixels** drawn behind hills. Not measured.
