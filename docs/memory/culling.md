---
status: current
updated: 2026-12-26
code: [crates/visibility, src/visibility, examples/isosurface_bench/culling]
---

# Culling: what is out of sight

**Check a change with:** `cargo test -p atlas-visibility`; `cargo test --release --lib visibility` (the game's loop); `cargo run --release --example isosurface_bench -- culling` (the scenes); a picture against one with everything built (below).

What was tried, and measured: `docs/research/culling-metadata.md`. The ones before it: `docs/culling.md`.

One rule for caves, hills and mountains, at every level: **a chunk is there if a line from the eye gets to it.** What no line gets to has no mesh and no samples, only its `Words`. (The edit window keeps its samples: `window-edits.md`.) A chunk is drawn or hidden whole (the user's rule). Trees of a chunk that is there are always drawn.

## The lines (`crates/visibility`)

- **`fan/`**: `Fan::look` chooses some 500 lines a pass, by what earlier passes met, then `Fan::follow` follows them all and writes down what they found. Following changes nothing (`&self`). What a line meets is in sight for `HOLD` seconds, or for as long as the eye rests. A chunk no line gets to costs nothing.
- **`fan/eight.rs`** follows them eight at a time where the processor has AVX2; `Fan::line` does elsewhere, and is what a test holds it to. Change what a line does in both, or in what they share (`Fan::passed`, `at_rock`). It reads `flat` and `roots`, which `Fan::refresh` makes with `here`: whoever changes `here` or the grid sets `stale`.
- **`words.rs`**: what a chunk keeps of its samples: all of them where rock and air mix, as a tree of `u64`, about 2.7 KB. Made from its own samples alone; it outlives them and the mesh. A sample is a cube; a line that skims the upper half-cell over one meets it (the mesh stands up to a cell over its highest sample).
- **`crests.rs`** (48 bytes): the highest ground, to aim at.
- **Lines know nothing of trees** (the user's order, 2026-12-25). A tree whose ground no line gets to isn't found by its top: if that chunk was never built, the tree isn't there. Don't bring the check back.
- **A chunk not known stops the line and is asked for** (`Fan::asked`). It is built once, learned, and dropped if nothing meets it.
- **Lines go** from the eye (half where the camera looks), from where it is about to be (drawn too: `For::Close`), and from round it and further along its way (`For::Near`: worth having, not drawn, but for a moment on setting off). While the eye rests some ask for what lies further about.
- **Eighths** (`Fan::parts`): for a chunk that is split, which eighths lines got to; the stream builds what is under the ground only there.
- **An eye in rock** sees through it from behind: its lines leave the rock first. **Right beside rock** (air, less than a cell from a solid sample) samples don't tell whether it is before the mesh or behind it: all the usual lines go, and half of those from the eye leave the rock first. Only the one or only the other leaves holes.
- **When a rest ends** (the eye moves, `Fan::changed`), what counted as in sight because of it gets `HOLD - AGAIN` seconds to be met again (`Fan::end_rest`). Never set `at` to now there: what is out of sight would be put off each frame and never go.
- It is not proven: a sliver few lines hit can be missed for a moment.

## In the game (`src/visibility/sight.rs`)

- The fan lives in a task on the *compute* pool. On the async pool it waits behind the builds, and its answer is a quarter of a second old.
- `Sight::turn` each frame: take the answer, send the next pass with what was built, dropped or changed meanwhile. The frame never waits.
- `TerrainLod::out_of_sight` says which wanted chunks aren't there: stand-ins in `beyond`. A new chunk in the place of one that is drawn is built whatever the lines say, and the old one waits for it; but not one under the ground (`is_buried`) where no line got to that eighth of the old one (`Culling::gets_to`). An old one built less than `FRESH` ago and not looked at yet counts as got to everywhere, or it could go with nothing in its place.
- **Whoever changes samples must make the fan forget.** A chunk that is built again teaches it (`Culling::node_built`). For a stand-in nothing is built: `TerrainLod::edited` and `rebuild_all` put it in `unlearned`; and one that goes away before it was built again is unlearned in `stream_terrain`.
- A chunk just built is drawn for `FRESH` seconds, whether a line met it or not.
- Few builds at once (`IN_FLIGHT`), what is in sight before the camera first (`Sight::rank`).

## Comparing pictures

Everything there: `--all-chunks --command "culling off"`. Then `image_diff a.png b.png 8 50-670 158,196,240`: rows without the HUD, and with the sky's colour it also counts holes, which is the number to trust while moving. `ATLAS_EXP=sightlog` logs every pass and what is lacking. F4 freezes the culling to fly round it.

## The harness (`examples/isosurface_bench/culling/`)

`-- replay` is the fan alone with nothing left to chance: its time, and a digest that stays the same while the answers do (20 s; it keeps the scenes in `target/culling-replay`: delete that when `scenes.rs` or the generator changes). How fast a pass can be, and what was tried: `docs/research/culling-speed.md`.

21 scenes (`scenes.rs`), and a truth that shares no code with any method (`truth.rs`: a line a pixel through the drawn triangles, cell by cell), kept in `target/culling-truth`. The scenes may only be made harder; then every method runs again. A new method is a `Method` in `mod.rs`. `scene=`, `method=`, `lines=`, `side=`, `why=1` (what was missed, and what the method knew of it).
