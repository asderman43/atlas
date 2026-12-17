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

## The horizon, measured (2026-12-17)

After the rock cube's removal, the horizon test against `ATLAS_EXP=nohorizon`
(which also stops it filtering which caves count as seen). Screenshots
(the same pixels either way):

| view | hidden with → without | camera draws | pass |
|---|---|---|---|
| valley, spike, down | the same (0–3 parts) | the same | 1.3–2.1 → 0.6–0.9 ms |
| slope | 2487 k → 2430 k | the same | 1.6 → 0.6 ms |
| on the ground | 2833 k → 1704 k | 2175 k → 2299 k | 2.2 → 0.6 ms |
| sealed cave (dug) | 15249 k → 14701 k | the same (26 k) | 4.9 → 3.6 ms |
| cave with a shaft to the sky | 14705 k → 1826 k | 174 k → 1982 k | 7.1 → 0.6 ms |

From a cave joined to the sky the walk reaches the whole surface; only the
horizon knows it is behind ground.

The default flight (`scripts/perf.py run`, 5 runs a setup, bench/horizon-2026-12-17),
with the build before the cube's removal for comparison:

| median over runs | horizon | no horizon | with the rock cube |
|---|---|---|---|
| fps | 111.5 | 113.1 | 114.7 |
| p95 / p99 ms | 11.7 / 21.5 | 11.4 / 20.2 | 11.0 / 17.5 |
| frames > 33 ms | 21 | 22 | 15 |
| CPU cores busy | 6.87 | 6.94 | 7.77 |
| cull pass median / p95 | 2.2 / 4.4 ms | 0.9 / 2.2 ms | 25.2 / 237 ms |
| hidden, resident triangles | 3.42 M of 21.0 M | 3.27 M of 21.0 M | 2.37 M of 19.7 M |

Every frame-time difference is within noise (95% intervals over runs);
the cube's 0.9 cores more is the only one outside it. The GPU is busy
100% in all three.

## Only from an eye in open space (2026-12-12)

A line of sight from inside rock leaves it through a back face, which
isn't drawn, and reaches whatever lies beyond: the far walls of any cave,
joined or not. The noclip camera goes anywhere. The cave walk had that flaw:
an eye just under a floor, in a cell its fill counts as open, saw a cave the
walk had hidden (5895 pixels). Now every test applies only if every eye its
answer allows for (the slack ball) is in cells with no solid corner, read
from the window's samples or, outside the window, from the leaves' `roofs`
(`Occlusion::roofs`: per occluder box, the cell from which none has a solid
corner; `surely_open`). Otherwise nothing is hidden for that pass.

## Less churn (2026-12-12)

The pass and the builds allocated about 49 MB a frame (mean, flying), and
mimalloc kept the pages. An allocation sampler found the skirts hashing
every edge of the node to find the open ones (they lie on the face planes:
only those edges are counted now), and `eye_space` copying and
flood-filling the eye's chunk every pass (now the eye node's spaces, kept
while that node stays as built). With the working arrays kept per thread:
24.6 MB a frame (median 20.8 → 5.4), the same pixels.

## Tried and dropped

- *Portal-narrowed cave walk*: carrying the rectangle of a face's open
  cells through each step. It was correct but hid 3% more, at 3× the pass
  time. Reverted.
- *Box occluders* (greedy, then maximal overlapping solid boxes, tested
  like the horizon's): 0.2–0.7% hidden, because seams between boxes leak
  and rock is fragmented.
