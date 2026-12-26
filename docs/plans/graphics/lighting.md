---
status: proposed
updated: 2026-12-26
---

# Graphics: vertex light and shadows

Part of the [graphics plan](../graphics.md). Other ways: [vertex-lighting](../../research/vertex-lighting.md).
Today: [graphics-baseline](../../research/graphics-baseline.md). Nothing is built.

## Aim

Soft, readable, colourful light in the manner of *Ocarina of Time 3D*: a fixed sun, a plain blue
sky, shadows kept in the corners of triangles. No day or night, no torch, no character. Grass is
left as it is. Overhangs and player builds may be rough at first.

## The idea

Shadows are worked out once, when a chunk is meshed, and stored in its vertices. There is no
shadow map, height map or texture, and no Bevy light.

`colour = texel × (shade colour × a + sun colour × s × facing)`, then haze. `facing` is the
surface's angle to the sun (N·L, from the smooth normal, so edges stay soft).

| term | is | stored in |
|---|---|---|
| `s` | how much sun reaches the vertex, 0 to 1 | `weights2.w`, a byte the shader does not read |
| `a` | sky light × ambient occlusion, with a floor so shade stays readable | `normal.w`, where sky light is now (its sign stays the flat flag) |

The vertex stays 24 bytes. Start with a warm sun `(1.15, 0.95, 0.55)` and a blue shade
`(0.55, 0.62, 0.80)`. With the sun 35 degrees up, flat ground has `facing` 0.577: open flat ground
comes out about `(1.21, 1.17, 1.12)` times its texture, warm, and shade about 0.55 to 0.8, blue. A
slope facing the sun squarely reaches `(1.70, 1.57, 1.35)`. With no tone mapping anything over 1
clips, so trial 2 checks the brightest textures (snow, sand) on such slopes; if they burn out,
lower the sun colour or darken those textures.

The sun moves 3 degrees down, to the direction `(-1, 1, 1)` (35 degrees up): a ray toward it
then goes from sample to sample exactly. The constant moves from `src/app.rs` to `atlas-world`.

## Two tests a vertex: `s` is the product

A mountain exists in the generator whether or not it was ever built. A cliff, arch or tower is
only in the samples. So both are asked.

### 1. Land: would the ground hide the sun?

- Toward the sun a ray rises 1 unit for each step of 1 in `x` and 1 in `z`. So a point is in
  shadow if it is below `C(x, z)`, the largest `height(x − k, z + k) − k` over the sampled steps `k`.
- **`C` must be a pure function of world position**, or two chunks disagree where they meet. So
  nothing is measured from a chunk's or footprint's edge:
  - Diagonals are named by the world's `x + z`, which stays the same toward the sun.
  - **Near, exact:** every column for `k = 1..32`, the same reach for every point (a sliding
    maximum along the diagonal, one pass).
  - **Far:** only heights on a lattice fixed to the world: every 4th diagonal (`x + z` a multiple
    of 4), and along it samples at world multiples of a spacing that grows with the distance
    (about `distance / 16` cells). Between lattice diagonals the two neighbours are blended. It
    stops when no summit (under 720) could still matter, about 700 steps or 1 km.
- About 4,000 near and 2,500 far columns from the generator (`shapes_at`) for a footprint:
  **about 1.5 ms** (*estimated* from the *measured* 215 to 250 ns a column).
- The answer depends only on the footprint and level, not on height. All chunks stacked there and
  their remeshes share it, in a small cache like `ColumnCache` (under 1 KB a footprint).
  **The cache holds untouched land only.**
- Soft edge: from dark 3 units under `C` to lit at `C`. From level 3 the test uses
  `max(y, height)`, as coarse meshes dip under the true ground.
- Caves and ravines lie under the ground beside them, so they come out dark. No sky gate is
  needed on the sun.

### 2. Near: does anything in the chunk hide it?

- The same trick as `sky.rs`, 64 samples at once, on the solid bits in `Masks`. From the top row
  down: `dark(y, z) = (solid(y+1, z+1) | dark(y+1, z+1)) << 1`.
- One shift and one OR a row, 4,096 rows: under 0.05 ms (*estimated*; all of sky light is 0.04 to
  0.08 ms *measured*).
- A vertex takes the share of the open corners of its cell that are not dark, as `Sky::at` does
  for sky light. That softens the edge over a unit or two.
- It finds overhangs, arches, boulders, cliff noise and builds. Rays leaving the chunk count as
  lit: test 1 covers what is outside.

## Ambient occlusion

The solid share of the samples next to the vertex on the normal's side, radius 1, from the
chunk's own buffer (a wider radius would open seams). Faded out by level 2.

## Seams, levels, edits

- **Land test**: a function of world position, so two chunks agree at a shared vertex.
- **Near test**: the chunk on the sunward side of a border sees an overhang that its neighbour
  does not. Trial 3, in phase 0, builds an arch across a border to see it. **Fallback:** the sweep
  takes dark bits fed in on the chunk's `−x`, `+y` and `+z` faces (the sunward ones), worked out
  from the samples beyond them; its cost is timed in the same trial.
- **Levels** sample at other spacings, so far edges shift a little at a swap, under haze.
- **Seam caps and walls** (`caps.rs`): the outline's marks carry `s` beside the light.

**Edits have one reach: 120 units sunward** (120 steps of the diagonal). It holds for all of these:

