# Octant walk and face shadows: replacing the rock cube with a few bits per chunk

Proposal, 2026-12-17. Built in the visibility crate (`octants.rs`,
`shadows.rs`, tested) and measured; **not good enough to replace the cube**,
so not wired into the game. Results below.

Followed by `octant-connectivity.md` (2026-12-17): ask which faces a
straight line can join through an octant, not whether a face is full.

## Measured (2026-12-17)

`cargo run --release --example isosurface_bench -- culling`: real nodes
round five eyes, every cave meshed, one thread, each node's ground hidden
whole as the game does. Triangles hidden beyond the cave walk and horizon:

| view | cube still | cube 120 u/s | octant walk | walk + shadows still / 120 u/s | walk + shadows time |
|---|---|---|---|---|---|
| valley floor | 6239 k | 1124 k | 0 | 0 / 0 | 2.8 + 4.5 ms |
| on the ground | 4634 k | 3958 k | 7 k | 601 k / 519 k | 1.7 + 4.3 ms |
| high up | 0 | 0 | 0 | 0 / 0 | 2.6 + 4.2 ms |
| far, caves | 6462 k | 1564 k | 0 | 0 / 0 | 2.7 + 4.4 ms |
| spike flight | 2393 k | 0 | 0 | 0 / 0 | 3.2 + 4.6 ms |

(The cube here took 10–108 ms, whole view on one thread; the game's runs on
4 threads, in `TEST_CONE`, on what the other tests leave.)

**Why:** the walk reaches 2.9–5 k octants, nearly every octant there is.
Full faces, by level, in nodes without / with surface:

- valley floor: L0 0% / 6%, L1 34% / 8%, L2 39% / 28%, L3 50% / 27%, L4–5 100% / 26–29%
- on the ground: L0 46% / 16%, L1 47% / 24%, L2–3 43–52% / 28%
- the others like the valley floor (L0 buried 0%, with surface 4–17%).

Caves are carved at every step, so one open sample breaks nearly every
31 × 31 plane near the surface. The map ends up 39–48% covered, mostly by
the solid coarse nodes deep below, which hide only what is deeper still.
Whole octants are shadowed 0–1 times a view (142 on the ground).

**Soundness** holds: `shadows::tests::hidden_octants_hold_nothing_in_sight`
meshes caves, ground and pierced slabs and ray-casts the triangles; every
one called hidden (1 M, 24 k of them by the shadows) is behind another
triangle from every eye of the box.

## The goal

