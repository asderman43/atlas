---
status: current
updated: 2026-12-26
---

# Graphics baseline: what is there before the graphics plan

Read from the code at `d120034` (`dev` with fast-world) and measured on the GTX 1060 6 GB, 16 GB
RAM. The user wants: per-vertex light with baked sun shadows, instanced trees, dense grass far
out, bushes, 12 tree variants a species, a PS2-era look, a player character with a shadow,
unfiltered textures.

## In short

- **No light at all is drawn.** Terrain, trees and cards are `unlit`; there is no sun entity.
- **Terrain goes missing as a shadow caster because it has no mesh**, not because of view
  distance: a chunk no line from the eye gets to is never built. A shadow map cannot fix that.
  A horizon test on the generator's heights can, and needs at most about 900 units sunward.
- Terrain has one byte a vertex free (`weights2.w`), and 7 bits of weights would do for 8 bytes.
- Trees are merged per chunk and group, 16 bytes a vertex, flat colour. Not instanced.

## 1. How things are lit and drawn now

### Light

- `src/render/light/mod.rs:9` `lit()` is true only with `--experiment lit`. Otherwise terrain
  (`src/render/terrain/material.rs:138`), trees (`src/render/foliage/trees.rs:514`), cards
  (`src/render/foliage/impostors.rs:421`) and torches are `unlit`, ambient is 0 and no
  `DirectionalLight` is spawned (`src/loading.rs:251-273`).
- What is drawn: the texture or vertex colour, then distance fog 260 to 3200
  (`src/app.rs:51`). No caves darkness, no AO, no sun.
- Camera (`src/loading.rs:295-308`): `Msaa::Off`, `DepthPrepass`, far plane 12000, Bevy's
  default tonemapping.
- The sun's direction is fixed, `SUN = (-0.55, 0.62, 0.55)` (`src/app.rs:47`): elevation 38.6
  degrees. The generator uses it for the snow line (`crates/world/src/generator.rs`, `SUNWARD`).

### Terrain

- Flying-edges mesh per chunk, packed (`crates/mesh/src/packed.rs:35-47`):

  | attribute | format | bytes | holds |
  |---|---|---|---|
  | position | `Float32x3` | 12 | chunk-local cells, 0 to 63 |
  | normal | `Snorm8x4` | 4 | smooth normal; w: sky light 1 to 127, negative if flat |
  | weights | `Unorm8x4` | 4 | materials 0 to 3 |
  | weights2 | `Unorm8x4` | 4 | materials 4 to 7 |

  24 bytes a vertex, `u16` indices where they fit, GPU only (`material.rs:36`, `terrain_mesh`). Flat corners
  are welded.
- Shader `assets/shaders/terrain/terrain.wgsl`: one projection a pixel, at most three samples of
  a 2D array (1024² a layer, 8 layers, BC7, mips; 512² with `--texture-quality low`), grass tint
  from a climate map, rock patches, shader-only ores. **The textures are filtered** (linear,
  mipmapped). The user's "unfiltered" is a sampler change in `src/render/terrain/array.rs` and
  the fallback `textures.rs`; nearest at 32 texels a unit with 1024² will alias without mips.
- The vertex shader outputs 13 numbers (`terrain.wgsl:89`, `Varying`); each one more cost about 0.1 ms
  at 1080p ([terrain-texturing](terrain-texturing.md)).

### What could hold baked light

- **`weights2.w` is free now.** The shader reads `weights2.xyz` only (`terrain.wgsl:149`) and
  takes moss as what the others leave. One `u8` a vertex: sun visibility, at no memory cost.
  `crates/mesh/src/chunk/vertices.rs:57-59`, `caps.rs:312-315` write it.
- **Weights are one-hot** (`flying_edges.rs:428-430`, `caps.rs:312`): 8 bytes say one of 8
  materials. Encoding a material index would free about 7 bytes a vertex (colour of light, AO,
  a second sun term).