- **Digging:** a sampled column within 120 that is dug below the generator's height gives the land
  test its new top; beyond 120 the generator's height stands. Which columns are sampled does not
  change, so the answer stays a function of position and edits. A build with such edits works its
  footprint out afresh and does not put it in the cache.
- **Building:** a build raises no column, or the air under a platform would darken. The near test
  handles it: where edited bricks lie within 120 sunward, the sweep runs over their bits first
  and hands the result to the chunk's edge.
- **Remeshing:** the chunks the edit touches, at once, as now. The chunks down-sun of it (down,
  `+x`, `−z`, to 120) wait until the brush rests (about 0.3 s); then the bit sweep runs for them
  first, and only those whose shade changed are remeshed.
- **Test:** a wide hole dug 119 steps sunward of a point changes its shade; one at 121 does not.

## Far chunks on disk

- `s` and `a` are in the vertices and outlines, so a far chunk's shadows are worked out once.
- The cache folder is named by a hash of `crates/world`, `crates/mesh`, `make.rs` and `far.rs`
  ([saves](../../memory/saves.md)), so a change to this code remakes it. A constant in `src/app.rs`
  is not in the hash: hence the move of the sun.
- A far chunk with edits anywhere within that 120 sunward must be neither read from nor written to
  the cache (`TerrainLod::source`). Today only edits inside the chunk are looked for.

## Trees

One light value a tree, not a vertex: both tests at two thirds of its height, stored with the
tree (the far cache too). It tints the merged mesh and the card, from the same phase as the lit
land (phase 2), and later the instance. A tree
standing without its chunk gets the land test alone. Trees shade no ground and no trees at first;
later, ground vertices of levels 0 and 1 can be darkened under each crown when meshed.

## What it costs

| item | cost (*estimated*) |
|---|---|
| land test: generator columns, once a footprint and level | about 1.5 ms |
| land sweep, near sweep, vertex reads | under 0.3 ms a chunk |
| ambient occlusion | 0.2 to 0.6 ms a chunk |
| a chunk build, now 5.4 to 7.8 ms (*measured*, [baseline](../../research/graphics-baseline.md)) | about 1 ms more |
| GPU: two more vertex outputs, about 0.1 ms each | about 0.2 ms a frame |

## Why this and not another

**Alternative: march each vertex to the sun** through the samples, the sun staying at 38.6
degrees; test 1 stays. It costs 2 to 4 ms a chunk (*estimated*) against under 0.05 ms for the
sweep. Take it only if the sun's 3 degrees matter.

## Shortcomings

| shortcoming | mitigation |
|---|---|
| Overhangs shade only as far as their own chunk, edits only 120 units | accepted at first; the fallback above |
| Outside the chunk the ground is the height before rock noise and caves: edges up to 3 units off | soft ramp |
| A thin crest can fall between far steps or between diagonals | finer steps, at cost (trial 1) |
| Slopes nearly in line with the sun may blotch | they are dim anyway; wider ramp (trial 2) |
| The sweep's ray is one sample wide: it can slip through a thin diagonal wall | accepted |
| Edges are as sharp as the vertices are dense: coarse far away | haze; smooth normal |
| Unchanged grass does not darken and may seem to glow in shade | judge from pictures |
| Late chunks are already the open problem; this adds about 1 ms each | the pass mark in trial 4 |

## Tasks

| # | task | check |
|---|---|---|
| 1 | `atlas-world`: sun constant, land test, footprint cache, pure | unit tests: against a brute-force march over heights; neighbouring footprints, asked in any order, give the same `C` on shared columns |
| 2 | `atlas-mesh`: near sweep; `s` into vertices and cap marks | tests: a wall and an overhang shade as a sample march does; `cargo test --workspace` |
| 3 | Terrain shader: `s`, `a`, two colours, then haze ([renderer](renderer.md), stage 4) | screenshots of 5 views; `--gpu-times` |
| 4 | Ambient occlusion | trial 4; equal bytes on shared faces at one level |
| 5 | Edits: dug tops, edit bits, remeshes, far cache rule | the 119 and 121 test; trial 5 |
| 6 | Tree light, standing trees and cards | a forest behind a mountain is dark at every distance |
| 7 | `docs/memory/{rendering,mesher,lod-streaming,saves,foliage}.md` | `python scripts/check_docs.py` |

## Trials (GTX 1060, 1080p, `experiment/...` branches, when coding starts)

| # | what | pass |
|---|---|---|
| 1 | land test against a 1-unit march, 100k surface points at 5 mountain places | 97% within 0.25 of the march; under 2 ms a footprint |
| 2 | pictures: flat land, slopes, a cliff, an arch, a forest, snow and sand facing the sun | no blotches; no burnt-out patches; you call it soft and readable; under 0.3 ms GPU added |
| 3 | in phase 0: shared-face vertices of neighbour chunks on cliffs, caves and an arch built across a border | under 1% differ in `s` by more than 0.25; no step seen; else the fed-in dark bits, timed |
| 4 | `chunk_speed` with shadows and occlusion | under 1.2 ms added a chunk on average |
| 5 | a 40-high tower, saved, loaded, dug away | shadow 57 ± 8 long across chunk borders; same after loading; settled within 0.5 s of the brush resting; while digging on and on, no more late chunks than today |
| 6 | shadow of a mountain out of sight against everything built | `image_diff`: no difference in the shadow |

Open questions (shade under trees, grass staying bright in shadow) are in the
[graphics plan](../graphics.md#questions-for-you).
