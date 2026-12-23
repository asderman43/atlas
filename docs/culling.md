# Culling: drawing only what can be seen

Agreed and built 2026-12-04 (option B, the cave walk, with the shadow
layer; A is a flag for comparison). Since 2026-12-17 the sight walk hides
what is behind ground (below). Two bugs came first; they are fixed (below).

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
  −124 since the deeper world, `docs/design/caves-and-mountains.md`),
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
  sky over the mountain connects everything. That is the sight walk's job
  (below).
- **Known flaw:** it under-culls (it is conservative, never wrong) in long
  winding caves. Sodium's angle refinement (a face reached only at a
  grazing angle can't see the opposite face) is a later improvement if
  needed.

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
  (30³). Frustum culling and the walks then work on 4 k-triangle pieces
  instead of 33 k.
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

## Order of work

1. Measure, then try A to get a baseline.
2. Build B, for caves.
3. Add the shadow layer.
4. Then the finer meshes, if the numbers still call for them.

## As built

- `visibility/occlusion.rs` (`atlas-visibility`; `world/occlusion.rs` until 2026-12-14): `Occlusion` (spaces, roofs), `CullData`, `Tree`
  (the selection's split set and leaves: leaf at a point, leaves in a box),
  `cave_walk`, `sky_spaces`, `built_walk`, `cave_frontier`.
- The open-space fill is per cell (`CELLS`, 60 a side; the first build used
  2³ blocks, 30³ per node).
- `visibility::cull_terrain` (`src/visibility/`), after `stream_terrain`: copies the tree and the
  cull data, runs the tests on the async pool, applies the result when it lands
  to the nodes then drawn (a node it didn't know stays drawn). C toggles it.
- **Measured** (`isosurface_bench -- culling`, demo HUD): cave walk 0.7 ms.
  With the first build's second test it hid 16–31% of 2.9 M triangles near the ground,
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

See also `docs/design/cave-lod.md`: the cave walk also decides which cave nodes are built at all (`built_walk`, `cave_frontier`).

Since 2026-12-17 the spaces are by samples, not cells, and the game walks
them as a graph worked out when nodes change (`docs/visibility.md`, "As
built"; `docs/occluder/packed-spaces.md`).

## Lines of sight: the sight walk (2026-12-17)

The walk knows which air joins the eye's, not which way you would have to
look through it. Since 2026-12-17 it also carries, per space, the
directions from the eye box that pass every opening on the way: a cone,
narrowed at each link to the rectangle where the two spaces' face masks
meet (`crates/visibility/src/sight.rs`, `docs/occluder/sight-walk.md`, which
has the design, the proof, the bench and the tests). A ground part is
hidden when none of its spaces was entered with a direction toward its
node's box. It hides valleys over ridges, the surface from a cave with a
shaft, and caves round corners, wherever spaces meet on a node face. When
the pass lands with the eye further than its slack, the cave walk's answer
alone is used.

Screenshots, the previous build (cave walk and an elevation-horizon test)
against this one, culling on and off giving the same pixels in every view:

| view | hidden | camera draws | pass |
|---|---|---|---|
| valley | 2339 k → 2809 k | 821 k → 518 k | 2.0 → 1.3 ms |
| spike | 589 k → 1646 k | 4135 k → 3551 k | 1.3 → 1.3 ms |
| down | 589 k → 1664 k | 3398 k → 2649 k | 1.3 → 1.2 ms |
| slope | 2415 k → 3635 k | 3869 k → 3457 k | 1.5 → 1.3 ms |
| on the ground | 2833 k → 7123 k | 2175 k → 1024 k | 2.3 → 1.2 ms |
| sealed cave (dug) | 15249 k → 14701 k | 26 k → 26 k | 4.8 → 5.8 ms |
| cave with a short shaft (dug) | 14705 k → 10309 k | **174 k → 577 k** | 5.1 → 6.1 ms |

- Fewer caves count as seen, so fewer are built: the views hold 2–11%
  fewer triangles.
- The cave views' pass is the first one, which builds the whole graph
  (863 leaves); portals make that about 20% slower.
- **The short shaft draws more than the horizon test did.** The chamber,
  the shaft (18 units) and the surface air lie in one node, so no face
  crosses the shaft and nothing narrows until the node's side faces, which
  are open above the ground. A shaft that crosses a node face narrows (the
  bench's, 40 deep: 3536 k → 6052 k hidden).

The default flight (`scripts/perf.py run`, 5 runs a setup,
`bench/sight-2026-12-17`): every frame-time difference within noise (fps
114.2 → 115.7, p99 20.4 → 13.7 ms); the cull pass median 2.1 → 1.7 ms,
p95 4.1 → 3.5 ms; CPU cores busy 6.82 → 7.11.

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

Since 2026-12-22 the eyes allowed for are not a ball but a box swept along
the way the camera is going (`EyeMotion::ahead`), `EYE_SLACK` and a twentieth
of the way wide to each side. The ball grew with speed in every direction,
so flying low and fast it reached the ground and nothing was hidden. Where
rock lies ahead, the longest of all, half, a quarter or none of the way that
is open is answered for; when the eye leaves such a shortened box, nothing is
hidden until the next pass lands.

## Mouths and openings in sight (2026-12-22)

In hills, and after digging into a cave, whole cave systems out of sight were
drawn: from one hillside 4368 k terrain triangles in view, where 1388 k do. On
flat land the same walk was nearly exact. Two reasons, both about cave mouths:

- **One range of directions a space.** A cave that opens to the air was one
  space with it, and the air is seen every way. Now a node's space is split
  where caves open to the sky (`mouths.rs`): a cave is entered only by its
  mouth's box. This is proven, as the walk is, and free (the same time).
- **Direction, not ground.** The walk knew which way a mouth lay, not that the
  bulge of the slope the eye stood on was before it. Now an opening (a mouth, or
  where two chunks' spaces meet) is passed only if a line from the eye gets to
  it through the chunks' solid samples (`lines.rs`).

Near triangles drawn (levels 0 to 2, all round), against ray casts:

| view | before | split at mouths | openings in sight | really in sight |
|---|---|---|---|---|
| a hillside | 8257 k | 5646 k | 2660 k | 2419 k |
| last session's spot | 4065 k | 3898 k | 3471 k | 2853 k |
| hills 2 | 3668 k | 2732 k | 2732 k | 1641 k |
| mountain | 5366 k | 3636 k | 1811 k | 1425 k |
| far range | 1917 k | 1917 k | 1917 k | 1126 k |

- **The lines cheat a little.** They sample an opening, so a sliver of one can be
  missed. They fall elsewhere each pass, and one found in sight stays open for
  24 to 48 passes. Standing still nothing in sight was hidden in five views, and on/off
  is identical in six; moving at Shift speed, up to 53 pixels of 921,600 differed
  on the hillside.
- **Time.** A pass 0.72 → 1.31 ms (median, flying at 20). Openings in sight are
  remembered; one that is shut gets one line a pass.
- **Tried:** several cones a space (up to 32): 0 to 19% less drawn, at twice the time
  and more. Straight-line exits inside chunks (`inside.rs`, for dug chunks, in
  between): mouths do its work, so it is gone.

Two more things were wrong with what an answer holds for:

- A line never goes back against a face it crossed, but that was asked of the
  eye alone: eyes on both sides of a face (moving across it) may look back.
  The sight walk now takes no direction from such a face.
- The cave walk's answer was kept after the eye left the chunk it was worked
  out in; it holds only there (`CullResult::settle`, asked every frame).

## Looking at it (F4)

F4 (console `freeze`) holds the culling, the streaming and the window where the
camera is; the camera flies on. F3 changes the lines: chunks by what became of
them, spaces and what joins them, openings, all, none. The chunk in the middle of
the screen is named with why it is drawn or not, and a yellow line shows one way
the eye sees into it. F7 goes on to no meshes at all. `src/visibility/probe.rs`.
## Far terrain: the horizon walk (2026-12-22)

At the user's word: from level 3 out, what the horizon walk doesn't touch
isn't there, neither drawn nor in memory, and it may cheat.

- **Out of the graph.** Nodes of level 3 and up (`far::FAR_LEVEL`) are open air
  to the cave and sight walks (`CullData::far`); no spaces are worked out for
  them. Levels 0 to 2 and everything underground stay with those walks.
- **The walk** (`far.rs`): 256 lines from the eye over the generator's heights on
  a 32-unit grid, each keeping the steepest slope so far, touch the nodes of the
  3D grid whose ground lies above it. No caves, overhangs or edits: a tower
  built on far land behind a hill isn't seen over it. About 0.3 ms an eye, off
  the frame, when the eye has moved 16 units or turned.
- **Ahead.** It looks from the eye, where it will be in 2 s, and half-way, so
  nodes are built before they show; one coming over the horizon is built before
  anything else. Left behind it, a node is kept 3 s.
- **Checked** against fine lines over the same heights: 18 of 108,082 points in
  sight missed, 429 nodes touched where 371 are in sight. Against every far node
  built (`ATLAS_ALL_FAR=1`): 4 of 6 views the same pixels, the others 12 and
  626 of 921,600. 14 to 27% fewer nodes, 15 to 23% fewer triangles in
  memory. Flying, one to five far nodes are missing for about half a second when
  setting off from a standstill, hardly ever after.

The pass went from 1.96 to 0.72 ms (median, flying at 20): the far nodes left
the graph; the eye's own chunk's exits are asked only if it is dug into; what
is joined to the sky is kept until a node changes; seams get one answer a node.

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
  by elevation from the eye): 0.2–0.7% hidden, because seams between boxes leak
  and rock is fragmented.
