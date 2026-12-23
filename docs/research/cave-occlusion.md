---
status: superseded
updated: 2026-12-22
superseded_by: docs/cave-mouths.md
---

# Cave occlusion: what the research offers, and one measured change

Superseded by `docs/cave-mouths.md` (2026-12-16).

Research, 2026-12-15. It asked what papers, shipped engines and open-source
voxel games do about conservative occlusion and "don't build what can't be
seen" for caves in a streamed, LOD'd marching-cubes terrain. A research
workflow searched five angles, fetched 21 sources and checked each claim
three times against counter-evidence (17 confirmed, 8 refuted). Then one
idea was measured on our code.

**No source has a drop-in method.** The literature on from-region
visibility is 2.5D cities with offline view cells. Nothing in it measures 3D
caves with an eye that moves every frame. What it gives is a diagnosis of
why our tests fail, and one lever we haven't pulled (occluder fusion).

**One change measured well.** The rock test's allowance for eye motion can
be widened across each cube face instead of thickened along it. Taking a
box as hidden when either rule hides it is sound. It never hides less than
today. When moving fast or diving it hides much more: at the ticket's view,
120 u/s goes from 13% to 30% of triangles hidden, and diving at 60 u/s from
47% to 61%. The rock tests take about twice as long while moving. The same
cube decides which cave pieces count as seen (step 4 of
`docs/visibility.md`), so this also means fewer caves built while flying.

## Why our tests fail, in the literature's terms

