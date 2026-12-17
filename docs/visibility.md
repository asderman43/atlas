# Visibility: one system, masks from the mesher, unseen caves never built

Design, 2026-12-14. Agreed with the user in conversation; built on the `visibility` branch.

## Why the caves are drawn (measured 2026-12-14)

This is the ticket's view (`ATLAS_VIEW=-12981,24,-16031,-12980,18,-16023`,
fresh world, culling on, wire mode), with the working tree as it is: caves
are carved at every step.

**Resident terrain: 26.0 M triangles.**

| level | resident | in view |
|---|---|---|
| L0 | 6.07 M | 12 k |
| L1 | 5.74 M | 236 k |
| L2 | 4.37 M | 331 k |
| L3 | 5.40 M | 52 k |
| L4 | 2.80 M | 0 |
| L5 | 0.90 M | 0 |

- **Coarse chunks hold most of it.** Levels 1–5 hold 19.2 M triangles, and
  87% of what the camera draws (619 k of 713 k). Most of them are cave
  walls, because today's uncommitted generator change removed
  `CAVE_MAX_STEP` and `DEEP_MAX_STEP`. The comment it deleted warned of
  exactly this: "walls hidden underground, millions of triangles of them".
- **Nothing keeps coarse caves out of memory.** The cave LOD's cold stand-ins
  are level-0 only (`docs/cave-lod.md`).
- **Nothing hides coarse caves except the cave walk, and it can't.**
  - `Rock` is built for level-0 nodes only (`CullData::labelled`), so the
    rock test never sees coarse caves.
  - The horizon test hid nothing here ("0 behind ground"). Its occluders
    are columns solid from the node's floor up, and caves now cut them.
  - The cave walk works by connectivity, and caves open to the surface.
- **Little of the full-detail terrain is in sight.** Round the eye, the
  5×5×5 level-0 chunks hold 3.55 M triangles. Only 4.8% of them are in
  sight in any direction (`examples/tri_census.rs`, exact ray casts). The
  two chunk rows under the ground hold 2.97 M (83%) and have nothing in
  sight.

## Structure: one system

- **`crates/visibility` (`atlas-visibility`)**, pure like the other crates.
  - It holds everything that decides what is built and drawn:
    `occlusion.rs` and `occluder.rs` move out of `atlas-world`, plus the new
    parts below.
  - It depends on voxel, mesh and world (for `NodeKey` and the LOD tree);
    nothing in `atlas-world` uses the occlusion types today.
  - Tests move with the code.
- **`src/visibility/` (`VisibilityPlugin`)**, the game side:
  - the pass on the async pool, applying its results (`RenderLayers`,
    `Visibility`), the stats for the F1 page, and the debug draw mode;
  - what to build: `wanted(key) -> PieceSet`, which `terrain/stream.rs`
    asks before meshing a node.
- **What leaves `terrain/stream.rs`:** `cull_terrain`, `apply_culling`,
  `CullResult`, `CullStats`, `hot`, `frontier`, `culled`, `dark`, the eye
  cells and the cube memory. Stream keeps LOD selection, builds, swaps and
  parts.

## Masks once, from the mesher

**Today one node build binarizes its buffer six times:**

- flying edges' solid rows;
- `fill_spaces` (a `Vec<bool>` per sample and per cell, then a per-cell
  flood fill);
- `Rock::of_buffer` (level 0 only);
- `tops_of` and `roofs_of`, which scan columns;
- `EyeCells`, which fills the eye's node again;
- `triangle_spaces`, which looks up a label per triangle from a 60³ `u16`
  array.

**New:** `atlas-mesh` builds `Masks` once, the solid row of each (y, z) as a
`u64`, which flying edges already does. Every set of cells comes from four
rows by bit operations:

- `a = s[y][z] & s[y+1][z] & s[y][z+1] & s[y+1][z+1]`
- **rock** (all eight corners solid) `= a & a >> 1`
- **empty** is the same on the inverted rows
- **cut** `= !(rock | empty)`, the mesher's cut cells
- **open** `= !rock`

