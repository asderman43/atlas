---
status: proposed
updated: 2026-12-26
---

# Graphics: vertex light and shadows

Part of the [graphics plan](../graphics.md); other ways in [vertex-lighting](../../research/vertex-lighting.md). Nothing is built.

## Aim and idea

Soft, readable, colourful light as in *Ocarina of Time 3D*: a fixed sun, a plain blue sky. No
day or night, torch or character; grass stays as it is; overhangs and builds may be rough.

Light is stored in the vertices, the old way: worked out when a chunk is meshed, and after an
edit worked out again and written over, without meshing. No shadow map, height map or texture,
no Bevy light.

`colour = texel × (shade colour × a + sun colour × s × facing)`, then haze. `facing` is N·L from
the smooth normal.

| term | is | stored in (the vertex stays 24 bytes) |
|---|---|---|
| `s` | how much sun reaches the vertex, 0 to 1 | `weights2.w`, a byte the shader does not read |
| `a` | sky light × ambient occlusion, with a floor | `normal.w`, where sky light is (its sign stays the flat flag) |

Start with a warm sun `(1.15, 0.95, 0.55)` and a blue shade `(0.55, 0.62, 0.80)`: flat ground
comes out about `(1.21, 1.17, 1.12)` times its texture, a slope facing the sun `(1.70, 1.57,
1.35)`. Anything over 1 clips, so trial 2 checks snow and sand.

The sun moves 3 degrees down, to `(-1, 1, 1)` (35 degrees up), so that a ray toward it goes from
sample to sample exactly. The constant moves from `src/app.rs` to `atlas-world`.

## Two tests a vertex: `s` is the product

A mountain is in the generator whether or not it was built; a cliff, arch or tower only in the
samples. So both are asked.

**1. Land.** A point is in shadow below `C(x, z)`, the largest `height(x − k, z + k) − k` over the
sampled steps `k` toward the sun.

- **`C` is a pure function of world position**, or chunks disagree. Diagonals are named by the
  world's `x + z`. Near, every column for `k = 1..32` (one sliding maximum). Far, only a lattice
  fixed to the world: every 4th diagonal, samples at world multiples of about `distance / 16`,
  neighbours blended, until no summit (under 720) could matter, about 1 km.
- About 6,500 columns (`shapes_at`) a footprint: **about 1.5 ms** (*estimated* from the *measured*
  215 to 250 ns a column). It does not depend on height, so stacked chunks share it, in a cache
  like `ColumnCache` (under 1 KB a footprint) that holds untouched land only.
- Soft edge: dark 3 units under `C`, lit at `C`. From level 3 the test uses `max(y, height)`, as
  coarse meshes dip under the true ground. Caves and ravines come out dark.

**2. Near.** `sky.rs`'s trick on the solid bits in `Masks`, from the top row down:
`dark(y, z) = (solid(y+1, z+1) | dark(y+1, z+1)) << 1`.

- 4,096 rows of one shift and one OR: under 0.05 ms (*estimated*; all of sky light is 0.04 to
  0.08 ms *measured*).
- A vertex takes the share of its cell's open corners that are not dark, as `Sky::at` does.
- It finds overhangs, arches, boulders and builds. Rays leaving the chunk count as lit: test 1
  covers what is outside.

## Ambient occlusion and seams

- **Occlusion:** the solid share of the samples next to the vertex on the normal's side, radius 1,
  from the chunk's own buffer (wider would open seams). Faded out by level 2.
- **Land test:** of world position, so two chunks agree at a shared vertex.
- **Near test:** the chunk on the sunward side of a border sees an overhang its neighbour does
  not. Trial 3, in phase 0, builds an arch across a border. **Fallback:** feed dark bits in on the
  `−x`, `+y` and `+z` faces from the samples beyond; timed in the same trial.
- **Levels** shift far edges a little at a swap. **Caps** (`caps.rs`): marks carry `s` too.

**Edits have one reach: 120 units sunward** (120 steps of the diagonal):

- **Digging:** a sampled column within 120 that is dug below the generator's height gives the land
  test its new top; beyond, the generator's height stands. Which columns are sampled does not
  change. Such a footprint is worked out afresh, not cached.
- **Building:** a build raises no column, or the air under a platform would darken. Where edited
  bricks lie within 120 sunward, the near sweep runs over their bits first and hands the result to
  the chunk's edge.

## Relighting after an edit, without meshing

Chunks whose ground the edit changed are remeshed, as today. Chunks down-sun of it (down, `+x`,
`−z`, to 120) keep their ground, sky light and occlusion: only `s` can differ.

1. In the background, run the two tests again at their vertex positions.
2. If a byte changed, write `s` into the kept copy of the vertices (and the cap marks).
3. A render-world system writes that copy over the chunk's place in Bevy's shared vertex buffer
   (`MeshAllocator::mesh_vertex_slice`, `write_buffer`; read in Bevy 0.20.1, *not tried*). No
   mesher, no indices. A chunk not yet uploaded is tried next frame.

**Kept in main memory, levels 0 and 1 only** (*estimated*, about 10,000 vertices a chunk): the 24
bytes of each vertex, as `s` sits between other data and the chunk's range is written whole (240 KB
a chunk), and the solid bits (32 KB). A few hundred chunks: **50 to 100 MB**; no more video memory.

