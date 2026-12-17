# atlas

A Bevy 0.16 voxel terrain prototype in Rust, after Enshrouded's look in
miniature: low-resolution voxels meshed by **marching cubes, walked the
flying-edges way**, where grass is smooth and stone is flat-shaded into
facets, for a handheld-era look (Ocarina of Time 3D near, Breath of the
Wild vastness far). Around an editable valley the
generated world reaches the horizon: chunks **stream in at coarser LOD
steps** with distance, to mountains a few hundred units high. Terrain
textures are height-blended and anti-tiled. There is no water yet
(`docs/water-plan.md`).

> **Status: playable tech demo.** A dense 4×2×4-chunk editable window
> that follows the camera through a streamed, generated world with LOD.
> Edits persist wherever they were made, and are saved and loaded. See [Project status](#project-status).

---

## Requirements

- **Rust** (2021 edition). A recent stable toolchain is fine.
- **Bevy 0.16** system dependencies. On Linux you'll typically need ALSA, udev,
  and the usual graphics/Wayland-or-X11 dev packages; see Bevy's
  [setup guide](https://bevyengine.org/learn/quick-start/getting-started/setup/)
  for your platform.
- A working GPU / graphics backend (Vulkan, Metal, or DX12).

Dependencies pinned in `Cargo.toml`:

| Crate | Version | Purpose |
|---|---|---|
| `bevy` | `0.16.0` (features: `bevy_dev_tools`) | Engine, rendering, FPS overlay |
| `mimalloc` | `0.1` | Global allocator (app and benchmark) |
| `flate2` | `1` | zlib for chunk saves (`atlas-world`) |
| `libc` | `0.2` | `getrusage` for the recorder's OS counters (`atlas-perf`) |
| `tracy-client` | `0.18` | optional, `--features tracy` (`docs/perf-tooling.md`) |

---

## Run

Build and run from the project root (where `Cargo.toml` lives):

```bash
cargo run
```

The first build is slow — Bevy is large. The dev profile is already tuned for
this: the workspace itself builds at `opt-level = 1` while all dependencies build
at `opt-level = 3`, so iteration stays fast without the meshing math crawling.
Note that a full `target/` directory for a Bevy project is large (tens of GB of
compiled dependency artifacts); that's all build cache, not runtime data.

#### Faster iterative builds (optional)

A `dev` feature enables Bevy's dynamic linking, which significantly cuts
incremental link time during development:

```bash
cargo run --features dev
```

Don't ship release builds with it — a dynamically linked binary isn't portable on
its own.

Shaders load from `assets/shaders/`. `cargo run` finds them through
`CARGO_MANIFEST_DIR`; a binary started directly (`target/release/atlas`)
falls back to this repository's `assets/` (`main.rs` `asset_path`), or
`BEVY_ASSET_ROOT` says where they are.
### What you'll see

A valley of grass hills ringed by craggy, terraced stone peaks, with forests that grow as real ones do: dense where it
is moist, thinning up toward the tree line and off steep or rocky ground,
with edges, clearings and lone trees in the meadows. Beyond the valley the
world goes on: rolling hills, mesas, and massifs a few hundred units tall
growing hazier with distance. Editing works in a window of
244×124×244 samples around where the camera looks; it follows the camera
two chunks at a time (and up and down between height bands), built in the
background. The cursor reaches past it too, to anything in view up to 1500
units away. What you dig stays dug after the window has moved on.
Everything is generated and
streamed around the camera.

| Key | Action (at the mouse cursor) |
|---|---|
| **WASD** | fly (relative to the view); **Space** up, **Ctrl** down, **Shift** fast, mouse wheel sets the speed |
| **click** | lock the mouse to look around (**Esc** frees it); E, R and Q then aim at the crosshair |
| **E** | dig a sphere (hold to repeat), in the window or beyond it; on a tree, fell it (for good) |
| **R** | build (never into the camera) |
| **1–8** | build material: grass, dirt, sand, stone, deep stone, snow, gravel, moss |
| **Q** | place a torch, or take back the one there (the nearest 24 are lit; digging takes them away) |
| **F1** | debug view: eye, focus and the `ATLAS_VIEW` to take the same view again, frame times, terrain counts, GPU pass times with `ATLAS_GPU_TIMES=1` (`ATLAS_DEBUG=1` starts with it open). F2–F4, F10–F12 open pages not bound yet |
| **F7** | draw mode, cycling normal → faces (every triangle of terrain, trees and cards in its own flat colour) → wire (only the edges of every drawn triangle, near and far; faces not drawn) → normal (`ATLAS_DRAW=faces` or `wire` starts in one; `src/render/draw.rs`) |
| **C** | culling of terrain out of sight on or off (on by default; the HUD counts what it hides) |
| **F8** | record: every frame (time, memory, camera, streaming work, keys) and events to `recordings/<date-time>/` until F8 again; `scripts/record_report.py <dir>` finds the hitches and what they had in common (`ATLAS_RECORD=dir` records a whole run) |
| **F5** | save to the current slot (also saved on exit; slot 1 loads on start) |
| **F6** | next save slot (1–4) |
| **F9** | load the current slot |

Environment variables, for scripted captures:

- `ATLAS_SCREENSHOT=out.png` saves a screenshot after
  `ATLAS_SCREENSHOT_SECS` (default 6) seconds and exits.
- `ATLAS_VIEW=x,y,z,fx,fy,fz` places the camera at `x,y,z` looking at
  `fx,fy,fz`, and locks it there (mouse input is ignored).
- `ATLAS_DIG=x,y,z,r;...` digs spheres anywhere in the world before it
  starts, to look at exposed ground.
- `ATLAS_FLY=vx,vz`: the camera and its focus glide at this speed (units
  per second), so the window follows. Frame times are logged, and any frame
  over 50 ms is reported.
- `ATLAS_FRAMES=n` with `ATLAS_MOVE=dx,dy,dz,fx,fy,fz`: saves `n`
  consecutive frames (`out_000.png`, ...), moving the camera and its focus
  by the given amounts each frame. Used to check flicker, stepping and
  streaming.
- `ATLAS_SAVE=path` saves slot 1 to and loads it from `path` instead
  of `saves/world.bvs`; slots 2–4 are the same name with `-2`, `-3`, `-4`.
  `ATLAS_FRESH=1` neither loads nor saves. Screenshot runs ignore
  saves unless `ATLAS_SAVE` is set.
- `ATLAS_PRESS=F6@2,F9@3`: presses keys (F1, F5, F6, F7, F8, F9, C, E, R, Q,
  W, A, S, D, Space, Shift, 1–8) at those seconds (`K@a-b` holds from a to b), to test saving and loading without a keyboard.
- `ATLAS_DRAW=faces` or `wire` starts in that draw mode (F7).
- `ATLAS_NOVSYNC=1` presents without waiting for the display, so the
  FPS counter shows the frame's real cost even when the compositor holds
  frames back.
- `ATLAS_RECORD=dir` records the whole run (as F8 does), `ATLAS_REPLAY=dir`
  plays a recording back on a fresh world; `scripts/perf.py` runs and
  compares builds under fixed conditions (`docs/perf-tooling.md`).
- `CLAUDE.md` lists every other `ATLAS_*` variable.

`cargo run --release --example world_map -- map.ppm 1000 8` draws a
top-down shaded map of the generator (1000² pixels, 8 samples each), the
window outlined in red: for tuning the generator without the renderer.

---

## Project layout

```
Cargo.toml                      workspace + the game; `cargo test` covers every crate
crates/                         engine-free (bevy_math/bevy_platform at most), tests build without Bevy
  voxel/                        atlas-voxel: the samples and their rules
    lib.rs                      S_MAX, ISO, CROSSING, RAMP, density_from_distance, APRON, chunk_stride, crossing_t, sample_gradient
    buffer.rs                   Sample (u16: density | material << 8), VoxelBuffer
    material.rs                 Material ids, blend channels, which are flat-shaded
  mesh/                         atlas-mesh: the mesher
    lib.rs                      Surface
    flying_edges.rs             marching cubes over u64 row bitmasks, welded edge vertices
    skirt.rs                    skirts on open chunk edges, to close LOD cracks
    tables.rs                   corner/edge layout, MC triangle table
    test_maps.rs, tests.rs      fields and tests
  world/                        atlas-world: the world without the engine
    terrain.rs                  Terrain: the dense window grid at a chunk origin, chunk buffers, raycast, brush
    edits.rs                    EditStore: every edited sample in the world, in 16³ bricks
    generator.rs                WorldGen: pure world-position generator, any LOD step
    noise.rs                    gradient noise 2D/3D, fbm, ridged multifractal
    lod.rs                      LOD nodes, selection, swap rule, node buffers, bounds cache
    light.rs                    sky light per node buffer (Minecraft-like spread), baked per vertex
    foliage.rs                  where trees, grass and mushrooms grow: pure functions of position
    regions.rs                  chunk saves: whole chunks, zlib, Minecraft-style region files
    save.rs                     SaveGame: window, camera, felled trees, torches; versioned binary, atomic writes
    golden.rs                   an ignored release test hashing nodes, blocks and windows, for exact-output checks
  visibility/                   atlas-visibility: what can be seen, from the chunks' own data (docs/visibility.md)
    regions.rs                  open spaces per node, by samples (6-connected empty samples)
    occlusion.rs                cull data per node, the reference cave walk, roofs
    graph.rs                    which spaces meet, worked out when nodes change: the walk the game runs
  perf/                         atlas-perf: measuring without the engine (docs/perf-tooling.md)
    alloc.rs                    counting global allocator (--features perf)
    os.rs                       getrusage, /proc memory, per-thread run and runqueue wait sampler
    gpu.rs                      nvidia-smi sidecar: GPU use, clocks, temperature, throttle reasons
    replay.rs                   a recording's frames.csv as a camera path and keys
src/                            atlas: the game (Bevy)
  main.rs                       DefaultPlugins + AtlasPlugin + FPS overlay
  app.rs                        AtlasPlugin: every resource and system, wired in order
  loading.rs                    start-up: the world built on the async pool, then put in place; AppState::Playing
  persist.rs                    save and load systems, slots, F5/F6/F9
  ui.rs                         HUD, menus, debug page
  dev/                          scripted runs: screenshots, views, keys, glides, digs
    config.rs                   every ATLAS_* variable, read once
    profile.rs                  --features profile: slow-update logging
    record.rs                   recordings (F8, ATLAS_RECORD): frames, events, hitches, threads
    replay.rs                   ATLAS_REPLAY: a recording played back
  terrain/
    stream.rs                   TerrainLod: streams LOD nodes round the camera, builds, remeshes edits, fells trees
    window.rs                   the editable window following the camera; remeshing what edits touch
  visibility/mod.rs             Culling: each node's cull data, the cull pass, what is hidden
  play/
    camera.rs                   the noclip camera
    cursor.rs                   where the cursor points: window raycast, far height-field march + patch
    tools.rs                    dig, build, torches, the brush preview
  render/
    terrain/                    material.rs (ExtendedMaterial, packed vertices), textures.rs (pixel-art array), climate.rs (climate map)
    foliage/                    trees.rs (trees, grass, mushrooms as one packed mesh per node), impostors.rs (far tree cards)
    light/                      cave.rs (lantern, cave fog), torches.rs
    draw.rs                     debug draw modes (F7, ATLAS_DRAW): per-triangle colours, wireframe only
assets/shaders/terrain/terrain.wgsl     triplanar, anti-tiled, height-blended materials over PBR
assets/shaders/foliage/trees.wgsl       trees: flat faces from derivatives, canopies dithered near the camera
assets/shaders/foliage/cards.wgsl       far tree cards: billboards blending two baked views, lit from baked normals
assets/shaders/draw.wgsl                debug draw modes: a triangle's colour from its ID, a wire line's colour
examples/isosurface_bench.rs    mesher, generator, LOD and culling timings (`-- culling`: culling alone)
examples/image_diff.rs          compares two screenshots pixel by pixel
examples/texture_sheet.rs       every terrain texture layer, tiled, as a PPM
examples/world_map.rs           top-down map of the generator
examples/pops.rs                one-frame pops in a frame sequence (chunks blinking out)
scripts/                        record_report.py, perf.py, tracy_report.py, fps_bench.py, gpu_summary.py, setup_tracy.sh, reset_world.sh
docs/flying-edges.md            design notes: mesher, textures
docs/world-and-lod.md           design notes: generator, LOD, streaming, the moving window
docs/culling.md                 design notes: culling from chunk data
docs/cave-lod.md                design notes: building only the caves the eye can reach
docs/foliage.md                 design notes: trees and forests
docs/far-trees.md               crossfade between tree levels, impostor cards far out
docs/                           also: caves-and-mountains, regions, biomes, frame-pacing, perf-tooling, structure, water-plan (a plan), art-direction
```

---

## How it works

### Samples

A `Sample` is a `u16`: **density** `0..=255` in the low byte, **material** in
the high byte. Density `> ISO` (127) is solid. Crossings are interpolated to
`CROSSING = ISO + 0.5`, so every crossing lands strictly inside its edge. A
well-formed field ramps over a couple of samples (`RAMP = 64` density per
sample, `density_from_distance`); a hard 0/255 step puts every crossing at the
edge midpoint and gives the mesher no normals to work with.

Materials: `Grass`, `Dirt`, `Sand`, `Stone`, `DeepStone`, `Snow`, `Gravel` and
`Moss`. Each maps to one of eight blend channels (two packed `Unorm8x4`
vertex attributes), which the shader reads as blend weights. Stone and deep
stone are flat-shaded (`Material::flat_shaded`); the rest are smooth.

### Meshing: flying edges (`flying_edges.rs`)

Marching cubes, walked the flying-edges way (Schroeder, Maynard & Geveci
2015): only the cells a surface can be in are visited.

1. **Cut cells by bitmask.** A buffer is at most 64 samples a side, so a row
   of solid bits is one `u64`. A row of cells reads four sample rows; a cell
   is cut unless its eight corner bits agree, so the row's cut cells are the
   set bits of one mask, walked with `trailing_zeros`.
2. **Triangles.** Each cut cell emits `TRIANGLE_TABLE`'s triangles for its
   case (bit `i` set when corner `i` is empty). The table keeps empty corners
   apart, so solid joins diagonally; the mesh is closed and wound toward the
   empty side.
3. **Vertices.** One per cut grid edge, shared by the cells around it (a
   welded mesh): where the density crosses `CROSSING` on the edge, linearly
   (`crossing_t`). Its normal is the density gradient, central differences
   at the edge's two samples interpolated by the same `t`; its material is
   the solid end's, as a one-hot blend weight. A vertex only moves along its
   edge, so its position is a function of the edge's two samples alone. No
   snapping.
4. **Shading.** Where all three corners are flat-shaded materials (stone,
   deep stone), the triangle gets its own copies with the face normal, so rock
   reads as flat facets; grass and the others stay smooth.

### Chunks (`world/terrain.rs`)

The window is one dense sample grid. Chunk buffers are 64³ and laid out every
`STRIDE = 60` samples. Each chunk owns the cells based in `2..62` (`MeshOptions::chunk`,
`mesh_chunk`), so there is an **apron of 2** (`APRON`): one sample for the far
corner of the last cell, one more for the central differences there. A vertex
reads only its edge's two samples and their direct neighbours, so two chunks
compute the same boundary vertices, and meshes end exactly on their chunk
faces. `chunks_mesh_seamlessly` checks that chunked meshing reproduces the
whole-field mesh triangle for triangle (positions to 1/1024 of a cell).

### World generation (`world/generator.rs`, `world/noise.rs`)

`WorldGen` is a **pure function of world position**. It reads no array and
doesn't know the world's size, so a chunk generated on demand anywhere, at
any LOD step, matches the dense window bit for bit where they meet. The
window is filled by the same function, and
`a_block_matches_the_window_where_they_overlap` holds it to that.

- **Noise:** gradient (Perlin) noise in 2D and 3D on integer hashes, fbm with
  each octave rotated about 37° (no grid alignment), ridged multifractal
  (each octave weighted by the one before: sharp crests, smooth valleys),
  domain warping.
- **Height** (`shape`):
  - **regions** (`docs/regions.md`): slow fields that set the weights of
    everything below, so a journey crosses country with a character. The
    continent noise at 9 km (lowlands and land masses tens of km across);
    mountain **ranges** along ridged noise at 6 km, with the massif noise
    shaping peaks along them plus rare lone massifs; `wild` at 7 km, from
    gentle plains to rough uplands; mesa country at 4 km. Near the window
    the old weights hold, so the start is unchanged;
  - a continent (lowlands along its edges, never within ~600 units of
    the window);
  - warped rolling hills, calmer in the valley;
  - ridged massifs that grow from about 40 units near the window to about
    370 far off;
  - far from the start (1.2 km and more), **great peaks** along the ranges:
    broad bodies with ridged crests up to about 650. Summits ease off
    above 600, under `WORLD_TOP` 720. Also high **meadows**: grassy plateaus
    at 150–250 between ranges, above the tree line. Mountain kinds move
    the snow line: frozen regions lower it and hold snow on steeper
    ground, stony peaks have none, and sunny slopes raise it. High up the
    shader bares only the steepest faces (by the mesh normal) and turns
    bare rock pale and cold;
  - mesas: terraces of a regional step height (4.5–8). Their ledge edges are
    pushed around by noise, so they aren't contour rings, and the mesa mask
    switches over a narrow band (half-terraced hills grow risers that are
    neither cliff nor slope);
  - the valley's own smaller terraced peaks;
- **Distance:** `(h − y)/√(1 + |∇h|²)`.
  - Rock adds broad 3D noise (amplitude 3 at wavelength 22). Its vertical
    slope stays below 1, so gentle ground stays a heightfield; cliffs lean
    and overhang.
  - Caves are tunnels where two 3D noises are both near zero: 3–42 units
    under the surface, above y = 6, not under low ground, and left out of
    chunks coarser than step 2.
- **Density:** `density_from_distance(distance / step)`, so the ramp spans
  two samples at every LOD step and coarse chunks stay smooth.
- **Materials:**
  - stone on rock and slopes over 1.25; sand in deserts; dirt on steep
    banks (slope ~1); grass elsewhere.
  - Layers below the surface (dirt under grass at 1.5, stone at 5) are
    measured from the surface less `step − 1`, or a coarse chunk's first
    solid sample, up to a step down, would band the hills in dirt along the
    contours.

### LOD and streaming (`world/lod.rs`, `terrain/stream.rs`)

- **Nodes.** A node at level `L` is the usual 64³ buffer sampled every
  `2^L` samples: `60·2^L` per side.
  - Sample `i` of node `index` sits at
    `index·60·2^L + 2 + (i − 2)·2^L`: its owned cells start exactly at the
    nominal origin, so the 8 children tile their parent exactly.
  - Level 0 is the window's chunk layout.
  - The mesh is built in node cells and placed with a translation and a
    scale of `2^L`.
- **Selection** (`select`):
  - 3840-unit roots cover a 3400-unit view radius, in two rows: y index 0
    (y 2 up) and −1 (below y 2, where dug pits, caves and the lowlands
    reach; a node owning nothing above `GROUND_FLOOR` = −124, the bottom of
    the world, is skipped unbuilt).
  - A node splits when the camera is within its size (`SPLIT` = 1.0:
    about 18–27 px per triangle; 1.5 drew more triangles over forest than
    the laptop GPU draws at 120 fps). It merges back only beyond 1.25× that, so hovering
    doesn't thrash.
  - Nodes touching the window always split to level 0, and nothing above
    y = 720 (`WORLD_TOP`) is selected.
  - About 700 nodes around the camera, chosen in 11 µs.
- **Building:**
  - **Inside the window:** a node is copied from the dense grid.
  - **Other level-0 nodes:** generator, with the edit store's samples laid
    over (`EditStore::overlay`), so edits show across the window's edge and
    stay after it moves on.
  - **Coarser nodes:** generator, with the edits that fall on their
    lattice laid over and their ramps rescaled to the node's step
    (`Overlay::lay_over_step`), so a crater dug far away stays one from
    any distance. An edit marks the coarse nodes it touches stale.
  - **Empty stacks:** a `BoundsCache` keeps each column footprint's height
    range, so the sky (and bedrock) over a column is known empty without
    generating it again; and the last 256 footprints' columns themselves
    (`ColumnCache`, about 41 MB), so the nodes of a stack that do need
    filling work them out once (about 4 ms a node; half the whole view's
    calls were repeats).
- **Streaming.**
  - Wanted nodes build on the async pool, nearest first, 16 in flight.
  - Swaps never leave a hole or draw twice: an old node stays until every
    wanted node overlapping it is built, and a built node stays hidden until
    no old node overlapping it remains.
  - Coarse nodes (level 3 and up) cast no shadows.
- **Seams between levels: skirts** (`mesh/skirt.rs`).
  - A mesh's open edges are found by position, since flat-shaded corners
    are duplicated.
  - Each gets two-sided curtains into the rock: one down the negative
    vertex normal, 3 of the node's cells long (a neighbour one level
    coarser strays up to 2 of them), and one in the plane of each node face
    the edge is near, longer the more the surface grazes that plane (up to
    4×). Neither alone closes every crack: where a slope crosses a
    horizontal face at a slant, curtains down the normal stand apart and the
    crack shows between them, seen from above; seen along the face, an
    in-plane curtain is edge-on. Along a node's edge, where four nodes meet,
    the crack runs in both faces' planes.
  - Curtains hang from one normal per position. A flat-shaded (stone)
    corner has a copy per triangle with its face's normal, and curtains
    hung from those splay apart and open wedges between them.
  - A curtain stops half a cell before the node's samples along it turn to
    air, so it never pokes out of a thin wall's far side.
  - **Flanges** on high faces. Meshes end exactly on their chunk faces, so
    equal levels meet exactly; between levels the coarser surface can cross
    the face at another height than the finer one, and curtains close that
    only underneath. Each open edge by a high face therefore also gets a
    flange: the surface carried on along its slope to `FLANGE_PAST`
    (0.05 cell) past the face, dipping under it, a small lip over the seam
    from above. (Dual contouring, which ended meshes half a cell short of
    their high faces, needed it much more.)
  - Across a level change that closes the crack; between equal levels it
    hides in the rock.
  - Window chunks get skirts only on the window's border faces, so a dug
    tunnel never shows one.
- **Edits** are recorded in the `EditStore` (world coordinates), and remesh
  the level-0 nodes whose buffers hold the touched samples, window and
  beside it alike, on the compute pool from copies (`TerrainLod::remesh`):
  the frame only copies the buffers out (0.16 ms for 4 chunks), and the
  new meshes replace the old together, a frame or two later, once all of
  the batch is built. One batch is in flight at a time; while digging, the
  next takes everything dug meanwhile.

### Culling (`crates/visibility`, `src/visibility/`)

Drawn nodes the camera can't see are hidden, from the chunks' own data
(`docs/culling.md`):

- **Per node, at build time** (in its pool task), all from the masks the
  mesher reads (a `u64` of solid bits per row, made once): its open
  **spaces**, the empty samples labelled by runs and union-find into
  separate parts (the air above the ground, each cave system; empty samples
  join only through faces, as the triangle table splits them), each with
  where it touches each face, kept sparsely; and per sixteenth of its
  footprint how high its columns are solid from its floor (occluder
  boxes). Uniform nodes are all-open or all-solid. A node's ground is one
  mesh that lists the spaces it lies in, and is hidden whole.
- **Cave walk:** from the space the eye is in, across faces where two
  spaces' masks meet (levels may differ), never back against a direction
  already taken; spaces it doesn't reach are hidden: caves from the
  surface, the surface from a cave. Which spaces meet is worked out when a
  node is built or the tree changes (`SpaceGraph`), so the walk itself
  follows links (10–20 µs).
- **Sight walk** (`docs/occluder/sight-walk.md`): the same walk carrying,
  per space, the directions from the eye that pass every opening on the way
  (three arcs, one per coordinate plane). Crossing a face it narrows to the
  rectangle where the two spaces' masks meet; routes into one space keep the
  hull of their cones. A part is hidden when no space it lies in was entered
  with a direction toward its node's box: valleys over ridges, the surface
  from a cave with a shaft, caves round corners. Conservative for every eye
  within the slack (0.25 units, more when moving); when the eye lands
  further away the cave walk's answer is used.
- **Applying it:** the pass runs on the async pool from copies (2–4 ms)
  whenever the camera has moved 0.25 units or nodes changed, and moves
  hidden nodes to render layer 1, which the sun's shadows see and the
  camera doesn't, so a ridge out of sight still shadows the valley in
  sight.
- **What it hides:** near the ground 16–31% of the view's 2.9 M triangles
  (in a valley; at the start 27%), from a sealed cave 95%, from high up
  nothing. Screenshots with it on and off are identical, still or moving
  (`examples/image_diff.rs`).
- **Caves on demand** (`docs/visibility.md`, `docs/cave-lod.md`): a node is
  split into 27 pieces (20-cell cubes), and its one mesh holds only the
  pieces at the surface, those round the eye or an edit, and those seen.
  Each culling pass, the left-out pieces of the spaces the walk reached are
  seen for the rest of the session, and their node rebuilds with them. A level-0 node outside the window
  and its ring, wholly under the surface (`Bounds::buried`), unedited and
  never seen into isn't built at all: it gets a solid stand-in. Caves that
  no entrance joins to the eye's space are never built.
  `ATLAS_ALL_CAVES=1` meshes everything, to compare; screenshots match.

### The moving window (`terrain/window.rs`, `world/edits.rs`)

- **When.** Once the camera's focus is more than 90 units (1.5 chunks) from
  the window's centre on either axis, the window moves by whole chunks to
  centre on it (`Window::follow`). That is at least two chunks per move.
  Up and down it moves between **bands** as tall as itself (120 units:
  world y −120, 0, 120, 240, 360), once the focus is 16 units past its band, so
  the highest peaks and the deepest caverns can be edited too (the lowest
  band holds `DEEP_FLOOR`). Bands never overlap.
- **What it is.** The window is a cache: the generator plus the edit store.
  The store keeps every edited sample in 16³ bricks of optional samples.
  Window chunks and the same chunks built outside it are identical sample
  for sample, so a move redraws nothing; only skirts change.
- **How.** The new window is built on the async pool from a copy of the
  edits (generation on every core). Meanwhile the old window keeps taking
  edits. At the swap the new window takes the edits made meanwhile and
  replaces the old one.

### Saves (`world/regions.rs`, `world/save.rs`)

The terrain is saved as whole chunks, as Minecraft does: every chunk the
window has held, and every chunk with an edit, all 60³ of its samples.
Each is stored as two planes (densities, then materials), zlib-compressed:
about 14 KB a chunk. Chunks sit in region files of 32×32 chunk columns
(`saves/world.regions/r.<x>.<z>.bvr`). A save writes only the chunks
changed since that slot last held them (the start valley's 33: 462 KB in
12 ms). Loading compares nothing: the compressed chunks go into a store and are
decoded when a build reads them, so the explored world stays as it was
saved even if the generator changes.

The save file beside it holds the rest:
- felled trees;
- placed torches;
- the time of day (unused since the day cycle was removed; kept so saves stay v14);
- where the window is, and the camera.

The format (version 14; older versions are refused) is a small
little-endian binary with a magic number.
Loading refuses a save from another seed or window size, other versions,
truncated files, and counts larger than the file. Writes go to a temporary
file renamed over the old one, region files too.

There are four slots (`saves/world.bvs`, `world-2.bvs`, ...). F6 picks one,
F5 saves to it, exit saves to it, and start-up loads slot 1 if it exists.
A save that fails to load at start-up (an older version, say) is reported
and moved aside to `world.bvs.unloaded`, so the next save doesn't
overwrite it, and the world starts fresh. F9 loads the slot while playing:
the edits are replaced at once, the window is rebuilt at the save's
origin in the background as a move is, and every terrain node rebuilds
over the loaded edits.

### Trees (`world/foliage.rs`, `render/foliage/trees.rs`, `trees.wgsl`)

Where trees grow is a pure function of position, like the generator, so
every LOD node, rebuild and reload agrees, and nothing is stored but the
trees felled.

- **Candidates:** one per 6-unit cell, jittered. A forest field keeps
  them:
  - a slow moisture field (900 units);
  - thinning from height 95 to none at 160 (the tree line; land's median
    is 27, its 95th percentile 128);
  - none on slopes over about 37°, or on rock;
  - clearings from a second field (150 units);
  - a short ramp at the edge, so forests have edges. Meadows keep 1.2%
    lone trees.
- **Kinds:**
  - conifers up high and on slopes;
  - birches, a flat 15% share;
  - bushes at forest edges;
  - rare snags toward the tree line;
  - broadleaf otherwise.
  
  Size, turn, lean and tint come from the cell's hash.
- **Ground:** the node's own buffer (generator + edits): the top
  surface between the four sample columns round the root, which must be
  grass and within a step and a half of the generator's surface. So a
  tree stands on what is drawn; dig under it and it goes; nothing grows on
  cave floors or on what you built.
- **LOD:** each node's trees are one mesh, a child of its entity, so the
  swap and culling (its box grows to hold them) treat them as the node.
  - Full shapes (icosahedron blobs, 7-sided cones, 6-sided trunks) to
    level 1;
  - octahedra and 5-sided cones to level 3;
  - impostor cards from level 4 (`render/foliage/impostors.rs`, `cards.wgsl`):
    one upright billboard per tree, turned to the camera, from an atlas
    baked at load on the CPU (about 40 ms: 5 kinds × 8 directions, albedo
    and a card-space normal, mips that keep alpha coverage). The two
    nearest directions blend by the view's azimuth to the tree's turn,
    and the baked normal is lit by the same PBR as the meshes, so a far
    forest shades as soft masses instead of glittering facets.
    `ATLAS_NO_CARDS=1` keeps the single shapes.
  
  Past level 2 a node keeps every `2^(L−2)`th cell each way (at most 1600
  candidates), the same trees as nearer, drawn up to 3× wider so forests
  keep their mass. Trees cast shadows to level 1.
- **Crossfade:** when a node changes level its trees don't pop. The old
  node's tree mesh is detached and kept 0.4 s while the new one fades in;
  a `MeshTag` per entity holds the fade's start and direction, and the two
  dither on complementary patterns, so each pixel shows one of them (in
  every pass, shadows too). `ATLAS_TREE_FADE` sets the seconds.
- **Memory:** vertices are shared and packed: position `Float32x3` plus
  sRGB colour `Unorm8x4`, 16 bytes. Flat faces get their normal from the
  position's derivatives, as the terrain's do. That is about 17 bytes a
  triangle: 1.4 M triangles of trees in a wide view take about 23 MB.
- **Felling:** E on a trunk or canopy (upright cylinders, nearer than the
  ground) records its cell in `TerrainLod::felled` and remeshes its node.
  The coarse nodes over it rebuild. Felled cells are saved (since save v11).
- **Grass and flowers:** tufts of three blades on a jittered 1.25-unit
  grid, on grass ground, sparser on slopes and in patches;
  3.5% are flowers (white, yellow, red, blue). Only for the window and the
  ring of level-0 nodes round it, in the same mesh as the trees,
  faded out from 50 to 75 units by a dither. Blades lean toward the
  ground's up for lighting, so a lawn shades like the ground.
- **Wind:** each vertex's sway is in its colour's alpha (tips and
  canopies most, roots not at all). The shader's own vertex stage runs in
  every pass, depth prepass and shadows included, so they sway together.
  Screenshot runs hold the wind still, so two runs compare pixel for
  pixel.
- **Cost:** per level-0 node, 0.1 ms placing about 47 trees, 0.2 ms
  placing about 1100 tufts, 0.25 ms meshing; per coarse node about 1.5 ms
  (`isosurface_bench -- foliage`).
- **View:** `trees.wgsl` dithers canopies away within 1.5–4 units of the
  camera, in the main pass
  and the depth prepass alike. The sun's shadow pass, an orthographic
  view, keeps every leaf.

### The cursor (`play/cursor.rs`)

The cursor ray hits the window's terrain, or anything beyond it up to 1500
units, whichever is nearer. Beyond the window, a march over the
generator's height field (2-unit steps, then bisection; under 0.5 ms)
finds the ground, and a patch of 2×2×2 chunks around it (generator plus
edits, kept while the cursor stays in it) gives the exact hit. Digging and
building there edit the patch and are recorded in the edit store, so they
remesh like edits beside the window (and the window takes any part inside
it).

### Textures (`render/`)

Thirty-two procedural 32×32 layers, mipmapped: eight materials (grass,
dirt, sand, stone, deep stone, snow, gravel, moss) × four variants. Deep
stone is stone's slabs, larger, in a dark blue-grey; snow soft drifts with
a glint; gravel pebbles around jittered points with dark gaps; moss a pile
of greens over dark soil. The variants share a palette and character
but use other seeds. One grass variant has flowers, dirt has damp patches,
and stone is slabs of many sizes: cells around jittered points, of which
only some borders crack (each by its own hash), so cells merge into slabs
rather than cobbles. A crack is a one-texel line, shaded on one side and
lit on the other; slab faces take their tone from broad noise with only a
rare speckle (per-texel tones and cracks shaded on both sides read as camo
in play). `cargo run --release --example texture_sheet -- sheet.ppm` writes
every layer tiled 3×3, which shows repeating motifs at a glance.
Alpha is a height map. `terrain.wgsl` samples them triplanar and:

- keeps them **pixel-art crisp without shimmer**: the sampler is linear, and
  each tap pulls its coordinate to the texel centre except within one screen
  pixel of a texel edge. Up close texels are hard squares with a one-pixel
  antialiased edge; at a texel per pixel and below it is plain trilinear.
  Nearest filtering flipped whole texels as the camera moved (measured: 15×
  more flickering pixels on a slow pan);

- **anti-tiles** them: the ground is cut into patches about 0.8 repeats
  across (smaller than a repeat, so a point one repeat away is nearly
  always in another patch: at 1.3, mid-range views still correlated at the
  repeat), with edges made ragged by a slow warp plus a per-texel jag. Each
  patch hashes to a variant, one of 8 orientations (quarter turns, mirrored
  or not) and a whole-texel offset. The pixel grid holds across patch
  borders, and the gradients are oriented with the coordinates, so mips
  don't seam. Measured on a slow pan, it adds no flicker. Measured on
  top-down shots of grass and of stone (high-passed, then autocorrelated),
  no repeat remains: beyond 20 px the correlation stays under 0.07 for
  grass and 0.034 for stone, where one texture repeat (~87 px) would peak.
  At mid-range (top-down from 60 and 150 units; high-pass
  σ 6 px, then the peak beyond 20 px), patches of 1.3 repeats left a peak
  of 0.24 at the repeat (24 px) over a 0.11 floor, and from 300 units 0.31
  at 12 px over 0.22; at 0.8 every profile is flat at its floor, for stone
  too. In an oblique view over grass (camera 40 units up, strips of rows
  at one depth each, autocorrelated along x), 1.3 peaked at 0.065–0.089 at
  the repeat (17 px far to 38 px near); 0.8 stays at or below 0.039 at
  every depth. A raw tiled texture scores 0.56 at
  its period on the same measure. Flicker on a slow pan is unchanged (0.78%
  of pixels a frame, against 0.82%);
- **height-blends** the materials, so grass tufts stand over dirt instead of
  averaging to mud;
- turns **grass into dirt on steep slopes**, at a noisy threshold;
- adds **macro variation**: broad light/dark patches, with dry grass drifts.
  Its value noise hashes lattice points with the integer hash. The old
  `fract(sin(..))` hash broke every noise in the shader (macro, slope
  threshold, dry drifts, stone regions, patch warp) into hard-edged
  squares tens of units across, some turned by fbm's rotated octave. The
  GPU's `sin` is imprecise at these arguments, and ×43758 magnifies the
  error, so one lattice corner hashed differently from each cell around
  it. Found by eye in a contrast-stretched top-down shot (the
  high-passed autocorrelation above ignores anything that broad), then
  isolated by rendering each noise on its own;
- samples stone at two scales (half and 0.3 of the others': at a fifth, its texels were 5-unit squares
  near the camera),
  height-blended by a slow world-space mask, so a mountainside shows slabs
  of very different sizes instead of one cobbled wall; warm strata bands
  over both;
- adds a **hemisphere fill** (sky blue from above, warm ground bounce from
  below) after Bevy's PBR lighting, so shadowed sides aren't flat grey.

### Caves after dark (`world/light.rs`, `render/light/cave.rs`)

- **Sky light**, after Minecraft's. Each node's buffer gets a breadth-first
  pass: open samples under open sky are 15, and light drops one per sample
  through open space. A node with ground above it starts dark.
  - Each vertex takes the mix of its cell's open corners, packed into the
    normal's w.
  - `terrain.wgsl` scales the ambient light and the hemisphere fill by
    `0.8^(15·(1−l))`. A tunnel is dark a few units in, and a cave mouth
    glows.
- **Lantern and fog.** How enclosed the eye is (the share of a 5×5 grid
  round it whose column in the window has a solid sample above it) blends
  the fog to near black at 6–90 units. The same measure lights a warm
  lantern at the camera. Both ease over about a second, so a small
  overhang barely counts.
- **Torches** (`render/light/torches.rs`): Q leaves one at the cursor (or takes
  back the one there): a stick, a glowing flame and the lantern's light,
  flickering. Only the 24 nearest the camera within 160 units are lit,
  since clustered lighting copes with dozens of point lights, not
  hundreds. Digging takes the torches in the brush; saves keep them.

### Sky

There is no sky dome: the clear colour is the fog's (`app.rs` `FOG`), so far
terrain fades into it without a seam. The sun is fixed (mid-morning,
`app.rs` `SUN`). The dome, the day-night cycle, weather, fireflies and
animals were removed on 2026-12-12 at the user's request; the last version
is at tag `before-sky-weather-removal`.

---

## Performance

Release build, RTX 3050 laptop (`cargo run --release --example isosurface_bench`):

| Case | Time |
|---|---|
| 64³ grass sphere | 1.4 ms |
| 64³ stone sphere (flat-shaded) | 2.4 ms |
| world chunk (mountains / hills) | 1.4 / 0.7 ms |
| 64³ pure noise (worst case) | 41 ms |
| window, 32 chunks | 11 ms (all cores) |
| window generation, 244×124×244 | 25 ms (all cores; was 15 before caves and 8 materials) |
| LOD node, generate + mesh with skirts (level 0 hills, 70 k triangles / deep caves / level 2 / 4) | 25 + 10 / 37 + 10 / 6.6 + 1.3 / 6.7 + 1.3 ms |
| LOD node, sky (known empty from the bounds cache) | 0 (no build) |
| LOD selection, ~700 nodes | 11 µs |
| culling pass, ~700 nodes (graph update, cave walk, sight walk, on the pool) | 1.3–2.8 ms |
| whole view from the valley floor (~700 nodes, 7.9 M triangles) | 0.72 s (all cores) |
| streaming per frame while flying at ~480 units/s | under 0.1 ms typical, 0.8 ms worst |

The mesher is about 4× faster than the dual marching cubes it replaced
(2026-12-07) at the same triangle count.

The demo (release, RTX 3050 laptop, 120 Hz display, under X11:
`WAYLAND_DISPLAY= cargo run --release`) runs at the display's rate. A
window the compositor doesn't show (scripted runs under Wayland, or a blanked screen) is
throttled to 1 fps; that is not the renderer. `ATLAS_NOVSYNC=1`
measures past it. With the streamed world the frame rate is unchanged:
window-only and full LOD measured the same (59 vs 60 fps on a display
held to 60).

Culling saves little frame time on this GPU, where terrain triangles
aren't the bottleneck: at the start, hiding 27% of the triangles takes
the frame from 12.6 to 12.1 ms (`ATLAS_NOVSYNC`), in the valley at
(−400, 500) 5.2 to 5.0 ms. Bevy's experimental GPU occlusion culling
(`ATLAS_GPU_CULL=1`) draws the same picture but made both frames
slower (12.8, 5.7 ms), so it stays off.

Where a wide view's frame goes (2026-12-05, 2560×1440, from 140 up over
forest toward the lowlands, about 6 M triangles drawn; `ATLAS_GPU_TIMES=1`
logs GPU time per pass at the shot). Times vary by up to a third from run
to run on this laptop GPU, so these are the best of three:

| Pass | GPU |
|---|---|
| main opaque pass | 5.9 ms |
| of which the terrain's fragment shader | ~3.2 ms (2.7 with a constant colour) |
| of which its texture sampling (triplanar, anti-tiled, height-blended) | ~1.4 ms |
| of which trees | ~0.3 ms |
| sun shadows (cascades 2 and 3 most) | 2.1 ms |
| depth prepass | 0.9 ms |

2026-12-06, over rock (`ATLAS_VIEW=3200,200,1980,3260,120,2060`; the F1
page shows triangles per LOD level, in view and resident): the terrain
shader now samples the stone scale the region favours first and skips the
other where its weight is provably zero, and likewise skips any material
whose best possible blend height is under the heaviest one's actual height
(screenshots identical within run-to-run noise): main opaque pass 6.9 → 4.3
ms. Shadows went from four cascades to 700 units to three to 450 (the last
cascade draws every level-0 node in reach; fog has taken over by then):
3.15 → 2.1 ms. Frame times on this machine are capped near 60 Hz (the
NVIDIA GPU presents through the Intel one), even with no vsync, so compare
GPU pass times, not frame times.

Lighting costs nothing measurable (the terrain unlit was 5.9 ms too), and
neither does the anti-tiling's noise warp (0.2 ms). The frame is GPU-bound
at 10–14 ms with no single waste in it: what is left to cut would change
the look (shadow distance, texture detail, LOD distances). Two cheaper
far texturings were tried and dropped: past 280 units, sampling only the
dominant projection saved nothing measurable (5.8 against 5.9 ms; far
pixels mostly use one already), and also skipping the anti-tiling there
saved about 0.3 ms, within the noise, for visible repetition on distant
slopes.

