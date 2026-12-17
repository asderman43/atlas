# Culling: drawing only what can be seen

Agreed and built 2026-12-04 (options B and C, with the shadow layer; A is
a flag for comparison). Two bugs came first; they are fixed (below).

## The two bugs (fixed)

- **Chunks vanishing at some angles.** Bevy computes an entity's
  `Aabb` only when it has none. Edits and rebuilds
  swapped `Mesh3d` on an existing entity and kept the *old* box, so frustum
  culling dropped a mesh that had outgrown it as soon as the stale box left
  the view. Fix: `stream::replace_mesh` inserts the new mesh's box with the
  mesh (or removes it for an empty one). It is used for terrain installs.
- **Nothing below y = 2 beyond the window.** LOD roots existed only at y
  index 0, which owns cells from y = 2 up, so a pit dug, or a cave floor
  generated, under y = 2 showed only inside the window. Fix: a second
  root row at y index −1. Nothing is generated below `GROUND_FLOOR` (4 then;
  −124 since the deeper world, `docs/caves-and-mountains.md`),
  which a test checks over 80 km, so a node owning nothing above it is
  solid rock with no surface: `lod::below_ground` skips it unbuilt. The
  startup build stays at 0.37 s (it was 0.68 s before that rule).

## Where the triangles are

At the start, the whole view is 1309 nodes and **2.83 M triangles**. A
level-0 chunk of hills is about 33 k. The window (32 chunks) and its
level-0 ring account for most of the total. Shadow cascades draw the near
levels again. Today the only culling is Bevy's frustum test per node.

The first step of any of the options below is to **measure**: count the
triangles submitted each frame (and GPU frame time) with and without
culling, from fixed views: in a valley, on a ridge, in a cave, and above the
clouds.

## Option A: Bevy's GPU occlusion culling (baseline experiment)

Bevy 0.16 has experimental two-phase occlusion culling. You add
`OcclusionCulling` to a camera that has a `DepthPrepass`, which ours
already has. Last frame's depth pyramid is used to test each mesh's box. A
second pass then catches anything newly disoccluded.

- **For:** one component. It is general: mountains, caves and edits all
  work, because it uses the real depth.
- **Against:**
  - It is marked experimental, with rare wrong culls.
  - It only works with Bevy's GPU-driven path, and it culls whole meshes (our nodes).
  - It does nothing for shadows, nor for the CPU side of submitting draws.
  - It is not the chunk-data method you asked for.
- **Use:** as the baseline the chunk-data culling is measured against.

## Option B: cave culling from chunk connectivity (the main proposal, 1/2)

This is Minecraft's "advanced cave culling" (Tommaso Checchi, MCPE 0.9),
adapted to our LOD nodes.

- **Per node, at build time** (in the same pool task as the mesh), the
  node's open space is flood-filled. The result is which of its 6 faces can
  see each other through it: a 15-bit set of face pairs.
  - A cell counts as open if any of its corners is empty. That is
    conservative, since a surface cell is open.
  - To keep the fill cheap, it runs on 2×2×2 blocks of cells (30³ per
    node). A block is open if any cell in it is.
  - Sky nodes the `BoundsCache` knows are empty connect everything, with no
    fill. Solid nodes (below the ground, or with no open cell) connect
    nothing.
  - Edits recompute it with the remesh.
