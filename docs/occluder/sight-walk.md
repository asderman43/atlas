# Sight walk: the graph walk carries the directions a line of sight can still take

Proposal, 2026-12-17. **Phase 1 built in the visibility crate and measured
the same day, then wired into the game in place of the horizon test, at the
user's word ("let horizons go").** Results first.

## Measured (2026-12-17)

**Built:**

- `crates/visibility/src/sight.rs`: `diamond`, `Arc` (`of_box`, `meet`,
  `hull`, `covers`), `Cone`, `EyeBox` (f64, so differences from far-off
  boxes keep their sign), `SpaceGraph::sight_walk`, the answers
  (`SightReach::sees` for a part, `sees_box`, `pieces_seen`) and
  `unseen_in_sight`.
- `graph.rs`: `Portal` (20 B) beside each link, made in `leaf_links` and
  `meeting` (`Rows::meet_rect`), moved by `compact`; `portal_census` for the
  patch counts.
- `isosurface_bench -- sight`: the culling bench's five views, plus a sealed
  cave (a dug sphere of radius 7, 40 under "on the ground") and the same
  cave with a shaft dug to the sky (spheres of radius 3 every 2 units).
  Nodes are built as the game builds them: surface pieces and the padding
  meshed, skirts in their bounds. Each node's ground is hidden whole.
- Not built: phase 2 (phase 1 never lost to the horizon in the bench).

**Ground hidden** (k triangles; eye box ± `EYE_SLACK`):

| view | ground | walk | walk + horizon | **sight** | sight + horizon |
|---|---|---|---|---|---|
| valley floor | 10300 | 2676 | 2676 | **4168** | 4168 |
| on the ground | 6075 | 921 | 1304 | **3384** | 3557 |
| high up | 5476 | 562 | 562 | **617** | 617 |
| far, caves | 10752 | 3378 | 3378 | **5364** | 5364 |
| spike flight | 9026 | 489 | 489 | **1254** | 1254 |
| sealed cave | 6078 | 6077 | 6077 | **6077** | 6077 |
| cave with a shaft | 6080 | 3536 | 5897 | **6052** | 6052 |

The sight walk alone hides at least as much as walk + horizon in every
view: 2.6× on the ground, 1.6× in the valley and far views, 2.6× in the
spike flight. The horizon still adds 173 k (5%) on top of it on the ground,
and nothing elsewhere.

**Moving** (eye box ± 6.25: 120 u/s, the pass and four 12 ms frames
ahead), walk + horizon → sight: valley 2676 → 3208 k, ground 921 → 2537 k,
high up 562 → 562 k, far 3378 → 4488 k, spike 489 → 968 k, sealed 6077 →
6077 k, shaft 3797 → 5730 k. Wider boxes shrink both, the horizon more. (In
the two-above-ground views and the caves a box that big reaches into rock,
where the game hides nothing at all; these rows only show what wider cones
cost.)

**Time** (one thread, mean of 20):

| view | graph walk | horizon | sight walk + answers | links followed (passed) | spaces entered: sight / walk | walked again |
|---|---|---|---|---|---|---|
| valley floor | 15 µs | 0.88 ms | 0.29 + 0.04 ms | 4309 (3378) | 1279 / 1666 | 228 |
| on the ground | 11 µs | 0.83 ms | 0.18 + 0.03 ms | 3074 (1767) | 575 / 1298 | 150 |
| high up | 13 µs | 0.59 ms | 0.27 + 0.02 ms | 3950 (3406) | 1416 / 1452 | 191 |
| far, caves | 14 µs | 0.89 ms | 0.29 + 0.04 ms | 4301 (3344) | 1124 / 1510 | 281 |
| spike flight | 21 µs | 0.76 ms | 0.37 + 0.03 ms | 5183 (4312) | 1774 / 2140 | 229 |
| sealed cave | 0.4 µs | 1.15 ms | 4 µs + 0.05 ms | 1 | 2 / 2 | 0 |
| cave with a shaft | 4 µs | 1.13 ms | 7 µs + 0.05 ms | 81 (35) | 18 / 395 | 4 |