---

## Tests

```bash
cargo test
```

- **Mesher** (flying edges):
  - closed shapes (spheres, boxes, a tilted box, hills; grass and stone) are
    watertight and manifold; noise and a diagonal pair are closed and
    consistently wound, where two sheets may touch along an edge;
  - every face and vertex normal points away from the solid;
  - every vertex lies on a grid edge and is used;
  - stone is flat-shaded (face normals, its own copies per triangle) and
    grass smooth (welded);
  - material weights are one-hot and follow the material; grass and stone
    meet in one closed mesh;
  - uniform fields give nothing;
  - the sphere is where it should be (within 0.2 cells);
  - chunked meshing matches whole-field meshing triangle for triangle, to
    1/1024 of a cell.
- **Generator:** a block generated on its own matches the window where
  they overlap; coarse blocks keep a ramp; blocks reported uniform are;
  coarse chunks show the top layer; rock never floats on gentle ground;
  the window is inland.
- **LOD:** level 0 is the window layout; children tile their parent; edits
  find every chunk that reads them; selection tiles space without overlap,
  keeps the window, and coarsens with distance; hysteresis holds a split
  past the threshold; a chunk beside the window sees its edits; a moved
  window is selected and owned; the bounds cache knows the sky is empty;
  swaps never leave a hole or a double.