**The cave walk is Minecraft's, at a finer grain.** Checchi's "advanced
cave culling" flood-fills each 16³ chunk, keeps 15 bits (which pairs of
faces connect), and walks chunks breadth-first, never against a direction
taken ([Checchi 2014, part 1](https://tomcc.github.io/2014/08/31/visibility-1.html),
[part 2](https://tomcc.github.io/2014/08/31/visibility-2.html)). Ours keeps
each open space with a 60×60 mask per face, and crosses only where the open
cells meet. Adopting his version would add nothing.

- He reports culling "from 50% to 99%" of geometry. That figure is
  anecdotal: no scenes or distances are given, and it was measured on
  Pocket Edition in 2014.
- It depends on caves that rarely reach the sky. In 80–86% of our chunks one
  space touches all six faces, so our walk keeps 97–98%.
- A later write-up names the same weakness the "Ravine Problem": the walk
  follows bent paths no line of sight could take
  ([cod.ifies.com](https://cod.ifies.com/voxel-visibility)).

**From a region of eyes, single occluders hide almost nothing.**

- In Koltun, Chrysanthou and Cohen-Or's London model, single buildings hid
  under 2% from a 640×400 m view cell. Fused "virtual occluders" hid over
  85% ([Koltun et al. 2000](https://articles.tomasparks.name/publications/Koltun2000.pdf)).
- Cohen-Or's survey: "a convex occluder is effective only if it is larger
  than the viewcell"
  ([Cohen-Or et al. 2003](https://www.sci.utah.edu/~csilva/papers/tvcg2003bcr.pdf)).
- Our rock is one-unit cells, and the motion box is several cells across.

**The rock test's collapse under motion is Wonka's erosion lemma.**

- The lemma: shrink (erode) the occluders by the set of eye moves, then
  test from one point. The answer then holds for every eye in that set
  ([Wonka et al. 2001, Lemma 5.1](https://www.cg.tuwien.ac.at/research/vr/instantvis/eg2001paper7_final.pdf)).
- `blocked_before` already does this: every footprint must be rock grown by
  the motion box. So "erode instead of growing footprints" changes nothing.
  The verifiers refuted that proposal 0–3.
- The cost is thickness. Measured at one eye (-795, 131, -194), with
  isotropic boxes:

  | motion box | still | ±0.5 | ±1 | ±2 | ±4 |
  |---|---|---|---|---|---|
  | parts hidden | 18.7% | 7.9% | 4.4% | 1.0% | 0.0% |

## Motion should cost width, not thickness (measured)

This rule was worked out here from the lemma's proof, not taken from a
source.

**Today's rule** moves the scene by −v for an eye moved by v. The tested
box grows by the motion box, and so does each pixel's footprint, in all
three axes. A pixel therefore needs rock as thick along its face's axis as
the motion box is long, plus a cell. The game's box is long along the
velocity (`src/visibility/mod.rs`: about 60 ms ahead, 1.25 times that).
Flying forward, it is long exactly along the axis of the faces you look
through.

**The lateral rule.** Take a face with axis a, and a plane across that axis
at depth t from the eye.

- The line from the eye to a point x beyond the plane crosses it at p.
- The line from a moved eye (eye + v) to the same x crosses it at
  `p + (1 − σ)(v⊥ − k·m)`, where:
  - m is v's part toward the face, and v⊥ its parts across;
  - k is the first line's slope across the axis (each part in −1..1 within
    a face);
  - σ (0 ≤ σ < 1) is how far along the second line the plane lies.
- So growing the pixel's footprint across the axis by every value of
  `v⊥ − k·m` (and 0) covers every moved eye. Only the one layer of cells the
  plane cuts must be rock.
- Two conditions: the plane must lie in front of every moved eye
  (t > `NEAR` + the most m), and the tested box is not grown, since the line
  ends at x itself.

The algebra, along one axis b across the face:

- Put the eye at depth 0, x at depth L, and the plane at depth u. The first
  line crosses the plane at `e_b + k·u`.
- The second line starts at depth m, offset v_b. Its slope is
  `k' = (k·L − v_b) / (L − m)`, so it crosses at `e_b + v_b + k'(u − m)`.
- With `σ = (u − m) / (L − m)`, the difference is
  `v_b(1 − σ) + k(L·σ − u)`. Since `L·σ − u = −m(1 − σ)`, that equals
  `(1 − σ)(v_b − k·m)`.

**The two rules don't nest.**

- The lateral rule needs footprints wider, by up to |v⊥| + |m| at a face's
  corners. Today's rule needs them only |v⊥| wider, but thick.
- Each hides boxes the other doesn't, and both are sound. So a box hidden
  by either rule is hidden.

**Checks** (in a scratch copy; the diff applies to the working tree as of
this date):

- **A new brute-force test**, `hidden_boxes_are_behind_rock_wide`:
  - two scenes: random blobs, and thin slabs pierced by shafts (ground over
    caves);
  - motion boxes of ±2, ±4, 8 long and 6 long;
  - 57 eyes per box (27 on its grid, 30 random);
  - truth is the game's rock: a line is blocked where it passes a cell with
    eight solid corners.

  No hidden box was in sight from any eye:

  | scene | today's rule | lateral rule |
  |---|---|---|
  | blobs | 968 boxes hidden | 1,523 |
  | thin slabs | 4,574 | 8,163 |

- **The existing brute-force test passes too.** Its truth is stricter: the
  solid cells, which `map` dilates into rock.
- **One existing assertion changes.** `rock_hides_what_is_behind_it` says a
  4-thick, 40-wide wall doesn't hide a box from an eye moving ±2.5. It does:
  every such line crosses the wall. It recorded the old rule's limit.
- **`tri_census`:** in every run, no hidden part had a triangle in sight
  from the eye.

**Measured with the game's box** (velocity × 62 ms × 1.25, margin 0.25 +
15%; triangles in hidden parts, 5×5×5 level-0 nodes round the eye):

| ticket view (-12981, 24, -16031) | today | lateral | either |
|---|---|---|---|
| still | 83.9% | 83.9% | 83.9% |
| 15 u/s level | 79.9% | 74.8% | 79.9% |
| 60 u/s level | 72.8% | 66.4% | 74.6% |
| 120 u/s level | 13.3% | 11.3% | **30.2%** |
| 60 u/s diving at 45° | 46.5% | 59.4% | **61.0%** |
| 60 u/s straight down | 52.1% | 64.5% | **64.5%** |

| mountain (-795, 131, -194) | today | lateral | either |
|---|---|---|---|
| still | 18.4% | 15.0% | 18.4% |
| 30 u/s level | 4.3% | 4.7% | 4.7% |
| 60 u/s level | 1.2% | 4.3% | **4.3%** |
| 120 u/s level | 0.2% | 0.9% | 0.9% |
| 60 u/s straight down | 0.9% | 1.4% | 1.4% |

**Cost.** Both cubes run, and the second only tests boxes the first didn't
hide. On one thread, the census's block tests took 23–47 ms under today's
rule and 37–95 ms under "either": 1.6–2× while moving. Still, "either"
equals today's rule in both views, so a still eye can skip the second cube.

`tri_census` counts parts the old way, one per node and open space, so the
percentages are at that grain, not whole chunks. The rules compare the same
way at either grain. The raw outputs are in
`cave-occlusion-notes/census-*.txt`.

## Occluder fusion: count hidden space as rock (next to try)

Schaufler, Dorsey, Decoret and Sillion's volumetric visibility gives the
lever for thin, holed walls
([Schaufler et al. 2000](https://www.cs.princeton.edu/courses/archive/spr01/cs598b/papers/schaufler00.pdf)).

- **The rule.** No eye in the view cell can tell whether space hidden from
  all of it is rock or air. So once space is proven hidden, it may count as
  rock: "blocker extension can proceed into hidden voxels just as into
  opaque voxels" (§4.3).
- **What it fuses.** Separate, non-convex occluders join into bigger ones.
  Two staggered walls, each with holes, fuse once the air behind the first
  is proven hidden.
- **How it runs.** Blockers are axis-aligned boxes grown from opaque voxels,
  processed from the view cell outwards, largest first, against shafts
  between the view-cell box and the blocker.
- **Measured.** It stayed conservative against point sampling in a 2.5D
  city. Under 1 s per view cell on 2000 hardware, offline. It has never
  been measured per frame with a moving eye.
- **The fit.** Our rock with its 4³ brick summaries is the kind of
  watertight voxel volume it needs. Combining it with the lateral rule
  (erode rock ∪ proven-hidden air) is our reasoning, not the paper's.
  Nothing is measured.

Wonka's earlier fusion method
([Wonka et al. 2000](https://www.cg.tuwien.ac.at/research/vr/occfusion/wonka_EGWR2000.pdf))
tests from point samples spaced over the eye region, and hides only what
every sample hides. On our terrain it can hide no more than one sample at
that spacing: 8–11% of parts at the mountain eye. Each sample also costs a
cube march, and you may count sampling eye positions as the sampling you
ruled out.

## Portals at constrictions: the structure our walk lacked, not usable as published

**Haumont, Debeir and Sillion** (Eurographics 2003) generate cells and
portals from a volume
([paper](https://hal.science/inria-00510188v1/file/mcp.pdf)):

- A 3D watershed on the inverted distance-to-geometry field: each local
  minimum floods into a cell. Where two cells would merge, a planar
  rectangle at the pinch becomes a portal.
- Open outdoor space with no enclosed minima stays one region with no
  portals. Underground rooms get cells and portals: their stone landscape
  scene got 22 cells and 13 portals.
- Sky as one region and caves behind portals at their mouths is exactly
  what our chunk-face portal walk lacked (it hid 3% more and tripled the
  pass, `gpu-fragment-bound`).

**Why not now:**

- It is offline and static: portal detection took 18.5–182 s, and over 2 h
  for Soda Hall.
- Nothing in the paper covers streaming, LOD or edits.
- Every automatic portal finder over-segments and needs a merge step.
  - Haumont's adds redundant portals.
  - Voronoi room segmentation needs five hand-tuned merge heuristics
    ([Bormann et al. 2016](https://whiteoak.umd.edu/roswiki/attachments/ipa_room_segmentation/article.pdf)).
  - Umbra merges cells by measuring occlusion with random rays, which is
    the sampling you ruled out
    ([US9342924](https://patents.google.com/patent/US9342924), expired).

**Umbra's runtime avoids the cost that sank ours.** It doesn't clip the
frustum recursively through portals, which can blow up exponentially. It
walks the cell graph mostly breadth-first, rasterises portal rectangles
into a 1-bit coverage buffer, and tests against a software depth buffer
built during the walk. But it is conservative only for a camera with a
collision radius ("smallest hole"). A noclip camera inside rock breaks that
assumption.

## Shipped games

**Distant Horizons** seals caves when it builds LOD data, not at runtime
(`FullDataToRenderDataTransformer.setRenderColumnView`,
[source](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/raw/main/core/src/main/java/com/seibel/distanthorizons/core/dataObjects/transformers/FullDataToRenderDataTransformer.java)):

- **The rule.** An air point with no sky light, below Y 60, under a fully
  opaque block, is filled by stretching that block down. Nothing is built
  for those caves.
- **Its limits.** It isn't conservative: its config warns of "overhangs or
  walls for floating objects". Its HIGH and EXTREME presets turn it off.
- **The fit.**
  - Our `sky_light` drops one level a sample from 15 and stops at node edges.
    At level L it would leave mouths open for about 15·2^L units and seal
    deeper.
  - It goes against the 2026-12-14 decision that caves are carved at every
    step and the culling decides what is drawn.
  - Step 4's pieces do the same job conservatively, so this is the fallback
    if coarse caves still dominate after step 4.

No claim about Sodium, Nvidium, Voxy, Vintage Story, 7 Days to Die, Space
Engineers, Astroneer, Deep Rock Galactic, Teardown, Enshrouded or No Man's
Sky survived verification. That says nothing about whether they have
something.

## GPU occlusion

No claim about two-phase hierarchical Z (HiZ), meshlet culling or Intel's
Masked Occlusion Culling survived verification for a fragment-bound GPU.
What we have measured stands:

- Bevy's experimental two-phase culling was slower here (`ATLAS_GPU_CULL=1`).
- Hidden triangles barely cost GPU time (`gpu-fragment-bound`).
- GPU culling also can't keep caves out of memory, which is the goal.

## The debug view

A conservative culler always submits more than is visible, so wire mode
will always show caves under the ground. To see only what is truly visible,
draw the wire against the depth buffer (hidden-line removal), as ticket
option 1 says (`docs/plans/caves-drawn.md`). That is separate from making
the culling tighter.

## Recommendation

1. **"Either rule" while moving.** It is sound, it is measured, and it
   reaches step 4's seen test with no other change.
   - A still eye keeps today's rule alone.
   - Change the ±2.5 assertion, and add the wide brute-force test, its truth
     the rock cells.
   - Measure the pass time, the pieces built on a flight (`scripts/perf.py`)
     and pops (`examples/pops`).
2. **Find out why a still eye hides so little at the mountain.** There the
   rock test hides 18% of triangles from a still eye. Only 31% are in parts
   with any triangle in sight, so 69% could be hidden. The cause isn't
   measured: candidates are the 8-sample blocks, comparing depths at a box's
   nearest point, and thin rock between caves.
3. **Then try Schaufler's fusion** in the cube. It is unmeasured; its cost
   per pass is the open question.
4. **Not now:** watershed portals (offline, static, over-segmenting),
   Distant Horizons' sealing (not conservative; against the 2026-12-14
   decision), GPU HiZ (slower here; can't save memory).

## Open questions

- How much of the gap in recommendation 2 is block size, and how much is
  rock?
- Does hidden-space-as-rock in the cube recover a useful share of what a
  still eye hides, from a moving eye, within the pass budget?
- Could watershed portals be built per node and kept up to date across node
  faces, levels and edits? Would a walk with Umbra's coverage buffer stay
  near today's 6 ms pass?

## Refuted along the way

- Durand's extended projections, as described, and the claim that their
  depth-map pyramid maps onto our cube (0–3). This note says nothing about
  that method.
- "Keep the cube's eye exact and erode the rock instead": our test already
  does that erosion.
- A distance-transform room-segmentation claim, and a claim about Umbra's
  flood-filled cells.