- About 0.3 ms of a worker and a 240 KB upload a chunk (*estimated*). One relight a chunk at a
  time; further edits gather for the next.
- **Order:** each chunk notes the edit count (`EditStore::stamp`) its light saw. A newer edit in
  its sunward box queues a relight, also for a build finishing after it. A remesh drops a relight
  under way. A chunk built later reads the edit bits itself.
- **Trees:** the chunk's tree mesh is remade from its tree list.
- **If the copy is too dear:** keep positions only (6 bytes a vertex), a compute shader putting in
  `s`. **If writing Bevy's buffer fails:** `s` in a list beside each mesh
  ([light updates](../../research/light-updates.md), a). Placed lamps (not asked for) fit this path.

## Far chunks on disk and trees

- A far chunk's shadows are worked out once. Only level 4 and up is on disk; none is relit.
- The cache folder is named by a hash of `crates/world`, `crates/mesh`, `make.rs` and `far.rs`
  ([saves](../../memory/saves.md)). `src/app.rs` is not in it: hence the move of the sun.
- A far chunk with edits within that 120 sunward is neither read from nor written to the cache
  (`TerrainLod::source`; today only edits inside the chunk count).
- **Trees:** one light value a tree, both tests at two thirds of its height, stored with the tree.
  It tints mesh and card. A tree without its chunk gets the land test. No tree shade on ground.

## What it costs (*estimated*)

A chunk build (5.4 to 7.8 ms, *measured*, [baseline](../../research/graphics-baseline.md)) takes
about 1 ms more: land sweep, near sweep and vertex reads under 0.3, occlusion 0.2 to 0.6, and the
land test's columns about 1.5 once a footprint and level. A relight is about 0.3 ms a chunk. The
GPU pays two more vertex outputs, about 0.2 ms a frame.

**Alternative for test 2:** march each vertex to the sun, which stays at 38.6 degrees: 2 to 4 ms a
chunk against under 0.05 ms.

## Shortcomings (open questions: [graphics plan](../graphics.md#questions-for-you))

| shortcoming | mitigation |
|---|---|
| Overhangs shade only as far as their chunk, edits 120 units | accepted at first; the fallbacks |
| Level 2 and coarser are not relit until built again; grass may seem to glow in shade | far off; judge from pictures |
| Outside the chunk the ground lacks rock noise and caves: edges up to 3 units off | soft ramp |
| A thin crest can fall between far steps | finer steps (trial 1) |
| Slopes in line with the sun may blotch; a thin diagonal wall lets a ray through | dim anyway; wider ramp |

## Tasks

| # | task | check |
|---|---|---|
| 1 | `atlas-world`: sun constant, land test, footprint cache, pure | unit tests: against a brute-force march over heights; neighbouring footprints, asked in any order, give the same `C` on shared columns |
| 2 | `atlas-mesh`: near sweep; `s` into vertices and cap marks | tests: a wall and an overhang shade as a sample march does; `cargo test --workspace` |
| 3 | Terrain shader: `s`, `a`, two colours, then haze ([renderer](renderer.md), stage 4) | screenshots of 5 views; `--gpu-times` |
| 4 | Ambient occlusion | trial 4; equal bytes on shared faces at one level |
| 5a | Edits: dug tops, edit bits, far cache rule | a hole dug 119 steps sunward changes a point's shade, at 121 not |
| 5b | Relight: kept vertices and solid bits, edit stamps, write into the vertex buffer | a relit chunk's bytes equal a fresh build's after the same edits, in any order; trials 5 and 7 |
| 6 | Tree light, standing trees and cards | a forest behind a mountain is dark at every distance |
| 7 | `docs/memory/{rendering,mesher,lod-streaming,saves,foliage}.md` | `python scripts/check_docs.py` |

## Trials (GTX 1060, 1080p, `experiment/...` branches, when coding starts)

| # | what | pass |
|---|---|---|
| 1 | land test against a 1-unit march, 100k surface points at 5 mountain places | 97% within 0.25 of the march; under 2 ms a footprint |
| 2 | pictures: flat land, slopes, a cliff, an arch, a forest, snow and sand facing the sun | no blotches; no burnt-out patches; you call it soft and readable; under 0.3 ms GPU added |
| 3 | in phase 0: shared-face vertices of neighbour chunks on cliffs, caves and an arch built across a border | under 1% differ in `s` by more than 0.25; no step seen; else the fed-in dark bits, timed |
| 4 | `chunk_speed` with shadows and occlusion | under 1.2 ms added a chunk on average |
| 5 | a 40-high tower, saved, loaded, dug away | shadow 57 ± 8 long across chunk borders; same after loading; on screen within 0.1 s; while digging on and on, no more late chunks than today |
| 6 | shadow of a mountain out of sight against everything built | `image_diff`: no difference in the shadow |
| 7 | in phase 0: relight by writing into the vertex buffer, Vulkan and DX12 | under 1 ms a chunk; the mesher runs only for chunks whose samples changed (counted); picture equals a fresh start; kept memory under 100 MB |