**Regions are labelled in the same pass, by runs:**

- Each row's open cells split into runs (maximal spans).
- A run joins every run it overlaps in the rows below (y−1) and behind
  (z−1). The overlap is one AND of masks, and union-find merges the runs.
- Labels are kept per run, not per cell: a few per row, against 216 k cells.
- Each region gets the six 60×60 face masks today's `Space` has, and the
  pieces it covers.

**The mesher meshes only the cells it is given.** Flying edges takes a
wanted mask per row (the cells of the regions and pieces the chunk wants,
below) and ANDs it into that row's cut cells. The chunk still gets one
mesh; it just leaves out cells nobody has seen. Nothing splits the mesh, so
no triangle needs a region: `triangle_spaces` and the label array go.

**Who reads the masks:**

- spaces, rock (now for **every level**), eye cells, tops and roofs;
- sky light keeps its own BFS, since it needs light levels, not bits, but
  takes its empty test from the rows.

**Checks:**

- The region tests (`open_spaces_follow_the_buffer`,
  `eye_cells_give_the_eye_space`, …) give the same spaces as before.
- `isosurface_bench` measures node build time before and after.

## Unseen caves are never built

**Decisions are per piece; the mesh is per chunk.** A piece is (node,
region, 16-sample block), at every level (16 × step samples a side). It is
only a unit for deciding what to mesh: the chunk's one mesh holds the cells
of the pieces it wants.

**What a build makes, and what it keeps.** The node build task drives it,
not the mesher: `atlas-mesh` stays below the visibility crate and calls
nothing.

1. **Make the masks once:** the buffer's solid rows (64×64 `u64`, 32 KB).
2. **Everything that needs them reads them in the same task:** regions,
   the wanted mask, the mesher, sky light's empty test, rock, tops and
   roofs.
3. **Drop the buffer and the solid rows.**
4. **Keep only what the cull pass reads on every pass**, as the node's
   `NodeVisibility` record:

| kept | size | read by |
|---|---|---|
| rock cells (all corners solid), `u64` rows, with 4³ brick summaries | 28.8 KB + 3.4 KB | rock test |
| regions: six 60×60 face masks each, and the pieces each covers | ~2.9 KB a region | cave walk, the seen test |
| tops and roofs, 4×4 per node | 32 B | horizon, eye-in-open check |
| the box of the chunk's mesh | 24 B | everything |

That is about 35–60 KB a node, about 10–20 MB for ~330 nodes, and its one
mesh. Today only level 0 keeps rock (~93 nodes, 2.7 MB).

A remesh (an edit, or a piece seen for the first time) runs the whole
pipeline again from a new buffer. It replaces the record and the mesh
together, so the cull data always describes the mesh that is drawn.

**A piece is meshed if:**

- **it is surface.** Part of it lies within a margin of the generated ground
  over its footprint, as `BoundsCache::buried` decides for whole nodes
  today. The ground is always built: no holes in it, and ridges still cast
  their shadows.
- **it is in the padding.** The eye's level-0 chunk and the 26 round it
  (`PADDING`, 1 chunk) are built whole. So is every chunk an edit touches,
  with its neighbours. Digging down, the chunk below is there before the
  brush reaches it.
- **it has been seen.** A buried piece counts as seen once the culling
  would draw it: the cave walk reaches its space, and the rock test doesn't
  hide it from the eye.
  - Seen pieces are kept in world space, so they stay seen when the LOD
    changes.
  - They stay seen for the whole session; unloading is future work, below.

**Why seen comes from the culling.**

- Caves open to the surface, so connectivity alone reaches 97–98% of the
  terrain. It can't tell seen caves from unseen ones.
- The rock test is the line-of-sight test already in the code. It never
  hides a visible piece, so nothing you could see is left unbuilt.
- It builds somewhat more than is in sight. Round the ticket's eye it
  would keep 16–26% of the level-0 triangles. Only 7.2% are in parts with
  a triangle truly in sight (`tri_census`).