- `normal.w`: the sign is the flat flag, 7 bits are sky light. The sky light is read only with
  `TERRAIN_LIT`. It can stay as cave light, or be merged with AO.
- Shader output: there is no free number. Either light is worked out in the vertex stage and
  folded into an existing output, or one output is added (about 0.1 ms), or `slope`/`rest` are
  packed.
- Prepasses read position only, with Bevy's shader (`material.rs:97`, `specialize`): new data does not
  touch them.

### Trees, grass, mushrooms

- `crates/world/src/foliage/`: one tree candidate per 6-unit cell (`forest.rs:46`), grass tufts
  on a 1.25-unit grid for level-0 chunks only (`grass.rs:38`), mushrooms on cave floors.
- `src/render/foliage/trees.rs:247-331`: seven kinds made in code from prisms, cones and
  icosahedron blobs, three details by level (full to L1, simple to L3). `add_tuft`
  (`trees.rs:361`): three single triangles.
- Merged mesh per group (trees) or per chunk (grass): position `Float32x3` + colour `Unorm8x4`,
  **16 bytes a vertex** (`trees.rs:395-428`). Colour alpha is sway; 255 marks glow. No normals:
  the shader takes them from derivatives, only when lit (`trees.wgsl`). Baked light can be
  multiplied into the colour at no cost, per tree or per vertex.
- `trees.wgsl`: wind in every pass, grass dithered out 50 to 75 units, canopy dither by the
  camera, level crossfade by `MeshTag`. `cull_mode: None`. Alpha is `Mask`, so the prepass runs
  a fragment shader.
- No transparency or leaf textures anywhere: leaves are opaque blobs.

### Far-tree cards

- From level 4 (`impostors.rs:33`, about 1 km out) a tree is one card. Vertex: position 12 +
  `Float32x4` 16 + `Uint32` 4 = **32 bytes**, four vertices a tree.
- Atlas baked on the CPU at load: 7 kinds x 8 views of 64², albedo and normal, mips, about
  2.4 MB (by arithmetic), RGBA8.
- With 12 variants a kind it would be 672 layers and about 29 MB. Past 256 layers needs the
  adapter's limit (Bevy's default limits take the adapter's; not checked in a run).

### Caves and sky light

- `crates/mesh/src/sky.rs`: per chunk, open samples under open sky are 15, spreading one level
  less per sample, done on 64-bit rows (AVX2 where there is). `open_top` comes from the
  footprint's lowest ground (`src/terrain/stream.rs:921-926`). Per vertex in `normal.w`
  (`chunk/light.rs`).
- Cost: 0.04 to 0.08 ms a chunk ([chunk-speed](chunk-speed.md), "Together"). Almost free.
- Limits: it does not cross chunk edges; "the sky" means straight up, so it knows nothing of the
  sun's direction; a chunk whose top face is under the lowest ground is all dark.
- `crates/world/src/light.rs` is the older per-sample version, out of the game's path.

## 2. Shadow casters: why mountains are missing

### What makes terrain absent from the scene

| cause | where | casts a shadow? |
|---|---|---|
| no line from the eye got to the chunk: a stand-in, no mesh, no samples | `stream.rs` `Built::stand_in`, `src/visibility/sight.rs` (`wants`), `docs/memory/culling.md` | **no, nothing exists** |
| built, then out of sight for `KEEP` 3 s | `sight.rs:58` | no, dropped |
| hidden but still there (`CULLED_LAYER`, trees `HIDDEN_LAYER`) | `src/visibility/mod.rs:219`, `objects.rs:63` | yes: the sun sees both layers (`loading.rs:259`) |
| beyond `lod::VIEW` 3400, over `WORLD_TOP` 720, under root row -1 | `crates/world/src/lod.rs` `select`, `in_view` | no |
| under the ground, split, and no line got to that eighth | `culling.md`, `is_buried` | no |
| not built yet (12 builds at once) | `stream.rs` `IN_FLIGHT` | no |
| level 3 and coarser, or buried | `stream.rs:49,591` `NotShadowCaster` | no, on purpose |
| trees at level 2 and coarser, all cards | `stream.rs:53,639` | no |
| past 450 from the camera | cascades, `loading.rs:266` | nothing is shadowed there |