- **Per frame** (or whenever the camera crosses a node or the view turns
  far enough), a breadth-first walk starts at the node holding the camera:
  - The walk leaves a node through face G only if G is connected to the
    face it came in through.
  - It never steps in a direction opposite to one it has already taken
    (Tommo's rule, which keeps the walk from wrapping round behind walls).
  - Every node it reaches must also pass the frustum test.
  - Neighbours across a face are the resident nodes touching it. With mixed
    levels these can be one larger node or several smaller ones. A lookup
    from position to resident node, kept by the stream, finds them.
- **What it saves:** underground, almost everything: from a cave, the
  surface world is unreachable except through openings. From the surface,
  it saves the cave nodes under the ground whose meshes exist but can't be
  seen (their insides). It does **not** cull valleys behind a mountain: the
  sky over the mountain connects everything. That is option C's job.
- **Known flaw:** it under-culls (it is conservative, never wrong) in long
  winding caves. Sodium's angle refinement (a face reached only at a
  grazing angle can't see the opposite face) is a later improvement if
  needed.

## Option C: horizon culling from chunk heights (the main proposal, 2/2)

This is for mountains in the way, following "occlusion horizons" (Downs,
Möller and Séquin, 2001), which suits terrain that is mostly a height
field.

- **Per node, at build time:** 4×4 **occluder boxes** over its footprint.
  Each box's top is the lowest height up to which every column in that
  sixteenth is solid from the node's floor. That height comes from the
  buffer, so caves and edits are respected: a column with a tunnel only
  counts up to the tunnel.
- **Per update:**
  1. A horizon around the camera: 1024 azimuth sectors, each holding the
     highest elevation (slope) seen so far.
  2. Nodes are taken nearest first.
  3. A node is **hidden** when its box top, at its nearest distance, is
     below the horizon in every sector it spans.
  4. Then its occluder boxes raise the horizon, each at its farthest
     distance (conservative both ways).
  5. Only occluders entirely nearer than a node can hide it, and the
     distance order guarantees that.
- **What it saves:** in a valley or a canyon, everything behind the
  ridges. That is the case you described, and at our LOD, with the camera
  near the ground, most of the 3.4 km view is behind something. From a
  peak it saves little, which is fine, because there the far terrain really
  is visible.
- **Cost:** about 1300 nodes × 16 boxes, sector ranges only, on the CPU:
  well under a millisecond. It doesn't need to run every frame; rerun it
  when the camera has moved or turned past a small threshold, with a margin
  on the elevations so nothing pops in.

B and C combine. A node is drawn only if the cave walk reaches it **and**
the horizon doesn't hide it. B handles being underground, C handles being on
the surface.

## How culled nodes are hidden: shadows

A culled node must still cast shadows: a ridge's shadow falls into the
valley you're looking at. So culled nodes are not set to
`Visibility::Hidden`. Instead they move to a `RenderLayers` layer the camera
doesn't render but the sun does. This needs checking in Bevy 0.16 (lights
take `RenderLayers` for their shadow casters). Nodes underground that the
cave walk culls can skip shadows too, since the ground above shadows them
anyway.

## Smaller wins (later)

- **Finer meshes:** split each level-0 node's mesh into its 8 octants
  (30³). Frustum culling and both options above then work on 4 k-triangle
  pieces instead of 33 k.
- **Back-facing pieces:** store a normal cone per piece and skip a piece
  whose triangles all face away from the camera, such as a cliff seen from
  behind.
- **Shadow casters:** limit the far cascades to coarse nodes. Level 3 and
  up already cast none.

## Tests

- **Connectivity:**
  - a hollow box connects all faces;
  - a solid one connects none;
  - a tunnel along x connects only −x and +x;
  - a node over a cave matches a brute-force ray test.
- **The walk:**
  - from inside a sealed cave, nothing outside is drawn;
  - with an opening, the nodes seen through it are drawn.
- **The horizon:**
  - a ridge between the camera and a valley hides the valley;
  - raising the camera over the ridge shows it again;
  - no node hidden by C is visible by ray-casting the real meshes from
    sampled cameras: the same ray caster as the skirt seam test.

## Order of work

1. Measure, then try A to get a baseline.
2. Build C, the biggest saving for a surface world.
3. Build B, for caves.
4. Add the shadow layer.
5. Then the finer meshes, if the numbers still call for them.

## As built

