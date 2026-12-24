---
status: in rework
updated: 2026-12-24
code: [crates/visibility, src/visibility, examples/isosurface_bench/culling]
---

# Culling: what is out of sight

**Check a change with:** `cargo test -p atlas-visibility`; `cargo test --release --lib sight_tests -- --ignored` (the game's loop, half a minute); `cargo run --release --example isosurface_bench -- culling` (the scenes); a picture against one with everything built (below).

> Three ways are in the tree while the user chooses: the **baseline** (no flag), and the
> fan of lines with **words** or **tiers** (`ATLAS_EXP=words`, `ATLAS_EXP=tiers`). When one is
> chosen the others go. Numbers, and what was tried: `docs/research/culling-metadata.md`.

A chunk is drawn or hidden whole (the user's rule). Trees of a chunk that is there are always drawn.

## The baseline

- `seen.rs`: a chunk is in sight while a line from the eye gets to one point of its surface; else points are tried at random, 256 in vain and it is hidden. `solids.rs`: lines step through every chunk's `Masks` (32 KiB each), levels 0 to 2.
- `far.rs`: from `FAR_LEVEL` (3) on, chunks no line over the generator's heights touches aren't there (`TerrainLod::beyond`). No caves, no edits.
- Buried level-0 chunks nobody looked into are stand-ins (`BoundsCache::buried`, `Culling::is_warm`).
- All other chunks are built and kept, hidden or not. Runs on the frame, in `cull_terrain`.

## The fan of lines (`crates/visibility/src/meta/`)

- **One rule for caves and horizon, at every level.** `Fan::look` sends a few hundred lines from the eye; what a line meets is in sight for `HOLD` seconds, or for as long as the eye rests. A chunk no line gets to costs nothing.
- **What a chunk keeps** (`Meta`), made from its own samples, outliving them and the mesh:
  - `words.rs`: all its samples where rock and air mix, as a tree of `u64`, about 2.7 KB. A sample is a cube; a line that skims the upper half-cell over one meets it (the mesh stands up to a cell over its highest sample).
  - `bricks.rs` and `fine.rs`: 10³ bricks, *all solid* and *has surface*, 250 bytes, and the `Masks` of chunks lines pass close to, lent by the build (`Fan::lend`) and dropped after.
  - Both: `crests.rs` (48 bytes: the highest ground, to aim at) and `canopy.rs` (128 bytes where trees or grass stand: lines meet them and go on).
- **A chunk not known stops the line and is asked for** (`Fan::asked`). It is built once, its metadata taken, and dropped if nothing meets it.
- **Lines go** from the eye (half where the camera looks), from where it will be, and from round it: those only say what is worth having. While the eye rests some ask for what lies further about, so that setting off doesn't wait for it.
- **An eye in rock** sees through it from behind: its lines leave the rock first.

## The fan in the game (`src/visibility/sight.rs`)

- The fan lives in a task on the *compute* pool. On the async pool it waits behind the builds, and its answer is a quarter of a second old.
- `Sight::turn` each frame: take the answer, send the next pass with what was built, dropped or changed meanwhile. The frame never waits.
- `TerrainLod::out_of_sight` says which wanted chunks aren't there: stand-ins in `beyond`, of every level. A new chunk in the place of one that is drawn is always built: the old one waits for it.
- **Whoever changes samples must make the fan forget.** A chunk that is built again teaches it (`Culling::node_built`). For a stand-in nothing is built: `TerrainLod::edited` and `rebuild_all` put it in `unlearned`; and one that goes away before it was built again is unlearned in `stream_terrain`.
- A chunk just built is drawn for `FRESH` seconds, whether a line met it or not.

## Comparing pictures

Everything there, *without* `words` or `tiers` (with them, what isn't there stays away, culling off or not): `ATLAS_ALL_FAR=1 ATLAS_ALL_CAVES=1 ATLAS_CMD="culling off"`. Then `image_diff a.png b.png 8 50-670 158,196,240`: rows without the HUD, and with the sky's colour it also counts holes, which is the number to trust while moving. `ATLAS_EXP=words,sightlog` logs every pass and what is lacking.

## The harness (`examples/isosurface_bench/culling/`)

20 scenes (`scenes.rs`), and a truth that shares no code with any method (`truth.rs`: a line a pixel through the drawn triangles, cell by cell), kept in `target/culling-truth`. The scenes may only be made harder; then every method runs again. `scene=`, `method=`, `lines=`, `side=`, `why=1` (what was missed, and what the method knew of it).