- Which chunks are built hangs on **what the eye sees**, not on what the sun sees. The far side
  of a mountain, the side the sun is on, is exactly what no line gets to. So a caster is missing
  even when its mountain is in plain sight.
- A shadow map would also change as the player moves, and baked light made from loaded chunks
  would depend on the order of building. Chunks must not be made to depend on their neighbours'
  being there (the generator's purity, `CLAUDE.md`).
- Keeping or building casters for the sun alone would undo the culling.

### What can be known without building

- `WorldGen::shape(x, z)` (`crates/world/src/generator.rs`, `generator/shape.rs`) gives the
  surface height of any column anywhere, with terraces, peaks, meadows and dunes; also rock,
  biome, and where ravines and cave entrances are. `shapes_at` does eight at a time.
  **Cost** (release, AVX2, one thread, measured with a throwaway example over 65536 columns, near
  the start and 2 and 5 km out): `shapes_at` **215 to 250 ns a column**, `shape` alone 1.0 to
  1.2 us a call. By arithmetic from that: a 16 step march for each of 64 x 64 columns of a chunk
  is about 15 ms (more than a whole build now); the same on every fourth column (16 x 16) about
  1 ms. So shadow heights want a coarse grid, shared and cached, not a march per vertex.
- It is **not** the drawn surface: 3D rock noise moves it by up to 3 units on rock, caves,
  ravines and cones are carved later, and a coarse chunk (step 2^L) draws a surface some units
  off. A test against it needs a start offset of about a step, or vertices shadow themselves.
- **Reach needed.** The sun is at 38.6 degrees, so an occluder `h` higher reaches `1.26 h`
  along the ground. With ground from about 20 and summits under 700, **nothing farther than
  about 900 units sunward matters**, toward (-x, +z). That bounds the march, and it does not
  depend on what is loaded or on `VIEW`.
- So: per-vertex sun visibility = march from the vertex toward the sun over `shape().height`,
  with growing steps, on the build's pool; or a horizon height per column (or per coarse cell,
  cached like `ColumnCache`), of which a vertex needs only `vertex.y >= shadow height`. The
  second is one sweep along the sun for a whole chunk footprint and is pure in world position.
- Already kept: `Columns` (the chunk's own heights, `generator.rs`), `BoundsCache` (min and max
  per footprint, `lod.rs`), `Crests` and `Words` in the fan (only of chunks once built:
  `crates/visibility`). Only the generator covers never-built ground.

### Edits, caves, trees

- **Edits**: the heights know none. `EditStore` holds edits as bricks for any chunk
  (`crates/world/src/edits.rs`), `overlay` hands a box of them to a build. A dug hole or a
  built tower shades wrongly by heights alone. An edit would have to raise or lower a per-column
  override, and remesh the chunks up to 900 units away from the sun (down-sun), not only its own.
- **Caves and overhangs**: a vertex under `shape().height` reads as shadowed, which is right
  for caves and wrong for ravine floors, entrances and overhangs. Sky light (above) still says
  where a cave is open.
- **Trees' shadows on the ground** need the trees of neighbouring chunks: `foliage::reaching`
  (`foliage/rim.rs`) finds them without building, from a few columns. Terrain vertices are 1
  unit apart at level 0, 2^L beyond: a tree's shadow disappears into the vertices past level 1.
- **Character**: not terrain-baked. A blob or one projected shadow, or a small shadow map for
  it alone, as Halo CE's characters have.

## 3. The old lit path and the removed character

### `--experiment lit`

- Spawns one `DirectionalLight` 10000 lux, 2 cascades to 450 (first 30), 1024² maps,
  `Hardware2x2` filter, ambient 900 (`loading.rs:251-317`); `fullshadows` gives 3 cascades and
  2048².