- `visibility/occlusion.rs` (`atlas-visibility`; `world/occlusion.rs` until 2026-12-14): `Occlusion` (spaces, tops), `CullData`, `Tree`
  (the selection's split set and leaves: leaf at a point, leaves in a box),
  `cave_walk`, `sky_spaces`, `horizon_hidden`, `built_walk`,
  `cave_frontier`. Eight tests, including a brute-force ray check that a
  node the horizon hides is really out of sight.
- The open-space fill is per cell (`CELLS`, 60 a side; the first build used
  2³ blocks, 30³ per node); occluder boxes 4×4
  per node; 360 sectors; 8 floor buckets (−∞, 8, 16, 32, 64, 128, 256,
  512). A box's floor is extended down through leaves solid under its
  footprint; leaves solid to the bottom of the world are memoised
  (`deep`), and a whole node over them skips the per-box search.
- Margin: `SLOPE_MARGIN` 0.01 plus `2·EYE_SLACK / distance`, since the pass
  reruns only after the eye moves `EYE_SLACK` (0.25).
- `visibility::cull_terrain` (`src/visibility/`), after `stream_terrain`: copies the tree and the
  cull data, runs both on the async pool, applies the result when it lands
  to the nodes then drawn (a node it didn't know stays drawn). C toggles it.
- **Measured** (`isosurface_bench -- culling`, demo HUD): cave walk 0.7 ms,
  horizon 1.2–2.2 ms. It hides 16–31% of 2.9 M triangles near the ground,
  95% from a sealed cave, nothing from 300 up. The frame gains 3–4% here
  (12.6 → 12.1 ms near the start): the GPU isn't triangle-bound.
  Option A (`ATLAS_GPU_CULL=1`) renders the same but costs 0.2–0.6 ms.
- **Open spaces (2026-12-04, with the caves).** Face-pair links hid almost
  nothing once caves filled the ground: a cave shares its 60-cell node with
  the ground above it, which linked everything. Now each node keeps its
  separate open spaces, each with a 60×60 bitmask per face of where it
  touches, and its mesh is split into one child entity per space of 1500+
  triangles. The walk goes space to space where face masks overlap, from
  the space the eye is in. In the valley view (13.4 M triangles with caves)
  it hides 74%, against 10% with face links; the frame went from 13.1 to
  9.7 ms. Hidden parts of spaces no open path joins to the sky
  (`sky_spaces`) cast no shadow either. Bevy's GPU culling (option A) still
  changes nothing here.

See also `docs/cave-lod.md`: the cave walk also decides which cave nodes are built at all (`built_walk`, `cave_frontier`).

Since 2026-12-17 the spaces are by samples, not cells, and the game walks
them as a graph worked out when nodes change (`docs/visibility.md`, "As
built"; `docs/occluder/packed-spaces.md`).

## Occlusion by rock (2026-12-12)

**Problem.** The cave walk works per open space, and a space is often a
whole cave system: once the eye's space reaches a cave through any
opening, every wall of that cave is drawn, however much rock lies
between. At the spike spot of the flight (eye −795,131,−194) the 5×5×5
level-0 nodes round the eye hold 1.8 M triangles. Exact ray casts from
the eye reach only 10% of them, yet the walk and horizon leave most of
them drawn. A ceiling for per-part culling there is 69% of triangles
(77% with 30-cell parts, 84% with 15-cell parts).

**Literature** (two research passes). Graph cave culling, as in Minecraft's
chunk visibility graph or Sodium's, has the same flaw: connectivity says
nothing about how much rock is in the way. Engines that solve it test
against occluders in a depth buffer: Umbra (cells and portals baked
offline), Intel's Masked Software Occlusion Culling (a coarse CPU
depth buffer of occluder triangles), and voxel games that rasterise solid
blocks into one. Bevy's GPU occlusion culling (option A) is slower here.
Mesh simplification (meshoptimizer with locked borders) would change
vertices, which this project doesn't allow.

**Design** (`visibility/occluder.rs`).
- `Rock`: per level-0 node, a bitset of its cells with all eight corners
  solid, plus 4³-brick summaries (air, some, full). Such a cell holds no
  surface and lies on the solid side of it, so a line of sight that
  reaches one has already met a drawn triangle. Stand-ins (cold buried
  nodes) count as full rock: they draw nothing and are under the surface.
- `DepthCube`: six axis-aligned faces of 128² pixels round the eye. A
  pixel is blocked at depth t when its footprint on the layer plane at t
  lies wholly in rock cells. Pixels are marched lazily, only as deep as a
  test needs, and memoised. Air is skipped: a failed rock test returns an
  air box, and layers are skipped by doubling while the footprint still
  meets it. A pyramid of 5 levels (8..128 pixels a side): a blocked coarse
  pixel answers for all its children. Occlusion depends only on where the
  eye is, so turning never makes an answer wrong.
- `Blocks`: each part records the 8-sample blocks its triangles touch (512
  bits). A part is hidden only if every block is hidden in every face it
  shows in.
- Eye motion: an answer must hold while the pass is in flight and a few
  frames after. Footprints are grown by a box of eye moves (`moves`), and
  tested blocks by the opposite box, which equals testing from every eye in
  it. The box is long along the eye's smoothed velocity (pass time plus 4
  frames, a quarter further) and `EYE_SLACK` plus 15% of that across. Each
  frame `occlusion_holds` checks the eye is still in the box and every rock
  the pass used is still drawn unchanged; if not, the rock occlusion is
  dropped until the next pass lands (more drawn, never less).
- Pieces: level-0 meshes are split by space and by 16-sample piece
  (`PIECE`; pieces under `PIECE_MIN` 300 triangles stay with their space),
  so more of a cave can be hidden. 32-sample pieces hid about as much in
  the flight benchmark with fewer entities but a worse tail.
- Only parts inside a 68° cone round the view are tested (the view
  reaches 38° off centre); parts the walk or the horizon already hide
  aren't tested. An untested part is never hidden by rock.
- Runs inside the cull pass as 4 tasks on the async pool, each with its
  own cube, parts sorted by node so neighbours share pixels. The cubes'
  memory (`CubeMemory`, about 1.6 MB each) goes back to `TerrainLod` with
  the result for the next pass. (At first each pass spawned 4 threads:
  4800 threads and allocator heaps in a 28 s flight.)
- `ATLAS_EXP=norock` turns it off (pieces stay), to compare.

**Checks.** `occluder.rs` tests: a wall hides what is behind it, not what
is in front, beside or seen through a hole in it, and moving the eye
further than the wall's edge allows stops hiding; random blobs, 27 eyes, still or moving, never
hide a box a ray reaches. `examples/tri_census.rs` checks against exact
ray casts that no hidden part has a triangle in sight. Screenshots with
culling on and off are identical (`image_diff`, threshold 8) in the
spike, down, slope, cave and pit views; in the valley view they differ by
a few pixels, as much as two runs with culling off differ from each other.

**Measured.** Triangles the camera draws (its `VisibleEntities`):

| view | before | after |
|---|---|---|
| spike (−795,131,−194) | 1140 k | 763 k |
| down (−795,140,−194 → −860,60,−215) | 1122 k | 570 k |
| slope (−760,100,−180 → −800,70,−200) | 1558 k | 612 k |
| valley (60,100,85 → 22,48,30) | 256 k | 256 k |

The main pass is fragment-bound (hiding 900 k triangles once saved
0.02 ms of prepass), so the average frame barely moves. The tail does:
`scripts/perf.py run`, 4 runs a setup, 120 fps cap, the spike flight
(`--fly=-95,-31 --view 60,120,85,-35,90,54`, bench/rock-spike):

| median over runs | before | pieces, no rock | rock |
|---|---|---|---|
| fps | 116.7 | 117.7 | 118.7 |
| p95 ms | 10.70 | 11.26 | 11.54 (worse) |
| p99 ms | 15.27 | 14.81 | 14.76 (better) |
| p99.9 ms | 50.6 | 45.8 | 28.8 (better) |
| worst ms | 58.3 | 57.6 | 30.4 (better) |
| frames > 33 ms | 19 | 14 | 7.5 |
| CPU cores busy | 5.42 | 6.08 | 6.83 |
| allocations/frame | 3804 | 4972 | 5501 |

In the default flight (bench/rock-rerun) rock hides little (+2%), and
the tail is within noise. The costs: the cull pass goes from 4–7 ms to
9–10 ms off the main thread; pieces raise terrain entities about 4×
(840 → 3550) and with them render-thread time (p95 +0.6 to +0.8 ms; the
main thread's p95 is unchanged). `PIECE_MIN` 1000 cut the entities to
about a third but drew 845 k and 1089 k triangles in the down and slope
views: most of the gain went with them.

**Only from an eye in open space (fixed 2026-12-12).** A line of sight
from inside rock leaves it through a back face, which isn't drawn, and
reaches whatever lies beyond: the far walls of any cave, joined or not.
The noclip camera goes anywhere, and the occlusion by rock hid half the
screen from inside rock (1.9 M pixels differed with culling on and off).
The cave walk had the same flaw in a milder form: an eye just under a
floor, in a cell its fill counts as open, saw a cave the walk had hidden
(5895 pixels). Now every test applies only if every eye its answer allows
for is in cells with no solid corner: the walk and the horizon test check
the slack ball, the rock test its motion box. That is read from the
window's samples or, outside the window, from the leaves' `roofs`
(`Occlusion::roofs`: per occluder box, the cell from which none has a
solid corner; `surely_open`). Otherwise nothing is hidden for that pass.

**Less churn (2026-12-12).** The pass and the builds allocated about
49 MB a frame (mean, flying), and mimalloc kept the pages: an allocation
sampler found `split_by_space` cutting each piece out with a remap the
size of the node (O(parts × node) once pieces made ~50 parts a node: 21 GB
in a 25 s flight), the skirts hashing every edge of the node to find the
open ones (they lie on the face planes: only those edges are counted
now), and `eye_space` copying and flood-filling the eye's chunk every
pass (then `EyeCells`, kept while that node stays as built; now its
`Regions`, from masks: `docs/visibility.md`). With the
rock test on the pool, the flood fill's and sky light's working arrays
kept per thread: 24.6 MB a frame (median 20.8 → 5.4), CPU 5.2 → 4.25
cores, cull pass 9.7 → 5.8 ms, the same pixels.

**Tried and dropped.**
- *Portal-narrowed cave walk*: carrying the rectangle of a face's open
  cells through each step. It was correct but hid 3% more, at 3× the pass
  time. Reverted.
- *Box occluders* (greedy, then maximal overlapping solid boxes, tested
  like the horizon's): 0.2–0.7% hidden, because seams between boxes leak
  and rock is fragmented. Replaced by marching the rock cells themselves.
