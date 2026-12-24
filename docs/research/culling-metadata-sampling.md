---
status: current
updated: 2026-12-24
---

# Finding visible chunks by sampling rays, and streaming only those

**Question.** How do systems find visible cells by sampling rays, and stream only
those without holes? For a plan of a few thousand rays a frame from the eye, a
hold time, and building only visible chunks. Extends
[cave-occlusion](cave-occlusion.md) and
[occluder-policies](../occluder/occluder-policies.md); not repeated here.

**Answer.** Uniform rays alone are the weakest sampler measured: guided samplers
mutate from what was already hit. No engine read here lets a miss leave a hole:
a coarser version stays resident and stands in. Visible things are trusted for a
few frames with staggered re-tests. Occluded shadow casters need a rule of their
own.

Numbers are **reported** (a source), **atlas** (measured in this project, taken
from its docs) or **estimated** (worked out here). None was measured for this
note.

## Ray sampling and its error

Aggressive visibility means the set found is a subset of the true one, so it errs
by hiding visible things
([Nirenstein and Blake 2004](https://people.cs.uct.ac.za/~edwin/MyBib/2004-nirenstein.pdf)).

- **Their error** (from-region, offline, hemicube renders, not rays): on average
  0.12–0.89% of the image wrong, worst frame 1.0–6.3% (reported). A small average
  hides large single frames.
- **Guided Visibility Sampling** (Wonka 2006) is stochastic ray shooting with ray
  mutation; its abstract claims over 100 times the sampling efficiency of earlier
  work ([project page](https://www.cg.tuwien.ac.at/research/publications/2006/WONKA-2006-GVS/)).
- **GVS++** ([Koch and Wimmer 2021](https://www.cg.tuwien.ac.at/research/publications/2021/KOCH-2021-GVS/KOCH-2021-GVS-author%20version.pdf))
  describes and improves it:
  - random rays (shifted Halton points) find seed triangles;
  - *border sampling*: rays at an enlarged outline of each new hit, flood-fill
    like;
  - *reverse sampling*: where such a ray is stopped short, or hits nothing, move
    its origin to see past the blocker;
  - repeat until a round finds fewer than T new triangles.
- **Guided against random**, same time budget, average wrong pixels of 1000×1000
  (reported, RTX 3080):

  | scene, budget | GVS++ | GVS on GPU | random rays |
  |---|---|---|---|
  | canyon, 100 ms | 0.09 | 29 | 235 |
  | power plant, 1 s | 2.85 | 22 | 34 |
  | city, 500 ms | 0.50 | 2.9 | 20 |
  | bistro, 2 s | 5.4 | 37 | 85 |

- 99.5% of the final set came from the first random round plus its exploration;
  what was left was small or seen from only part of the region (reported).
- The scale is not ours: 10⁷ random rays a batch, triangles as targets. With
  30 ms it still averaged 190 wrong pixels (reported).
- **Adaptive global sampling** ([Bittner et al. 2009](https://dcgi.fel.cvut.cz/home/bittner/publications/agvs/index.html))
  lets one ray count for every view cell it crosses and mutates rays; over 10×
  faster than cell by cell (reported, abstract only). For us (inference): a hit
  should count for every chunk surface the ray passes to the hit and every eye
  position it serves.

## How many rays before a sliver is seen (all estimated)

Assumed: 1920×1080, 45° vertical field, so the view is about 0.92 sr, 7% of the
sphere, and a pixel about 4.4·10⁻⁷ sr.

| 4000 rays a frame | one ray per | covering radius if evenly spread |
|---|---|---|
| over the whole sphere | ~7000 pixels | ~0.035 rad, ~45 px |
| all inside the view | ~500 pixels | ~0.0094 rad, ~12 px |

- Covering radius: ideal hexagonal cover, r = √(2A / (3√3·N)). Real point sets
  are worse. A disc smaller than r can be missed for ever by a fixed set.
- With independent random rays, expected hits are N times the target's share of
  the area sampled, and 99% detection needs 4.6 expected hits.
- A sliver 1×200 px: about 0.39 hits a frame with all rays in view (99% by 12
  frames); 0.028 over the whole sphere (about 160 frames).
- So rays should go where they matter: the view (and where it is turning), with
  a thin share outside it; then toward silhouettes of what was hit.
- 4000 rays over 1300 chunks is about 3 a chunk a frame, and near chunks take
  most of them.

**Direction sets.** A spherical Fibonacci lattice has cap discrepancy at most
44·√(8/N), proven, and about N^(-3/4) observed; random points give N^(-1/2)
([Aistleitner, Brauchart, Dick](https://ar5iv.labs.arxiv.org/html/1109.3265),
reported). The bound is for equal-area error, not the largest gap, and a lattice
is built for one fixed N. For progressive coverage use a sequence that keeps
filling gaps (Halton with a random shift, as GVS++ does) or turn the set each
frame (that a turn suffices is not verified).

**Target side.** atlas's baseline aims lines at points of each chunk's surface
(`crates/visibility/src/seen.rs`), so its odds follow the share of the *chunk*
that shows, not screen area: it can miss when under about 1% shows
([culling.md](../culling.md), atlas). Eye rays and target points fail on
different cases.

## Holding what was seen

[CHC++](https://www.cg.tuwien.ac.at/research/publications/2008/mattausch-2008-CHC/mattausch-2008-CHC-draft.pdf)
(occlusion queries, not rays; the timing rules carry over):

- A node found visible is assumed so for n frames; 5–10 was robust (reported).
- The first re-test after turning visible is at a random offset in (0, n), then
  every n, so re-tests don't bunch.
- The chance that a node keeps its state rises with how long it has held it,
  roughly 0.99 − 0.7·e^(-i) for i frames (reported fit). Newly hidden nodes
  deserve more rays than long-hidden ones.

The baseline already keeps a last-seen point and re-tests a quarter a frame
(`seen.rs`). Seconds-long holds for resident meshes are atlas's own choice to
measure; no source read gives a sliver-safe hold time.

## Streaming by what rays touch, without holes

- **GigaVoxels** ([Crassin et al. 2009](https://maverick.inria.fr/Publications/2009/CNLE09/CNLE09.pdf)):
  rays report which nodes they used and which lack detail; the CPU loads those
  and evicts the least recently used. Hidden data is never asked for.
  - Missing detail: use a coarser level; wait only if none is good enough.
  - One subdivision request per ray. Uploads have a per-frame budget.
  - A still camera converges "within a few frames" (reported).
  - A ray can list only a few nodes, so rays are grouped and frames rotated; the
    list is de-duplicated before readback; overflow waits a frame.
- **Virtual texturing** ([Mittring 2008](https://www.advances.realtimerendering.com/s2008/SIGGRAPH%202008%20-%20Advanced%20virtual%20texture%20topics.pdf)):
  lower mips are loaded first and stay as fallback. Feedback from the view is
  several frames late, and newly uncovered parts are blurred meanwhile. It
  returns the smallest set but "offers no good prediction": combine it with a
  distance-based guess and allow for quick turns.
- **Cesium for Unreal** ([2022](https://cesium.com/blog/2022/08/18/occlusion-culling-cesium-for-unreal/)),
  the closest to ours:
  - not loading hidden tiles left holes when the camera uncovered them; the fix
    was to **stop refining** a hidden tile, not to skip it;
  - no descent while a tile's occlusion result is pending; results come 2–3
    frames late;
  - tiles loaded: 93 → 51 in one view, −31% on a street-level flight, −17% on a
    typical one, little from the air (reported).
- **Aokana** ([2025](https://arxiv.org/html/2505.02017v1)) picks what to stream
  by distance, not by visibility; its Hi-Z culling re-tests last frame's rejects
  against the current depth.
- **Nanite**: an always-resident root page as fallback. **Not verified**: seen
  only in a search summary of
  [Karis 2021](https://advances.realtimerendering.com/s2021/Karis_Nanite_SIGGRAPH_Advances_2021_final.pdf),
  which was too large to open.

## Terrain horizons that also skip loading

- [Lloyd and Egbert 2002](https://scholarsarchive.byu.edu/facpub/1070): an
  occlusion horizon over a terrain quadtree, front to back, 2–4× frame rate with
  heavy occlusion (reported). Abstract only; whether it skips paging is unknown.
- [Cesium's horizon culling](https://cesium.com/blog/2013/04/25/horizon-culling/)
  is the planet's ellipsoid, not mountains.
- atlas's walk (`far.rs`) already skips building: 14–27% fewer far nodes
  ([culling.md](../culling.md), atlas).
- A published terrain LOD that skips *loading* mountain-hidden nodes, with
  measurements: not found.

## Shadow casters out of view

- [Bittner et al. 2011](https://www.cg.tuwien.ac.at/research/publications/2011/bittner-2011-scc/bittner-2011-scc-draft.pdf):
  mark in light space where *visible* receivers are; draw only casters that the
  light sees and that overlap the mark. 3–10× in large city scenes, 1.5–2× in a
  game scene (reported, with shadow rendering as a large cost).
- So camera-hidden does not mean droppable. The baseline keeps the mesh and moves
  it to a layer only the sun sees ([culling.md](../culling.md)). Under "hidden
  chunks keep a few hundred bytes" that mesh is gone.
- Options (inference, unmeasured):

  | rule | cost |
  |---|---|
  | rays from seen points toward the sun; what they hit is a caster, built | extra rays; misses as camera rays do; redo as the sun moves |
  | keep a coarse mesh of hidden chunks for the sun | memory; shadow edges differ from the fine surface |
  | keep hidden chunks up-sun of seen ones, by box sweep | conservative; builds more than needed |

## What fits atlas

| option | gains | costs |
|---|---|---|
| A. uniform eye rays only | simplest, work fixed per frame | the worst sampler measured; slivers ~tens of px |
| B. A plus mutation: rays beside new hits, past silhouettes, in the view first | GVS's gain without new data | state per hit; tuning |
| C. B plus the baseline's target points for hidden chunks near seen ones | covers both failure kinds | points must come from compact data, not samples |

C fits best (judgement, not measured): atlas has C's second half. In every
option:

1. Never leave nothing: draw a chunk until it has been *tried enough*, and keep a
   coarse parent resident where detail is not yet built. Hidden should mean
   "don't refine or don't build", as in Cesium.
2. Look ahead: the eye as it will be, and the turn (the baseline's 0.4 s).
3. Count a chunk whose build is pending as transparent to rays, or what is behind
   it pops when it arrives (inference).
4. Measure error as wrong pixels and largest connected wrong region per frame,
   against culling off; averages hide the bad frames (Nirenstein's metrics).

## Not found or not read

- Wonka 2006 and Bittner 2009 bodies (PDFs not readable here).
- Brickmap engines' feedback buffers (van Wingerden) and Voxy's unload rule.
- Any measured miss rate for a few thousand eye rays a frame on terrain.
- A dispersion (largest gap) comparison of progressive sphere sequences.