- Terrain: Bevy's PBR plus a hemisphere fill and sky light on Minecraft's curve
  (`terrain.wgsl` `lit`), per pixel. Lantern and cave fog (`render/light/cave.rs`), torches as
  point lights (`torches.rs`, 24 lit).
- It is per-pixel PBR, not the look asked for. Its cost is in the numbers below; on the RTX 3050
  laptop the cascades were 2.8 to 3.4 ms ([frame-pacing](frame-pacing.md)).

### The character

Removed in `c32a1c3` ([decision](../decisions/2026-12-07-no-character-or-sound.md)); see
`git show c32a1c3^:<path>`.

| file | holds | reuse |
|---|---|---|
| `src/voxel_terrain/player.rs` (273 lines) | capsule 0.4 x 1.8, walk 5, run 9, jump, gravity, substeps, ground at 50 degrees, waits for ground | the movement, nearly as is |
| `src/voxel_terrain/world/collide.rs` (290) | `TriCollider`: a chunk's triangles in 4-unit cells, `resolve_capsule`; pure | yes, but terrain meshes are GPU-only now and built as `Packed`: it must be fed from the packed positions in the build task, or collide with the window's samples instead |
| `character.md`, in that commit's `docs/` | design | as reference |
| the body | a Bevy capsule with a box visor | nothing: no model, no animation |

It used `bevy_panorbit_camera` 0.26 for the third-person camera; that is gone from
`Cargo.toml`. Bevy 0.16's glTF loading and animation would be new here.

## 4. Numbers

### From earlier research (other views, for reference)

- Terrain main pass 0.4 to 1.3 ms at 1080p on this card ([terrain-texturing](terrain-texturing.md)).
- A forest flight: median 2.9 to 3.1 ms, p99 9 to 10, worst 38 to 98
  ([object-visibility](object-visibility.md), "In the game").
- A build takes 5.4 to 7.8 ms a chunk ([chunk-speed](chunk-speed.md)).

### Measured 2026-12-26

Release build of `d120034`, 1920x1080, `--fresh --vsync off --fps-cap 0 --gpu-times`, shot after
25 s, camera still. **One run a setup** (the unlit ones two): GPU times of the least frame of 120.
The first run of each unlit and lit view was made without the machine's GPU lock, so another
session may have run beside it; the second unlit and the no-trees runs held it.
Pictures and logs (`*.err`) are in `data/graphics-baseline/` (not in git).

| view | `--view` |
|---|---|
| meadow | `-48,31,0,0,25,-40` |
| forest (eye in the canopies) | `130,38,130,190,30,190` |
| vista (peak of 600, 1.1 km) | `2860,230,2976,3960,330,2976` |

| | meadow | forest | vista |
|---|---|---|---|
| frame, ms (two runs) | 2.6, 3.1 | 2.8, 3.0 | 2.5, 3.0 |
| GPU main pass, ms | 0.67 to 0.68 | 0.69 to 0.70 | 0.60 |
| GPU depth prepass, ms | 0.26 to 0.27 | 0.36 | 0.22 to 0.23 |
| terrain triangles drawn by the camera, k | 580 | 542 | 787 |
| terrain triangles in shown chunks, k (hidden of them) | 3429 (1111) | 3170 (1559) | 7493 (464) |
| terrain parts drawn (entities) | 396 | 347 | 462 |
| tree triangles, k / meshes / MB | 414 / 587 / 8.2 | 516 / 666 / 9.7 | 149 / 467 / 3.9 |
| of them hidden, k / meshes | 136 / 133 | 128 / 219 | 1 / 20 |
| grass triangles, k / MB | 151 / 7.7 | 132 / 6.7 | 35 / 1.3 |
| KB kept of all chunks for culling | 818 | 802 | 1607 |
| no trees or grass: frame, main, prepass, ms | 2.2, 0.52, 0.15 | 3.1, 0.71, 0.14 | 2.9, 0.59, 0.22 |
| lit: frame, ms | 3.0 | 3.4 | 3.0 |
| lit: main / cascade 0 / cascade 1 / prepass, ms | 1.64 / 0.03 / 0.45 / 0.27 | 1.54 / 0.20 / 0.52 / 0.36 | 1.15 / 0.00 / 0.65 / 0.23 |

