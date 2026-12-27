---
status: current
updated: 2026-12-27
code: [crates/visibility, src/visibility, src/terrain/standing.rs, examples/isosurface_bench/culling]
---

# Culling: what is out of sight

**Check a change with:** `cargo test -p atlas-visibility`; `cargo test --release --lib visibility` (the game's loop); `cargo run --release --example isosurface_bench -- culling` (the scenes); a picture against one with everything built (below).

What was tried, and measured: `docs/research/culling-metadata.md`. The ones before it: `docs/culling.md`.

**The goal: nothing in sight is lost, before exactness.** Some over-draw is fine; time comes last. Why, and which special cases mend what: `docs/decisions/2026-12-25-culling-lessons.md`. Not met yet: flying, chunks still come late (why, and what was done: `docs/research/chunk-speed.md`). What to try next: `docs/research/culling-next-datatypes.md`.

One rule for caves, hills and mountains, up to level 3 (about 1 km; further: "Far chunks", below): **a chunk is there if a line from the eye gets to it.** What no line gets to has no mesh and no samples, only its `Words`. (The edit window keeps its samples: `window-edits.md`.) A chunk is drawn or hidden whole (the user's rule), its grass with it. Trees go by a rule of their own ("Objects", below).

## Far chunks (`src/visibility/far.rs`)

`is_far`: chunks as wide as those of level 4 by default, and wider (`level_as_wide`), which `select` gives no nearer than 960 units. Why: `docs/decisions/2026-12-26-far-chunks.md`.

- **To the fan each is open air**, from the pass its key is first in the list of chunks until it leaves it (`Sight::turn` sends `Learned(Air)` and `Forget`). Lines go through to what is behind, and never ask for one. Not left out of the list: a line that finds no chunk ends there.
- `Sight::learned` and `forget` keep `known`, `air` and `rock` true for a far chunk, but send the fan nothing about it.
- **A far chunk makes no `Words`** (`Learned::far_surface`): nothing is made of its samples for the fan, and one read from disk has none (`saves.md`).
- **All are built, and none is hidden** (`out_of_sight`, `cull_terrain`), those under the ground too. Bevy leaves out what is outside the camera, depth what is behind a hill.
- **Don't leave far chunks under the ground out by the ground's height:** ravines and cave mouths run down into most of them, and they show as holes.
- **One that splits** has all its finer parts built, those under the ground too (`Culling::gets_to`): no line can say which are seen.
- In view, a far chunk is built after the near ones in sight that have nothing drawn (`Sight::rank`: 1).
- Tests: `src/visibility/world_tests/far.rs` (all there and drawn), `sight.rs` (rank; no line meets or asks for one).

## The lines (`crates/visibility`)

**All of the fan, `Grid` and `Words` count in samples**, the eye and its speed too: `Sight::turn` multiplies by `PER_UNIT`. `objects` is in world units.

- **`fan/`**: `Fan::look` chooses some 500 lines a pass, by what earlier passes met, then `Fan::follow` follows them all and writes down what they found. Following changes nothing (`&self`). What a line meets is in sight for `HOLD` seconds, or for as long as the eye rests. A chunk no line gets to costs nothing.
- **`fan/eight.rs`** follows them eight at a time where the processor has AVX2; `Fan::line` does elsewhere, and is what a test holds it to. Change what a line does in both, or in what they share (`Fan::passed`, `at_rock`). It reads `flat` and `roots`, which `Fan::refresh` makes with `here`: whoever changes `here` or the grid sets `stale`.
- **`words.rs`**: what a chunk keeps of its samples: all of them where rock and air mix, as a tree of `u64`, about 2.7 KB. Made from its own samples alone; it outlives them and the mesh. A sample is a cube; a line that skims the upper half-cell over one meets it (the mesh stands up to a cell over its highest sample).
- **`crests.rs`** (48 bytes): the highest ground, to aim at.
- **Lines know nothing of trees** (the user's order, 2026-12-25). Don't bring the check back: the chunks a tree touches say whether it is in sight.
- **`fan/through.rs`**: which chunks with surface the lines from the eye went through and out of again, and how low the lowest was (`Fan::seen_through`): a write by place in the list. It changes no line and nothing met. Lines from round the eye don't count.
- **A chunk not known stops the line and is asked for** (`Fan::asked`). It is built once, learned, and dropped if nothing meets it.
- **Lines go** from the eye (half where the camera looks), from where it is about to be (drawn too: `For::Close`), and from round it and further along its way (`For::Near`: worth having, not drawn, but for a moment on setting off). While the eye rests some ask for what lies further about.
- **Eighths** (`Fan::parts`): for a chunk that is split, which eighths lines got to; the stream builds what is under the ground only there.
- **An eye in rock** sees through it from behind: its lines leave the rock first. **Right beside rock** (air, less than a cell from a solid sample) samples don't tell whether it is before the mesh or behind it: all the usual lines go, and half of those from the eye leave the rock first. Only the one or only the other leaves holes.
- **When a rest ends** (the eye moves, `Fan::changed`), what counted as in sight because of it gets `HOLD - AGAIN` seconds to be met again (`Fan::end_rest`). Never set `at` to now there: what is out of sight would be put off each frame and never go.
- It is not proven: a sliver few lines hit can be missed for a moment.

## Objects (`crates/visibility/src/objects`, `src/visibility/objects.rs`)

Trees now; buildings and hanging things fit the type, and have tests with made shapes. An object knows which chunks its triangles touch, at every level. **It is drawn if it touches a chunk that is shown** (ground drawn, or known to be open air), **or one a line from the eye went through, and it stands at least as high as the lowest line there**, 1/15 of the chunk to spare. Agreed 2026-12-25 (`docs/plans/object-visibility.md`).

- One number a chunk: from what height on things there are in sight (`cull_terrain` makes them each frame, `Lists::see` takes them). No line is ever tested against an object.
- A chunk's objects that touch the same chunks are one group, one entity, shown if its highest is. Each object is in one group only. The lists don't change when a neighbour changes level.
- A hidden group has a render layer of its own (`HIDDEN_LAYER`): the sun sees it.
- **All known open air counts**, not only air a line reached: the fan notes no lines through air. In the prototype that drew 1 % more.
- How a kind is drawn is its own choice (`src/render/foliage/groups.rs`: merged meshes, cards). Instances would replace only that.
- **Trees of chunks that aren't there** (`src/terrain/standing.rs`): one that goes out of sight leaves its trees standing; one never built is asked for those that reach into a chunk that counts, by the few columns under them (`foliage/rim.rs`), in the background. What is out of sight for 3 s goes, and is found again when needed.
- A tree larger than `Kind::Tree.reach()` would never be found: a test holds every kind to it.

## In the game (`src/visibility/sight.rs`)

- The fan lives in a task on the *compute* pool. On the async pool it waits behind the builds, and its answer is a quarter of a second old.
- `Sight::turn` each frame: take the answer, send the next pass with what was built, dropped or changed meanwhile. The frame never waits.
- `TerrainLod::out_of_sight` says which wanted chunks aren't there (never a far one): stand-ins in `beyond`. A new chunk in the place of one that is drawn, or whose trees are, is built whatever the lines say, and the old one waits for it; but not one under the ground (`is_buried`) where no line got to that eighth of the old one (`Culling::gets_to`). An old one built less than `FRESH` ago and not looked at yet counts as got to everywhere, or it could go with nothing in its place.
- **Whoever changes samples must make the fan forget.** A chunk that is built again teaches it (`Culling::node_built`). For a stand-in nothing is built: `TerrainLod::edited` and `rebuild_all` put it in `unlearned`; and one that goes away before it was built again is unlearned in `stream_terrain`.
- A chunk just built is drawn for `FRESH` seconds, whether a line met it or not.
- Few builds at once (`IN_FLIGHT`), what is in sight before the camera first, then far chunks in view (`Sight::rank`).

## Comparing pictures

Everything there: `--all-chunks --command "culling off"`. Then `image_diff a.png b.png 8 50-670 158,196,240`: rows without the HUD, and with the sky's colour it also counts holes, which is the number to trust while moving. `ATLAS_EXP=sightlog` logs every pass and what is lacking. F4 freezes the culling to fly round it.

## The harness (`examples/isosurface_bench/culling/`)

`-- replay` is the fan alone with nothing left to chance: its time, and a digest that stays the same while the answers do (20 s; it keeps the scenes in `target/culling-replay`: delete that when `scenes.rs`, the generator or `VIEW` changes; past level 3 it scores the fan, which the game doesn't ask there). How fast a pass can be, and what was tried: `docs/research/culling-speed.md`.

21 scenes (`scenes.rs`), and a truth that shares no code with any method (`truth.rs`: a line a pixel through the drawn triangles, cell by cell), kept in `target/culling-truth`. The scenes may only be made harder; then every method runs again. A new method is a `Method` in `mod.rs`. `scene=`, `method=`, `lines=`, `side=`, `why=1` (what was missed, and what the method knew of it).