- About 70 ns a link followed (12 pseudo-angles each), the estimate's
  order. The sight walk and its answers take 25–52% of the horizon's time
  on the surface; from caves almost nothing.
- Spaces walked again: 13–23% of those taken from the queue, in FIFO
  order. No queue by distance needed.
- Linking with portals (`perf.py bench`, 3 runs a build, HEAD against this,
  `bench/sight-linking-2026-12-17`): the graph walk unchanged (16 µs); the
  full build 1.6–2.2 → 2.0–2.6 ms; 64 leaves rebuilt 1.0–1.4 → 1.25–1.7 ms;
  about 15–25% more, since `meet_rect` reads every overlapping row where
  `meets` stopped at the first.

**Unbuilt cave pieces counted seen** (the game builds them): walk / walk
less the horizon's nodes (today's filter) / sight: valley 287 / 287 / 24,
ground 106 / 69 / 2, high up 57 / 57 / 26, far 86 / 86 / 1, spike 950 / 950 /
497, sealed 0 / 0 / 0, shaft 2 / 0 / 0. Far fewer caves built.

**Portals:** 357–546 KB a view (20 B a link), beside the walk's 160–244 KB
of records and links. 9–14% of links' ANDs are several patches; a
rectangle covers 1.13–1.43× its AND's squares overall, 4.8–6.1× on the
links with several patches, where one rectangle per patch would cover
1.9–2.0×. So phase 2 would narrow those links about 3×; not needed by the
go rule, a later gain if wanted.

**Checked on the real terrain** (the bench, every view): lines from the eye
box's 8 corners and middle to 40 triangles of each node only the sight walk
hides, marched through every leaf's own buffer (trilinear, a fifth of its
step): 57,483 lines, **none clear** (densest point ≤ ISO − 30) and none
grazing (≤ ISO). Controls: lines to nodes only the horizon hides, 53,622,
none clear; lines to nodes both draw, 1–24% clear (100% from the sealed
cave), so the check does see what is in sight.

**Tests** (`sight/tests.rs`, 11, all pass; `cargo test -p atlas-visibility`
55):

- `diamond` monotone against the angle; opposite directions 2 apart.
- `Arc::of_box` on 3000 boxes (thin, far, straddling the seam, touching
  the origin): every sampled point inside, no wider than the corners' span
  plus rounding, full exactly when it holds the origin.
- `meet`, `hull`, `covers` against all 65,536 steps for 300 pairs (the hull
  is the circle less the largest gap).
- Portals are the AND's rectangle, worked out square by square on the
  coarser leaf's cells, on one level and across gaps 1 and 2.
- With an eye box bigger than the world the sight walk is the graph walk,
  exactly on one level; across levels at least it (merged exits; 0 more
  spaces in practice).
- Brute force at level 0 (the ridge over a face, the cave with a shaft, the
  corridor with a hole to the right, three kinds of noise; eye boxes ± 0.25
  to ± 2): 428,560 triangles of parts or pieces only the sight walk hides,
  each blocked from all nine eyes; 187,010 face crossings of lines in sight,
  each inside a portal between the two leaves.
- Brute force across levels (gaps 1 and 2, the seams closed: by skirts then, by transition patches since 2026-12-22):
  119,247 triangles.
- The ridge, shaft and corridor scenes: the walk shows the valley, the
  surface and the room; the sight walk hides them.
- Two routes into a chamber in a level-1 leaf, the second a leaf longer and
  the only one in line with the target: the target is seen, and the chamber
  is walked again.
- Each rule broken once, caught: intersecting routes and dropping the
  requeue (two routes), rounding inward (arcs), portals from one side
  (portals exact: a one-sided portal is larger, so still sound; only the
  exactness test sees it). Intersecting routes on the level-0 scenes also
  fails 1.27 M brute-force lines.

**Learned:**

- **Narrowing happens only at node faces.** A ridge inside one node, its
  crest crossing no face, splits no space, so nothing narrows there; the
  ridge test scene puts it over a face. In the real views most ridges and
  hills cross a face somewhere, which is why it still hides this much.