- **The GPU has much room**: the timed passes are about 1 ms of a 12.5 ms frame. Frame time is
  mostly the CPU's and the presenting. The old light costs about 1.5 ms of GPU more.
- Trees and grass cost about 0.3 ms of GPU in the meadow, 0.2 in the forest (almost all
  prepass), nothing in the vista. Opaque blobs, no leaf textures: no guide to alpha leaves.
- **Process memory**: peak working set 0.5 GB, private 1.1 to 1.4 GB. Video memory of the whole
  card went from about 440 MB idle to 850 to 1070 MB with the game (two later readings of 2 GB
  had other programs running).
- **Draw calls were not measured.** Vulkan and "GPU preprocessing is fully supported": meshes
  sharing a material are multi-drawn, so the entity counts above are not calls.
- Seen in the pictures: unlit, the far mountain is one flat grey with no form (`vista.png`); lit,
  its facets show (`vista-lit.png`). Both have dark green patches on the rock faces (not looked
  into). In the forest view canopies are a few very large flat faces.
- Not measured: flights, heavy forest from above, streaming spikes, DX12.

## 5. What a graphics plan must respect

- **Streaming is the ground rule**: what is out of sight is not there (`culling.md`). Light,
  shadows and grass must be functions of world position and the chunk's own data.
- **Pure generator, `APRON`, `EditStore`** (`CLAUDE.md`). Baked light that reads farther than
  the apron must come from the generator or be allowed to differ at seams. Seam caps
  (`crates/mesh/src/caps.rs`) need the same light as the chunk, or they show.
- **Vertex budget**: terrain 24 bytes, 13 shader outputs; one output about 0.1 ms at 1080p.
  Far off there are as many vertices as pixels.
- **Frame**: 80 fps cap by default (12.5 ms), native resolution (the user refused a render
  scale: [frame-pacing](frame-pacing.md)). The prepass pays for itself on terrain.
- **Build time**: 5.4 to 7.8 ms a chunk on the pool ([chunk-speed](chunk-speed.md)), and late
  chunks are already the open problem. Baking must add little; never block the frame.
- **Texture memory**: 12.8 MB now (4.5 low), 6 GB card. Not a limit for leaf or character
  textures; BC7 is there (`bc7.rs`), alpha mips must keep coverage (`impostors.rs` `halve`).
- **Draw calls**: Vulkan multi-draws what shares a pipeline, material and buffers; DX12 does
  not ([objects-drawing](objects-drawing.md)).
- **Instanced trees** ([objects-drawing](objects-drawing.md) advised against): each entity
  costs CPU a frame and a few hundred bytes; `MeshTag` is taken by the crossfade; lean is a
  shear, tint, dryness and autumn differ per tree; culling groups trees by chunks touched, and
  an instance per tree replaces that grouping. Instancing pays when a tree has many triangles,
  which higher-poly variants would: then a variant's mesh is stored once.
- **Alpha-tested leaves** without MSAA shimmer, run a fragment shader in prepass and shadows,
  and lose early depth. Overdraw, not triangles, will be the cost in forests.
- **Tree size**: `Kind::Tree.reach()` and `TALL`, `WIDE` in `foliage/rim.rs` bound every
  variant; a larger one goes missing. Tests hold it.
- **Removed on the user's request**: water, sky, weather, day and night. A fixed sun is what
  makes baked shadows possible.
- **Art direction** (`docs/design/art-direction.md`) says Ocarina of Time 3D near and Breath of
  the Wild far; a PS2-era look replaces the first and needs the file changed.
- **Memory on Windows**: no cage (`systemd-run`); run one game at a time and watch it.