**Rock at every level.** Every built node has masks now, so `RockMap`
covers coarse leaves too; a coarse cell is 2^L units. Coarse buried pieces
are then tested like level-0 ones. From the surface, nearly all of them
are behind rock.

**Nodes not built yet.**

- **Cold stand-ins stay:** buried level-0 nodes, not generated, counted as
  full rock.
- **A stand-in is generated** (masks first) when a space the walk reaches
  touches one of its faces, at a place the rock test doesn't hide from the
  eye. This replaces the frontier's rule of building two nodes ahead.
- **A newly streamed node** is built with its surface and padding pieces.
  Its buried pieces are tested once its masks are in. Nothing is built just
  to be dropped.
- **Eye in rock** (noclip): the built set stays as it is.

**When a piece is first seen**, its node is rebuilt with it: the buffer is
generated again. The test is conservative, so a piece usually counts as
seen a little before it comes into sight. Moving fast into a cave can still
show it missing for one pass plus one node build.

**Cost.** The rock test already runs each pass. It now also tests the
boxes of unbuilt buried pieces, and coarse leaves have rock. To measure:

- the pass time, 12 ms at the ticket's view today;
- node rebuilds per second on a flight.

## What is drawn

**Whole chunks.** Each chunk's mesh is drawn or not as a whole. Its seam
parts (skirts and patches, one per face, shown only where a neighbour's
level differs) and its tree part stay as they are. Seams are the LOD
mechanism, not culling, and Transvoxel is to replace them.

**The existing tests, which never hide a visible chunk, decide per chunk:**

- **Cave walk:** hides a chunk when it reaches none of the regions its mesh
  holds.
- **Horizon:** per node, as now.
- **Rock** (at every level, since every node has masks): hides a chunk when
  every 8-sample block its mesh touches is hidden. `Blocks` is kept per
  chunk, not per part.
- **No shadow:** a hidden chunk casts none when none of its meshed regions
  is joined to the sky.

**What dropping the parts costs and gains** (measured 2026-12-12):

- Pieces raised terrain entities 4× (840 → 3550) and render-thread p95 by
  0.6–0.8 ms. Today's ticket view draws 6,910 terrain parts.
- What pieces gained: rock could hide the hidden pieces of a chunk that
  shows elsewhere.
- With unseen caves never built, a chunk's mesh is mostly what has been
  seen, so there is less left to hide inside it.

Screenshots with culling on and off must still be identical.

## Debug view

**F7 `cull` mode:** wireframe, each chunk coloured by what hides it.

| colour | meaning |
|---|---|
| grey | drawn |
| red | hidden by the cave walk |
| orange | hidden by the horizon |
| blue | hidden by rock |

**F1 page:**

- resident triangles by level, split into surface and buried pieces;
- pieces seen but not yet built.

## What goes

| goes | replaced by |
|---|---|
| `built_walk`, `cave_frontier`, `TerrainLod::hot`, `HOT_SECS` | stand-ins warmed where the walk reaches them and rock doesn't hide them |
| `fill_spaces`, `FillScratch`, `triangle_spaces`, `Occlusion::labelled`'s per-cell labels | regions from the masks, same spaces |
| the separate fills in `EyeCells::of_buffer`, `Rock::of_buffer`, `tops_of`, `roofs_of` | reads of the masks |
| `split_by_space`'s split by space and 16-sample piece, `PART_MIN`, `PIECE`, `PIECE_MIN`, per-part `Blocks`, the part entities | one ground mesh per chunk, `Blocks` per chunk; seam and tree parts stay |

`ATLAS_ALL_CAVES` stays: it builds every piece, for comparison.

## Order of work (a commit each)

One mesh per chunk came before masks once: with the mesh never split, the
masks need no region per triangle, so nothing is built to be thrown away.

1. **Move, no change.** The crate and the plugin. The tests pass, the F1
   numbers at the ticket's view are the same, and screenshots are
   identical.