- **Go / no-go** by the doc's rule: the horizon could go (sight alone ≥
  walk + horizon in every view, at 25–52% of the horizon's time), except
  that on the ground the horizon still adds 5%. The user chose to let the
  horizon go: "Wired in", below.

## Wired in (2026-12-17)

- **The pass** (`src/visibility/mod.rs`): the graph walk and the sight walk
  from the same eye; a ground part is hidden when either hides it (the
  sight walk with its node's `CullData::bounds`). The eye box is the pass's
  slack (`EYE_SLACK` plus the speed's worth). If the eye has gone further
  than that when the pass lands, only the cave walk's answer is applied.
  Unbuilt pieces (`unseen_in_sight`) and stand-in faces (`stand_in_faces`
  with `sees_box`) are the sight walk's.
- **The horizon is gone:** `horizon_hidden` and its floors, sectors and
  memo; `Occlusion::tops` (only the horizon read them; `roofs` stay for
  `surely_open`); `ATLAS_EXP=nohorizon`; its tests and its bench lines. The
  HUD and log say "N out of sight" where they said "behind ground"; the
  probe's blue boxes are the sight walk's.
- **Screenshots** (the seven views, the old build against this, `image_diff`
  on and off identical in all: `docs/culling.md`, "Lines of sight"): hidden
  more in five views (on the ground the camera draws 2175 k → 1024 k, the
  valley 821 k → 518 k); the sealed cave the same; **the short dug shaft
  draws more (174 k → 577 k)**: chamber, shaft and surface air are in one
  node, so no face crosses the shaft and nothing narrows until the node's
  open side faces. Narrowing inside a node would need portals finer than a
  node's faces.
- **The default flight** (`scripts/perf.py run`, 5 runs a setup, the old
  build against this, `bench/sight-2026-12-17`): fps 114.2 → 115.7, p95
  11.4 → 10.6 ms, p99 20.4 → 13.7 ms, frames over 33 ms 18 → 17, every
  difference within noise; CPU cores busy 6.82 → 7.11 and memory +37 MB
  (outside noise, small). Cull pass median 2.1 → 1.7 ms, p95 4.1 → 3.5 ms;
  hidden, median 3437 k → 3562 k. The GPU is busy 100% either way.

## The proposal

It follows spaces by samples walked as a graph (`packed-spaces.md`, wired
into the game) and the horizon measured on its own (`docs/culling.md`, "The
horizon, measured"). The rock cube is gone.

**In one paragraph.** Today's walk is topological: it knows which air is
connected to the eye's, not which way you would have to look to see
through it. So from a cave with a shaft it reaches the whole surface, and
from the ground it reaches every valley over every ridge. Only the horizon
test hides those, at 0.7–6.2 ms of the pass. This proposal makes the walk
carry, per space it enters, the **range of directions** from the eye that
can pass every opening on the way there: a **cone**. Crossing a face, the
cone shrinks to the directions through **where the two spaces meet on that
face** (the link's **portal**, worked out when the graph is linked). A node's
ground is hidden when no line from the eye toward its box fits the cone of
any space its mesh lies in. Over a ridge, the portal is the air above the
ridge top, so only directions above it survive: the horizon's job, done in
the walk. Out of a shaft, the cone is the shaft's mouth: most of the
surface falls outside it. Around a corner, the "hole to the right" case
(`octant-walk.md`), the cave beyond is outside the cone: neither the
horizon nor today's walk hides that.

## For the session that builds this

- **Read first:**
  - `CLAUDE.md`: the culling paragraph, and "Conventions and traps";
  - `docs/culling.md`: "The horizon, measured", "Only from an eye in open
    space", and "Tried and dropped" (the portal walk);
  - `docs/occluder/packed-spaces.md`: the graph, its tests and bench;
  - `crates/visibility/src/graph.rs` and `graph/tests.rs`;
  - `occlusion.rs`: `horizon_hidden`, `surely_open`, `masks_meet`,
    `face_axes`, `beyond`, `Reached`, `EYE_SLACK`, and the `Face` layout;
  - `src/visibility/mod.rs`: the pass and `apply_culling`.
- **Scope:** phases 1 and 2 below, in the visibility crate and the bench,
  with tests. **Do not wire it into the game or remove the horizon** until the
  user has seen the numbers and agreed (`CLAUDE.md`, "Design first").
- **When done:** put a "Measured" section at the top of this doc, as the
  octant and packed docs have, and update `docs/occluder/README.md`.
- **Conventions:**
  - conservative or nothing (on/off screenshots identical, `image_diff`);
  - tests in `graph/tests.rs` style, each rule broken on purpose once to
    show a test catches it;
  - memory-heavy runs in the `systemd-run` cage `CLAUDE.md` gives;
  - `perf` is blocked on this machine (`perf_event_paranoid` 4); use Tracy
    or timers.

## Where things stand (2026-12-17)

| | |
|---|---|
| walk | `SpaceGraph::cave_walk`: 10–16 µs, reads 160–244 KB, exactly today's reference walk |
| sky walk | 0.1–0.2 ms, undirected; decides which hidden parts cast no shadow |
| rock cube | removed |
| horizon | `horizon_hidden`, 4×4 column boxes per node solid from its floor, 360 sectors |
| pass | 1.3–7.1 ms with the horizon, 0.6–0.9 ms without |

**What the horizon still hides**, beyond the walk (screenshots, same pixels):

| view | hidden with → without the horizon |
|---|---|
| valley, spike, down | the same |
| slope | 2,487 k → 2,430 k |
| on the ground | 2,833 k → 1,704 k |
| sealed cave (dug) | 15,249 k → 14,701 k |
| **cave with a shaft to the sky** | **14,705 k → 1,826 k** |

From a cave joined to the sky the walk reaches the whole surface, and only
the horizon knows it is behind ground. Frame times were within noise
either way (the GPU is fragment-bound). So the horizon costs pass time and
earns its keep in two views.

**Tried before:** the portal-narrowed walk, carrying "the rectangle of a
face's open cells through each step", hid 3% more at 3× a walk of
milliseconds (`docs/culling.md`). The differences now:

- the walk is microseconds, so a few times more is nothing;
- portals come from where **two spaces meet** (mask AND), not from a face's
  open cells;
- the target is the horizon's views, which a rectangle walk wasn't measured
  against.

## Why it is sound

**Eye box.** Let E be the box of eyes the answer must hold for: the slack
ball's box, `eye ± slack`, the same slack the horizon uses. Every test
applies only when every eye in it is in open space (`surely_open`, as
today).

**1. A line crosses each face inside its link's portal.** A straight line
from an eye in E, through open space, from space A of node n into space B of
node m across face f, crosses the face plane at a point q:

- q lies in a face square that A touches and B touches: the square has a
  corner in each space (how the face masks are made, `SampleSpaces`);
- so q is inside the AND of the two face masks;
- so q is inside the bounding rectangle of that AND, which is the portal.
- Across levels the finer mask is put onto the coarser one's cells by OR
  (`project`), a superset, so the rectangle in coarse cells still holds q.

**2. Directions through a portal fit three angle ranges.** For eye e and
point q, the direction is q − e ∈ P − E, where P is the portal (a box flat
along f's axis). P − E is itself a box:

[P.min − E.max, P.max − E.min]

Project it onto the three coordinate planes (xy, yz, zx). In each plane it
is a 2D box:

- if it holds the origin, its directions are all of them (**full**);
- otherwise its directions form one arc of less than half a circle, between
  the angles of its 4 corners.

So the line's direction, projected onto each plane, lies in that plane's
arc. A line whose projection onto a plane is zero is not a problem: then
every box it passes holds the origin in that plane, and every arc there is
full.

**3. Along a path, intersect.** A line from e passes portals P1 … Pk on its
way to space S, so in each plane its angle lies in

arc(P1 − E) ∩ … ∩ arc(Pk − E)

That intersection is the path's **cone**: three arcs.

**4. Several paths into a space: merge outward.** A space reached along
several paths keeps the hull of their cones, plane by plane: the smallest
arc covering both, or full if that is half a circle or more. Any line
fitting one path's cone fits the merged one.

- When an arrival loosens a space's cone, the space is walked again.
- The same goes for the walk's existing direction bits (never step against a
  direction taken): merged by AND, so fewer exits are forbidden. When that
  set shrinks, the space is walked again too. `packed.rs`'s `every_arrival`
  already does this for directions.

**5. The target test.** A node's ground part (one mesh per node, whose box is
`CullData::bounds`, B) lists the spaces its mesh lies in. For each entered
space s:

seen(s) ⇔ ∀P[P ∈ {xy, yz, zx} : cone_P(s) ∩ arc_P(B − E) ≠ ∅]

and the part is hidden when no entered space of it is seen:

hidden(part) ⇔ ∀s[s ∈ spaces(part), s entered : ¬seen(s)]

A triangle in sight is reached by a line from some e ∈ E that ends at the
triangle, so in every plane the line's angle is in the space's cone and in
arc(B − E). One empty plane is enough to hide the part.

**6. What is unchanged:** the eye-in-open condition, the eye's space (exact,
from `SampleSpaces::space_at`), the meshed spaces, the sky walk, and the
assumption at level changes. The graph links exactly where `masks_meet`
says, and the same caveat holds: a fine tunnel that ends on a coarse face
whose samples are solid is linked the way today's walk links it.

## The datatypes

**Pseudo-angle.** A monotone stand-in for atan2 on [0, 4), with no trig. It
is used for every arc, quantized to a `u16` (65,536 steps for the whole
circle):

```rust
/// Monotone in the angle of (x, y): 0 along +x, 1 along +y, 2 along −x, 3 along −y.
fn diamond(x: f32, y: f32) -> f32 {
    if y >= 0.0 {
        if x >= 0.0 { y / (x + y) } else { 1.0 - x / (-x + y) }
    } else if x < 0.0 {
        2.0 - y / (-x - y)
    } else {
        3.0 + x / (x - y)
    }
}
```

Opposite directions differ by exactly 2, so "less than half a circle" means
a span under 2.

**`Arc`:** `{ lo: u16, len: u16 }` in quantized steps, with `len == u16::MAX`
meaning full.

- Built from a 2D box that excludes the origin: the 4 corner angles; the arc
  is the circle minus the largest gap between them (the corners can straddle
  the 0 / 4 seam). Rounded outward: lo down, end up.
- **Intersection:** two arcs under half a circle meet in one arc or none.
  Full ∩ a = a.
- **Hull:** the smaller arc covering both; full if that is half a circle or
  more. This keeps every non-full arc under half a circle, so intersection
  stays a single arc.

**`Cone`:** `[Arc; 3]` for the xy, yz and zx planes: 12 bytes. Full in all
three at the eye.

**`Portal`, per link**, in an array beside `links` (same index): the
bounding rectangle of the two face masks' AND, in world units on the face
plane:

- `Portal { plane: i32, u: [i32; 2], v: [i32; 2] }`: 20 bytes.
- The axis is f's normal; u and v are `face_axes(f)`, rows along the second
  axis and bits along the first, as `Face` is laid out.
- The plane is the face's coordinate.
- Kept in the coarser node's cells when levels differ.
- **Memory:** links in a view are on the order of 25–40 k (the walk reads
  160–244 KB of records and links), so about 0.5–0.8 MB of portals. That is
  past L2. Phase 1 measures it; node-relative `u8` coordinates (5 bytes a
  link) are the obvious shrink if it shows.

**Per space during a walk:** its cone (12 B), its direction bits, and whether
it is queued. In a `Vec` sized to the graph's records, allocated per walk
like `entered` (about 10 k spaces × 16 B = 160 KB).

## The algorithm

### Linking (cold, when a leaf changes)

In `leaf_links` and `meeting`, where a pair passes `tiles & their_tiles != 0
&& rows.meets(…)`, also work out the portal:

1. the rows where the AND is non-zero, first and last (v range);
2. the OR of those ANDs, its lowest and highest set bit (u range);
3. into world units from the frame node's `min()` and `step()`:
   `u = [min_u + c0·step, min_u + (c1 + 1)·step]`, and the same for v;
4. the plane coordinate from the source node and face.

Push it into `portals` beside the link, in the same order. Compaction moves
portals with their links. For the eye's space, whose links `meeting` works
out per walk, it returns portals too.

### The walk (hot, per pass)

The same queue and visit as `SpaceGraph::walk`, carrying cones:

1. **Seeds:** the eye's space, with a full cone and no directions taken. As
   today, if no space of the eye's leaf matches, all of them are seeds.
2. **Pop a space s.** For each face f whose opposite isn't in its directions,
   for each link t of (s, f):
   - c' = cone(s) ∩ arcs(portal(t) − E), plane by plane. If any plane is
     empty, skip: no line gets through this opening along this path;
   - **visit t with c'** and directions | f:
     - not entered before: enter it, store c', queue it (dead ends:
       store, don't queue, as today);
     - entered before: merge (hull of cones, AND of directions); if
       either loosened, queue it again.
3. **Then the answers, per entered space and its cone:**
   - **ground parts:** hidden by the test above, using `CullData::bounds`.
     Parts listing only `NO_SPACE` (seams) keep today's rule: drawn if
     their leaf is reached;
   - **unseen pieces** (`unseen`): a piece of an entered space counts as seen
     only if its box (20-cell piece, `pieces.rs`) fits the space's cone.
     This replaces the `!behind.contains(k)` filter, and builds fewer caves;
   - **stand-in faces** (`stand_in_faces`): only faces whose patch box fits
     the cone of a reached space touching them.
4. **The landing rule stays:** a pass's answer holds for eyes within
   `slack`; if the eye has gone further when it lands, the directional part
   is dropped (fall back to the topological answer, as `behind.clear()`
   does now).

**Order.** FIFO as today. Count re-queues in the bench. If they are many, a
queue ordered by distance from the eye (nearest first) makes most arrivals
come before a space is expanded.

**Cost estimate (not measured).** Per link followed: one box subtraction,
12 pseudo-angles (a division each), 3 intersections, about 100 ns.
Following 10–20 k links that is 1–2 ms worst case, against the horizon's
0.7–6.2 ms. Easy savings, if needed:

- skip planes already full where the portal's arc is full too (near the
  eye, most);
- skip a target whose stored cone already covers c' (compare first, store
  nothing).