- **Skirts:** they hang only from open edges, below the surface, on the
  faces asked for; a closed surface gets none; on a mountainside where a
  level-1 node meets level-0 ones (below a high window), rays from the
  camera at the terrain by the nodes' faces all hit a triangle; curtains
  stay inside a wall thinner than they are long; flat ground at step 2
  below the same ground at step 1 shows its surface straight down across the
  seam, not a gap.
- **Trees:** they stand on grass in their own node, on the generator's
  ground; placement repeats exactly, and coarse nodes
  keep the lattice subset; felled trees stay gone; forests thin toward the
  tree line and on steep ground.
- **Saves:** edits, felled trees, torches and the window
  round-trip exactly; truncated, foreign, oversized and other-seed saves
  are refused; writes are atomic.
- **Moving window:** it follows the focus by whole chunks (also far into
  negative coordinates); a moved window's chunks match the chunks built
  outside it, edits included; edits land where they were made; the window changes band with
  hysteresis; a high band's window matches its chunks built outside it;
  coarse blocks see edits on their lattice; the cursor's height-field
  march and patch find the ground past the window.
- **Noise:** deterministic, in range, zero on the lattice, continuous.

---

## Project status

Done:
- Flying-edges marching cubes with flat-shaded stone, smooth grass and
  seamless chunks.