**Replace the rock depth cube** (`occluder.rs`, `docs/culling.md` "Occlusion by
rock"). The user's view is that it costs more than it saves:

- **What it cost when it went in** (`docs/culling.md`): the cull pass went from
  4–7 ms to 9–10 ms (5.8 ms after the churn fixes), CPU went from 5.42 to
  6.83 cores, and p95 got worse (10.70 → 11.54 ms).
- **What it saved:** the main pass is fragment-bound, so hidden triangles
  barely cost GPU time. In the default flight it hid +2%, and the tail was
  within noise.
- **Where it helped:** in the spike flight the worst frames (p99.9
  50.6 → 28.8 ms). That run predates one mesh per chunk and unseen caves
  never built, so it has to be measured again (`ATLAS_EXP=norock` exists
  for that).
- **What else depends on it:** the cube is also the "seen" test that
  decides which cave pieces get built (`docs/visibility.md` step 4), and which
  stand-ins get warmed. `docs/cave-mouths.md` uses it too. Removing it means
  something else must answer those questions, or more caves are built.

The replacement is two cheap stages built on the same 8 bytes per node:

1. **The octant walk** (connectivity): an octant the eye can't reach through
   open faces, moving only away from the eye, is hidden.
2. **Face shadows** (line of sight): the full faces are big known walls.
   Drawn into a small map round the eye, nearest first, they hide what lies
   behind them.

## The bits

- **Per chunk, at build:** split the node into its 8 octants (30 cells a
  side at every level; a level-L octant is the size of a level-(L−1) node).
  For each octant face, record whether it is **full**: every sample on it is
  solid. That is 36 face bits per node, kept in one `u64` with the
  octant-level bits below.
- **Why it's cheap:** the bits come from the `Masks` rows the build already
  makes (a few thousand `u64` ANDs), and both stages read 8 bytes a node.
  Nothing else that a node keeps is needed, so they also work for a node whose
  masks, rock and mesh have been dropped (`docs/visibility.md`, "Future work").

## When a face is full

**Full means every sample on the face is solid. No margin, and no slab
thickness, is needed.**

- The mesher puts surface only in cells whose corners disagree. A cell face
  with four solid corners holds no surface, and the solid side of the
  surface includes it. A plane of solid samples is therefore wholly inside
  rock, edges and corners included.
- A line of sight from an eye in open space that crosses such a plane has
  gone from air into rock on the way. It crossed a front-facing triangle
  first, so it ended there. This is the same reasoning as the rock test's
  "a line that reaches a rock cell has already met a drawn triangle"
  (`docs/culling.md`), with the same assumptions: the eye is in open space, and
  cold stand-ins count as full.
- The face takes all 31 × 31 samples of the quadrant, **including the samples
  on its edges.** Neighbouring quadrants share them. That covers a line through an
  edge or a corner, which crosses two or three planes at once: it passes a
  sample that belongs to every face it touches.
- **Checking the four edges of a face isn't enough.** A tunnel through the
  middle of a face touches none of them. The whole quadrant must be solid.
- Rock cells (eight solid corners, as in `Rock`) would need two sample layers
  solid. That is stricter, and so fewer faces count as full, with no gain in
  soundness. The sample plane is the right test.

**Mixed levels: a face counts for lines coming from the side whose node calls
it full.** Each node's mesh matches its own samples. A coarse node can call a
face full while the finer node beside it has a tunnel through it between the
coarse samples. A line coming through that tunnel from the fine side enters
the coarse node's solid without crossing any coarse triangle, so it isn't
blocked. So:

- the walk reads the face bit of the octant it is leaving;
- the shadow pass draws an outer face only when the node on the eye's side
  of its plane calls it full (inner faces always count: one node on both
  sides);
- every node stores all six of its outer faces, not only half of them.

## Per chunk, at build, from the masks

`Masks` holds one `u64` per sample row (y, z), with bit x set when the sample
is solid. The 60 owned cells start at sample `APRON` (2), so for an octant
index i ∈ {0, 1} the samples run from `APRON + 30i` to `APRON + 30i + 30`.
There are three planes per axis: 0, 30 and 60 cells from the node's low
corner.

- **x-planes:** for each (y-half, z-half) quadrant, AND the 31 × 31 rows.
  A bit set at x = 0, 30 or 60 means that plane's quadrant is full. One
  reduction gives all three planes: 4 × 961 row reads.
- **y-planes:** for each plane Y and z-half, AND the 31 rows (Y, z). For each
  x-half the quadrant is full when the AND covers its 31-bit mask. 3 × 2 × 31
  reads.
- **z-planes:** the same with rows (y, Z).
- **Octant bits:** AND (all solid) and OR (any solid) over each octant's
  31³ samples, masked to its x-range.

That is roughly 10 k `u64` operations, microseconds against the 2.6 ms build.
It runs in the build task with the other readers of the masks (regions,
rock, tops, roofs).

**Layout (`OctantFaces(u64)`):**

| bits | meaning |
|---|---|
| 0–35 | face full: axis a (x, y, z) × plane p (low, middle, high) × quadrant q (the other two axes' halves): bit `12a + 4p + q` |
| 36–43 | octant fully solid: no surface, never entered |
| 44–51 | octant has no solid sample: surely open, so an eye in it needs no further check |
| 52–63 | spare |

On its +x side octant (i, j, k) has face (x, p = i + 1, q = (j, k)); on its
−x side (x, p = i, q). A `u32` holding only the three faces a node "owns"
(24 bits) doesn't work. With mixed levels, the side that counts may be the
one that doesn't own the face (above).

## Stage 1: the octant walk

**When:** only if every eye the slack ball allows is in open space, the same
condition as the walk and horizon today (`surely_open`). Otherwise neither
stage hides anything for that pass.

1. Start from every octant the eye's slack ball (radius `EYE_SLACK`) touches.
2. From octant O, try each of its six faces. For a face on plane c across
   axis a:
   - **Away from the eye only:** step +a only if c ≥ eye_a − r, and −a only
     if c ≤ eye_a + r. Some eye in the ball must have the plane ahead of it.
   - **Blocked** if O's own bit for that face is full.
   - Otherwise push every resident octant on the far side whose face patch
     overlaps O's (`Tree::leaves_in` on the patch). That is one octant of a
     coarser node or several of finer nodes.
3. Never-built nodes: cold stand-ins count as full, as today. Nodes with no
   data count as all open.

**Why stepping only away from the eye is sound:** a straight line from the
eye crosses each plane across an axis at most once, and always moving away
from the eye. So the octants a line passes through, in order, form a chain
the walk is allowed to take. Every octant a line of sight can reach through
non-full faces is therefore reached. The rule is stricter than the cave
walk's "never step opposite a direction already taken". It is what stops
the walk going round behind walls and down winding caves (the "ravine
problem", `docs/research/cave-occlusion.md`).

**Ray casting instead of the walk isn't sound:** rays sample directions, and
a hole between two rays is missed. The walk covers every direction at once.

**What the walk can't see:** it knows that air is connected, not which
directions made it through a hole. That is stage 2's job (the corridor
below).

## Stage 2: face shadows

A flood fill that also keeps which directions are still open. Roguelike
shadowcasting does this in 2D. Here the known walls are the full faces.

**The map:** six faces of 32 × 32 pixels round the eye, like the rock cube
but with no marching. Each pixel holds the depth (along that cube face's
axis) of the nearest wall known to cover it wholly, or "open".

**The pass**, over the octants the walk reached, nearest first (as the
horizon test orders nodes):

1. **Test** the octant's box: it is hidden if every pixel it touches holds a
   wall nearer than the box's nearest depth.
2. **If it isn't hidden, draw its full faces** into the map (the eye's side
   rule above for outer faces):
   - only pixels the face covers wholly (conservative inner rasterization);
   - at the face's farthest depth;
   - each face first shrunk by the motion box, so the answer holds for every
     eye in it. This is the erosion the rock test already does
     (`docs/research/cave-occlusion.md`, Wonka's lemma).
3. A wall drawn after a box was tested can't hide it. Going nearest first
   keeps those misses rare, and a miss only draws too much.

**Why walls this big are the kind that hide things:** a single occluder hides
little unless it is larger than the region the eye moves in (Cohen-Or, in
`docs/research/cave-occlusion.md`). The rock cube's walls are one-cell cells that
motion erodes away. A full face is 30 cells (more at coarse levels) and
survives the motion box.

**Cost:** a few hundred to a few thousand octant boxes per pass, each a small
rectangle of pixels, plus drawing at most 36 faces per reached node. That is
no marching through rock and no per-node rock data: it is the horizon test's
shape of work, which takes 1.2–2.2 ms today.

### The corridor (the case the walk alone gets wrong)

Top-down, chunks 4×4 cells for the drawing, x right, z forward:

```
        x: 0 1 2 3 | 4 5 6 7 | 8 9 10 11
z=11       # . . # | . . # # | # #  # #
z=10       # . . # | . . # # | # #  # #     (0,2)  (1,2)=Z+z  (2,2)
z= 9       # . . # | . . # # | # #  # #
z= 8       # . . # | . . # # | # #  # #
           --------+---------+----------
z= 7       # . . # | . . # # | # #  # #
z= 6       # . . H | . . # # | # #  # #     (0,1)  (1,1)=Z    (2,1)=Z+x
z= 5       # . . # | . . # # | . .  . #
z= 4       # . . # | . . . . | . .  . #
           --------+---------+----------
z= 3       # . . # | # # # # | # #  # #
z= 2       # . . # | # # # # | # #  # #     (0,0)  (1,0)      (2,0)
z= 1       # . . # | # # # # | # #  # #
z= 0       # E . # | # # # # | # #  # #

# rock   . air   E eye at (1.5, 0.5)   H a one-cell hole at (3, 6)
```

- **The walk** goes (0,0) → (0,1) → Z through H → Z+z, and → Z+x along the
  z = 4 passage. Every step moves away from the eye and Z's air is one space,
  so it reaches Z+x.
- **The truth:** every line into Z passes H, with slopes dz/dx from
  (6 − 0.5) / (4 − 1.5) = 2.2 to (7 − 0.5) / (3 − 1.5) = 4.33. At z = 8 these
  are at x = 3.2 … 4.9, so part of Z+z is in sight. At x = 8 they are at
  z ≥ 0.5 + 6.5 · 2.2 = 14.8, while Z+x's air is at z = 4..5. The direct line
  from E to (8, 4.5) has slope 0.6 and crosses x = 4 at z = 2.0. Z+x is hidden.
- **Face shadows:** chunk (0,0)'s +x face (x = 4, z = 0..4) is full, and it
  is drawn first, being nearest. The directions toward Z+x pass through it,
  so Z+x tests hidden. (0,1)'s +x face isn't full (the hole), so the
  directions into Z+z stay open.

## What decides what, without the cube

A chunk is drawn only if every test passes (walk, shadows, horizon,
frustum).

| question | today | with this |
|---|---|---|
| draw a ground part | cave walk, horizon, rock cube | octant walk + face shadows + horizon (the space walk stays if it still hides more) |
| a buried piece is seen, so build it | cave walk + rock cube | its octant is reached and its box isn't shadowed |
| warm a stand-in | walk reaches its face + rock cube | the walk reaches one of its octants through an open face, and its box isn't shadowed |
| drop hidden mouths (`docs/cave-mouths.md`) | rock cube | face shadows |

**What goes, if the measurements agree:** `DepthCube`, `CubeMemory` (about
1.6 MB per task), the 4 rock tasks per pass, `Rock` and `RockMap` (28.8 KB of
rows per level-0 node today, and every node in `docs/visibility.md`'s plan),
`Blocks`, and `occlusion_holds`' check of the rock used.

## What it doesn't know, and what to expect

- **Octants are treated as open inside.** Any open face of an octant connects
  to any other. A cave entering from −x and ending inside still lets the walk
  out at +x. The 60×60 masks per space know better. The face-pair links below
  would close most of that gap.
- **Caves break faces.** One open sample in a 31 × 31 quadrant makes the face
  open. In 80–86% of today's chunks one open space touches all six faces
  (`docs/research/cave-occlusion.md`), and every octant the ground surface passes
  through is open. Shadows need full faces between the eye and the caves.
  Under a surface riddled with caves there may be few.
- **Expectation, not measured:** the two stages hide less than the rock cube
  from a still eye, since rock cells are everywhere and full faces aren't. But
  the cube's walls erode under motion (its hidden share falls from 18.7% still
  to 1.0% at ±2, `docs/research/cave-occlusion.md`), while full faces don't. While
  moving, the stages may match or beat it. The census below decides.
- **The real risk is memory, not frames.** If the stages count more buried
  pieces as seen than the cube does, more caves get built. That is the number
  to watch.

## Checks

- **The bits:** `OctantFaces::of_masks` against a per-sample brute force on
  random fields, shapes and generated nodes with caves. This includes a slab
  with a hole in the middle of a face (open, though every edge is solid) and
  a hole one sample from the edge.
- **Soundness, brute force** (the scenes of `hidden_boxes_are_behind_rock_wide`:
  random blobs, thin slabs pierced by shafts): eyes in open space, still and
  moving within the ball. Every octant holding a triangle a ray reaches
  through the rock cells is reached by the walk and not hidden by the
  shadows.
- **Mixed levels:** a coarse node calls the shared face full and the fine node
  beside it has a tunnel through it. Coming from the fine side the walk
  crosses and the face isn't drawn; from the coarse side it blocks.
- **Away from the eye:** a U-shaped tunnel under a wall: the far leg behind
  the wall isn't reached.
- **The corridor** above, in 3D (a 4-cell-tall corridor): the walk reaches
  Z+x, the shadows hide it, and Z+z stays drawn.
- `tri_census`: no hidden part has a triangle in sight.
- Screenshots with culling on and off are identical (`image_diff`), in the
  usual views.

## Measure first (before any game code)

1. **Census** in `examples/tri_census.rs`, at the four views of
   `docs/cave-mouths.md` (ticket, mountain, (9000, 9000), (−3000, 2000)): the share
   of octant faces that are full, by level and surface or buried.
2. **What it hides** there, still and at the motion boxes: walk alone, walk +
   shadows, the space walk, rock, and mouths + rock, in triangles and in
   pieces with one in sight.
3. **What it would build:** buried pieces counted as seen, stages against the
   cube.
4. **Cost:** walk and shadow time per pass, against the cube's.
5. **In the game, against today and against `ATLAS_EXP=norock`:** on the
   default and spike flights (`scripts/perf.py`): fps, p95, p99.9, worst
   frame, CPU cores, cull pass time, resident triangles and memory; and pops
   (`examples/pops`).

**Go / no-go for removing the cube:**

- **Remove it** if walk + shadows keep the frame tail and resident triangles
  within noise of today, at a lower pass time and CPU.
- **Remove it anyway** if `norock` alone is already as good as today: then
  the cube buys nothing, and the stages are a bonus.
- **Keep it, run only on what the stages leave**, if the stages build
  clearly more caves than the cube.

## Where it goes

- `crates/visibility/src/octants.rs`: `OctantFaces`, `of_masks`,
  `octant_walk(eye, slack, tree, data) -> reached (NodeKey, octant)`.
- `crates/visibility/src/shadows.rs`: the face map,
  `face_shadows(eye, moves, tree, data, reached) -> hidden octants`.
- `CullData` gains `octants: OctantFaces` (8 bytes) and ground parts gain
  their 8 meshed-octant bits.
- `src/visibility/`: the walk, then the shadows, in the pass. The cube goes
  last, behind a flag while it is compared, then is removed.
- Later, with the chunk storage work: keep `OctantFaces` for dropped nodes,
  and possibly in the save, so a revisit can walk before generating.

## Open questions

- **Face-pair links inside an octant.** The walk could record which face it
  entered an octant through and leave only through faces joined to it by an
  open component: 15 pairs × 8 octants = 120 bits (two more `u64`s). Two
  caves in one octant, one touching −x and −y and the other +x and +z, then
  no longer let the walk through from −x to +x. Across a face it still has
  to assume any component on the far side touching that face. Is it worth
  the bits once the shadows run?
- **Grain.** Octants (30 cells) don't line up with the 20-cell pieces. 27
  pieces would be 108 face bits (two `u64`s), more walls for the shadows, and
  would match the meshing decisions.
- **Which faces to draw.** Only the faces of octants the walk reached, or
  also full faces of resident octants it didn't reach? Both are sound. The
  second adds walls at the cost of visiting more octants.
- **The space walk.** Should the cave walk use the "away from the eye" rule
  as well? It would hide more at no cost, independent of this proposal.