## Phases

**Phase 1: one portal per link, one cone per space.** In the crate and the
bench. Measure against the horizon. Also count how often a link's AND is
**several separate patches**, and how much larger the bounding rectangle is
than the patches it covers.

**Phase 2: only if phase 1 loses to the horizon in a view.** The likely
reason is this: the surface air space includes every cave that opens to the
surface, so between two surface nodes the AND can be the sky above a ridge
**and** a cave mouth lower down on the same face. One rectangle round both
covers most of the face, and the narrowing over the ridge is lost. Then:

- **up to K portals per link** (K = 2–4), one per connected patch of the AND
  (patches found by a flood fill over the AND's rows, the smallest merged
  until K remain);
- **up to K cones per space**, kept apart instead of hulled: an arrival adds
  its cone; past K, the two closest are hulled.

A space is seen when any of its cones passes the target test. Merging by
hull only when needed keeps the over-ridge cone separate from the cave
mouth's.

**Phase 3: wiring in, only after the user agrees.** The walk's cones in the
pass. The horizon goes if the sight walk hides at least as much in every
view. `tops` and `roofs` stay either way: `surely_open` reads them.

## Tests

- **Arcs:**
  - `diamond` monotone against atan2 over random directions;
  - `Arc::of_box` against brute force (sample many points in the box, all
    inside the arc; the arc no larger than the sampled range plus rounding);
  - seam-straddling boxes, and boxes touching the origin (full);
  - intersection and hull against brute force on a fine circle grid.