- u16 samples with materials; triplanar, height-blended textures with
  4 variants per material, anti-tiled by ragged patches.
- Saving and loading edits: four slots (F5, F6, F9; on exit and
  on start).
- The cursor digs and builds beyond the window too.
- The editable window follows the camera through the world,
  sideways and between height bands, built in the background (2–3 ms
  swaps). Coarse LOD shows edits too. Edits persist wherever they were
  made.
- A position-pure world generator (regions: lowlands, plains, mountain
  ranges and mesa country tens of km across; massifs, mesas, caves,
  overhangs), LOD chunks streamed around the camera with skirts.
- Continuous editing (dig, build) with remeshing.
- Dark caves with a lantern, and torches you place (saved).
- A noclip camera; the window follows it. (A playable character with
  collision, the procedural sound, the sky with day-night, weather and
  animals were removed; git has them: before commit c32a1c3, tag
  `before-sky-weather-removal`.)
- Edits remesh off the main thread: digging never waits for a mesh.

Not done:
- Water: none. It was removed on 2026-12-07 (the last version is at tag
  `volume-water-removed`); `docs/water-plan.md` is the new plan.

---

## Notes & gotchas

- **Replacing a mesh needs a new `Aabb`.** Bevy computes an entity's
  bounds only when it has none, so swapping `Mesh3d` on an entity keeps
  the old box, and frustum culling drops a mesh that grew past it when the
  old box leaves the view (whole chunks vanishing at some angles).
  Use `stream::replace_mesh`, which inserts the new mesh's box with it.