2. **One mesh per chunk.** The part split goes, and culling works per
   chunk. Measure terrain entities, render-thread time and GPU memory.
3. **Masks once.** Masks and regions, everything reads them. Spaces are
   the same; node build time is measured.
4. **Unseen caves never built.** The wanted mask in the mesher, the piece
   rule, the padding, rock for coarse nodes, warming stand-ins, rebuilds.
   - Measure resident triangles and memory at the ticket view and on the
     flight.
   - Measure pop-in with `examples/pops`.
5. **The debug view.**

`scripts/perf.py` runs the flight after steps 2 and 4.

## As built

**1. Move (d466d43).** `crates/visibility` and `src/visibility/`
(`Culling`). Same numbers and pixels as before.

**2. One mesh per chunk (87d50f7).** A node draws its ground as one mesh,
one part per face for its seams, and its trees. The ground part lists the
spaces it lies in and is hidden whole.

| ticket view | parts | one mesh |
|---|---|---|
| terrain parts in view | 6,910 | 3,246 |
| triangles hidden by culling | 5.54 M | 5.05 M |
| triangles the camera draws | 650 k | 833 k |

The flight (`scripts/perf.py run`, 5 runs each, bench/vis-one-mesh): GPU
busy 100% in both, so the triangles cost more than the entities saved.

| median | parts | one mesh |
|---|---|---|
| fps | 105.5 | 101.4 (−3.9%) |
| p50 ms | 9.19 | 9.65 |
| p95 ms | 12.31 | 12.90 |
| p99 ms | 19.4 | 20.1 (noise) |
| CPU cores busy | 8.00 | 7.46 |

Step 4 removes most of what a chunk's mesh would have hidden: unseen
caves are no longer in it.

**3. Masks once.** `atlas_mesh::Masks` (one `u64` per sample row) is made
once per build; the mesher, `Regions` (runs + union-find), rock, tops and
roofs read it. `triangle_spaces`, the flood fill, `EyeCells` and their
scratch arrays are gone. Tests check the regions, spaces, tops, roofs and
rock against the old per-cell code on shapes, noise and generated nodes
with caves. Same culling numbers and pixels as step 2.

Node build past the buffer (`isosurface_bench -- build`, 405 nodes, one
thread):

| per node | before | masks once |
|---|---|---|
| mesh | 2.2 ms | 2.2 ms |
| cull data (spaces, tops, roofs, rock) | 3.7 ms | 0.43 ms |
| total | 5.9 ms | 2.6 ms |

**Spaces by samples, walked as a graph (2026-12-17).** Nodes keep their
spaces by samples (`SampleSpaces`: 6-connected empty samples, split where a
diagonal seam seals a cave off), sparsely (`graph::Spaces`), and the pass
walks a `SpaceGraph` of which spaces meet, updated for the nodes that
changed. The design and the bench are in `docs/occluder/packed-spaces.md`;
in the game, at the same screenshots, culling on and off give the same
pixels, and before and after too:

| view | hidden before → after | camera draws | pass |
|---|---|---|---|
| valley | 90 k → 2340 k | 1122 k → 580 k | 49.6 → 34.3 ms |
| spike | 484 k → 1074 k | 2410 k → 2403 k | 61.1 → 55.5 ms |
| down | 465 k → 1055 k | 1658 k → 1561 k | 77.8 → 58.0 ms |
| slope | 1208 k → 2305 k | 1695 k → 1626 k | 44.7 → 33.9 ms |
| on the ground | 3361 k → 4505 k | 743 k → 632 k | 14.6 → 8.4 ms |

## Future work: chunk data storage

The user wants a fuller system for terrain data, after this one:

- **Unloading:** pieces and nodes seen long ago, or far away, leave
  memory. Here seen pieces stay for the whole session.
- **Compression:** resident masks, and meshes that aren't drawn, held
  compressed. Chunks the window leaves are already compressed ahead for
  saves (`ChunkSaves`).
- **Not loading:** what is never needed is never generated or read from a
  save.

It is not part of this design.