- **Portals:** random fields and generated nodes, gaps 0–2: for random
  straight segments through open space from space A to space B across a face
  (the ray caster the graph tests use), the crossing point is inside the
  link's portal.
- **Degenerate walk:** with every portal the whole face and E huge, the sight
  walk enters exactly what `SpaceGraph::cave_walk` enters.
- **Soundness, brute force:** extend the graph and sample-space ray-cast
  tests. Eyes sampled in E. Every triangle a ray reaches without crossing
  another triangle belongs to a node whose part is not hidden, and every
  piece it lies in counts as seen. Scenes:
  - a ridge between two valleys (the horizon test's scene);
  - a cave with a vertical shaft to the surface;
  - the corridor with a hole to the right (`octant-walk.md`'s map, in 3D);
  - noise and generated nodes, including diagonally pinching tunnels;
  - mixed levels (gaps 1 and 2) with tunnels across the level change.
- **Two routes:** a space reachable through two windows, a target visible
  only through the second. It must be seen, which tests the merge and the
  re-queue.
- **Motion:** eyes at the corners of E, not just its centre.
- **Each rule broken once:** intersect where it should hull, round inward,
  drop the re-queue, take portals from one side's mask instead of the AND.
  A test must fail each time.
- **In the game (phase 3):** on/off screenshots identical in the seven views
  (valley, spike, down, slope, on the ground, sealed cave dug, cave with a
  shaft), and `tri_census` finds nothing hidden in sight.

## Bench and measurements

`isosurface_bench -- sight` (or added to `-- culling`). Use the existing
five views, and add the two the horizon matters in: **on the ground** and
**the cave with a shaft** (the eyes of `docs/culling.md`'s table; dig the
shaft with `ATLAS_DIG`'s spheres if the bench has no shaft of its own).

**Per view:**

| | |
|---|---|
| hidden triangles | graph walk alone; walk + horizon; sight walk; sight walk + horizon |
| pieces counted seen | walk + horizon filter, against sight walk (fewer caves built) |
| time | graph walk, horizon, sight walk; re-queues; links followed |
| portals | links with more than one patch (share); rectangle area ÷ patch area; portal bytes |

**Go / no-go:**

- **The horizon goes** if the sight walk alone hides at least as much as walk
  + horizon in every view (within a few percent; the user's threshold), at
  no more pass time than walk + horizon.
- **Phase 2** if it loses in a view and links with several patches are common
  there.
- **Keep the horizon** if phase 2 still loses. Then the sight walk stays only
  if it adds enough beyond walk + horizon: the corner cases, and fewer caves
  built.

## Risks and unknowns

- **Patches** (phase 2 above): the main unknown.
- **Coarse arcs:** three projected arcs are a box of directions, looser than
  a true cone for diagonal views. Diagonal ridges will hide less than
  straight ones. The horizon's 360 sectors are finer in azimuth. If that
  matters, a small elevation-per-azimuth profile per space (8–16 sectors) is
  the next step, at more memory per step.
- **Re-queues:** many routes with growing cones could walk spaces again
  often. Measure; order by distance if needed.
- **Big portals near the eye:** in open air the portals are whole faces and
  narrow little. The gain is at ridges, shafts and corners, which is where
  the horizon's two views are.
- **Coarse levels:** a coarse node's face squares are big, so its portals are
  coarse. Far ridges narrow less. The horizon has the same issue with
  coarse boxes.

## Where it goes

- `crates/visibility/src/sight.rs`: `diamond`, `Arc`, `Cone`, the box-to-arcs
  function, the walk on a `SpaceGraph`, the target tests; with
  `sight/tests.rs`.
- `crates/visibility/src/graph.rs`: `portals` beside `links`, filled in
  `leaf_links` and `meeting`, moved by `compact`; an accessor for the sight
  walk.
- `examples/isosurface_bench.rs`: the `sight` section.
- Later (phase 3): `src/visibility/mod.rs` uses the sight walk's answers and
  drops `horizon_hidden` if the numbers say so.

**Not in scope:** `octants.rs`, `zones.rs` and `shadows.rs` (no-go, kept for
the probe). Deleting them is a separate question for the user.