- **The sign convention is load-bearing.** Density `<= ISO` is empty. Faces
  are wound to face the empty side. Get it backwards and the mesh is
  inside-out, which under back-face culling looks like nothing rendering.
- **Diagonal solid touches along an edge.** The triangle table keeps empty
  corners apart, so solid joins diagonally across an ambiguous face, and
  where it does two sheets can share an edge. The mesh stays closed and
  consistently wound; smooth terrain rarely hits it.
- **`--features dev` and mimalloc.** With Bevy as a dylib, the binary's
  `#[global_allocator]` and the dylib's disagree, and memory freed across
  the boundary aborts with `free(): invalid size`. `main.rs` drops mimalloc
  under `dev`.
- **Low FPS in scripted runs.** Windows launched from a script often run at
  1–4 frames a second. Measured during such a run:
  - the app's threads are idle (0% CPU), and the GPU is at its idle clock;
  - the main thread waits in the event loop, and one thread waits in
    `drm_syncobj_wait` for presentation;
  - vsync off and continuous unfocused updates don't change it.

  So the compositor is presenting the window rarely: GNOME on Wayland does
  that for windows that aren't on screen, without sending an occlusion
  event. The app isn't doing work. The same build runs at full rate when the
  window is visible, so the overlay's number is only meaningful then.
- **Edits must write ramps, not steps.** Brushes use `density_from_distance`;
  a hard step puts every crossing at the edge midpoint and leaves the
  gradient normals nothing to work with.
- **Window-local and world coordinates.** `Terrain` works in
  window-local samples (index 0 at `Terrain::origin()`). `NodeKey`s, the
  `EditStore` and everything drawn are in world coordinates. Convert at
  the boundary: the cursor ray, the brush box, the dirty chunk keys.
- **The window is a cache.** Anything that changes terrain must also go
  into the `EditStore` (`EditStore::record`), or it is lost when the window
  moves. A change to the generator changes every chunk that isn't edited:
  bump the save `VERSION`.
