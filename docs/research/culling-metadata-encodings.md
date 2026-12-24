---
status: current
updated: 2026-12-24
---

# Small encodings for "does a sight line pass this block"

**Question.** Which data of a few to a few hundred bytes per chunk can outlive
the samples and mesh, and say whether a ray passes, stops or may touch surface?

**Answer.** No source opened here has one that does this for culling. The
usable parts are: AND-reduced occupancy (proves "stops"), OR-reduced occupancy
(proves "passes"), one bit per face-to-face shaft, inner slabs, and a mask
dictionary. Ray-tracing structures (SVDAG, 64-tree) are far larger and built to
find hits, not to prove blocking.

Not repeated here: face connectivity and holed slice masks
(`cave-occlusion.md`, `docs/occluder/occluder-policies.md`).

Numbers: **R** reported by the source, **E** estimated here (arithmetic for
60³ cells, nothing measured or built). Baseline: the 32 KiB sample mask.

## What a coarse bit can prove

This section is reasoning, not sourced.

| coarse bit means | proves a ray stops | proves it passes | used alone |
|---|---|---|---|
| all solid (AND) | yes, where set | no | sound occluder; loses thin rock |
| any solid (OR) | no | yes, where clear | sound skipping; unsound occluder |
| majority, average | no | no | neither is proven |
| both AND and OR (3 states) | yes | yes | "mixed" says: look finer or assume open |

- Culling only needs "stops" to be proven. "Unknown" counts as open.
- OR or majority reduction marks a tile solid over a hole
  (`occluder-policies.md`, "Seven shortcuts").
- For a bundle of rays (eye box to target) the ray mask flips too. To prove
  "passes", AND an over-estimate of the cells crossed with the OR mask. To prove
  "stops", every ray must cross some solid cell: one AND of two masks does not
  show that, except for cells that every ray of the bundle crosses, or a whole
  solid cross-section of it.
- Precedent for the third state: opacity micromaps store 2 bits per
  micro-triangle, transparent, opaque, or two kinds of unknown; unknown goes to
  an exact test, and a forced 2-state mode rounds it to one side
  ([Vulkan spec, ray traversal](https://docs.vulkan.org/spec/latest/chapters/raytraversal.html)).

## Options

Bytes are per chunk. "Stops" means the data can prove blocking.

| encoding | bytes | build | query | stops / passes |
|---|---|---|---|---|
| AND tiles, 12 cells (5³) | 16 E | ~10 µs E | ≤ 13 bit tests E | yes / no |
| AND tiles, 6 cells (10³) | 125 E | ~10 µs E | ≤ 28 E | yes / no |
| AND tiles, 4 cells (15³) | 422 E | ~10 µs E | ≤ 43 E | yes / no |
| the same, 3 states | twice E | twice E | same E | yes / yes |
| face-patch shafts, N = 2 per face side | 30 E | unknown | 1 bit E | by definition chosen |
| face-patch shafts, N = 4 | 480 E | unknown | 1 bit E | the same |
| inner slab, one per octant | 32 E | unknown | 8 slab tests E | yes / no |
| 4³ brick mask | 8 per brick R | OR of children R | LUT + AND R | as built |
| brick mask dictionary index | 1 per brick R | pick from 256 R | +1 lookup | as built |

How the estimates were counted:

- A tile of t cells needs all (t+1)³ samples solid, the shared boundary samples
  included. Bytes are (60/t)³ bits.
- Build: 64×64 rows of u64, a few shift-ANDs along x and row ANDs along y and z,
  so some 25k word operations.
- Query: a straight line crosses at most 3n − 2 cells of an n³ grid.
- The catch: rock thinner than about t cells can vanish, and a hill loses up to
  t cells of crust at each side of its silhouette. At level L that is t·2^L
  units.

### Occupancy trees and DAGs

| structure | size (R) | build (R) | speed (R) |
|---|---|---|---|
| sparse voxel DAG | 0.08 to 2.24 bit per non-empty voxel at the largest builds; node 8 to 36 B | SVO to DAG at 512³: 1.5 to 43 ms, i7 3930K | 170 MRays/s ambient occlusion, GTX 680, 128K³ |
| pointerless SVO (same table) | 2.07 to 2.59 bit/voxel | n/a | cannot be traversed as is |
| sparse 64-tree | 12 B node; 0.19 B/voxel best case; 0.62 on Bistro | n/a | 6358 to 16903 cycles per ray, laptop iGPU |
| ESVO with contours | 5.16 to 8.10 B/voxel with shading data | 6 to 2541 s | 24 to 169 Mrays/s, Quadro FX 5800 |

Sources: [Kämpe et al. 2013](https://www.cse.chalmers.se/~uffe/HighResolutionSparseVoxelDAGs.pdf),
[64-tree guide](https://dubiousconst282.github.io/2024/10/03/voxel-ray-tracing),
[Laine and Karras 2010](https://www.nvidia.com/docs/IO/88889/laine2010i3d_paper.pdf).

- All three are lossless on occupancy, so they answer both "stops" and "passes"
  at the stored resolution.
- Their per-voxel figures count non-empty voxels of scenes at 512³ to 128K³. Do
  not scale them to one 60³ chunk.
- E: a 64-tree over 64³ keeping only mixed 4³ leaves costs about 2 KiB of leaf
  masks for one flat surface (16×16 leaves of 8 B), plus upper masks; caves cost
  several times that. Under the mask's 32 KiB, over "a few hundred bytes".
- A streaming DAG renderer (Aokana) reports 424 MB of video memory against
  HashDAG's 3475 MB on one 64K³ scene, 8 to 40 B nodes with 64-bit leaves, and
  still culls chunks with a hierarchical depth buffer
  ([Aokana](https://arxiv.org/html/2505.02017v1)).

### Ray masks and a mask dictionary

[Yoshimura and Harada, subspace culling](https://gpuopen.com/download/publications/SubspaceCulling_Atsushi%20Yoshimura.pdf)
(slides) give each BVH box a small occupancy grid:

- 4³ is 8 B, 6³ is 27 B. A ray's cell mask comes from a table keyed by entry and
  exit, over-estimated; "may hit" is one AND (R).
- Parent masks are made from the children's voxels, not from the triangles (R).
- **256 common masks and 1 byte per box** kept the culling: intersections fell to
  62 to 91% of the box-only count at 4³ and 54 to 88% at 6³ (R, exact walk).
- Render time was 86 to 110% of the baseline; only hair gained much (R).
- Theirs is an over-estimate. For an occluder the dictionary entry would have to
  be a subset of the true mask (most solid entry that fits). E, untried.

### Line space and other face-to-face bits

Keul's line space stores precomputed bits for shafts between patches of a node's
faces, on grids or trees, to skip work in ray tracing. **I could not open any of
the papers** (timeouts, size limit, 403). From search summaries only, so
unverified: one binary bit per shaft, about 15·N⁴ shafts, symmetry halving the
storage, memory nearly independent of the scene, up to 40% faster tracing
([thesis](https://opus4.kobv.de/opus4-uni-koblenz/files/2181/Dissertation__Kevin_Keul__Line_Space.pdf),
[WSCG 2016](http://wscg.zcu.cz/wscg2016/full/B19.html)).

The arithmetic holds regardless (E): 6 faces give 15 face pairs, N² patches each,
so 15·N⁴ unordered shafts: 15 bits at N = 1 (Checchi's), 240 at N = 2, 3840 at
N = 4, 19 440 (2.4 KB) at N = 6.

For culling the bit should be "every line in this shaft is blocked", not "the
shaft is empty". A clear bit is then safe to get wrong and a set bit is not.
That says which way a line goes (the flood fill's missing information,
`culling-metadata.md`), but one leaking line opens a whole shaft, and fusing
blockers along a shaft is the build's hard part. Both are reasoning.

### Slabs and cross-sections

ESVO's contour is 32 bits: a plane normal (3×6 bits) and two positions (2×7
bits), a slab cut with the voxel's cube; children intersect their ancestors'
slabs, so shapes sharpen with depth (R,
[Laine and Karras](https://www.nvidia.com/docs/IO/88889/laine2010i3d_paper.pdf)).
It **encloses** the surface, so it is an outer bound: good for "passes", wrong
for "stops". The occluder form would be the reverse, a slab wholly inside solid
(4 B), which is my suggestion with no source and no fit algorithm. It suits a
tilted hill crust that axis tiles step through; one cave breaking the slab
loses it unless a hole mask is stored with it.

### Direction-snapped maps and distance fields

- **ROMA**: occupancy maps rotated into K directions; a ray snaps to the nearest
  and is answered in constant time by bit operations. At 128³ it builds in 0.89
  ms and traces in 0.45 ms, against 2.86 and 0.90 ms for a distance field (R,
  RTX 3080 Ti, [project page](https://zheng95z.github.io/publications/roma23)).
  Approximate. E: a 16³ grid costs 512 B per direction; snapping a direction
  is not conservative unless the occluder is shrunk by the angle error.
- **NAADF**: six axis distances per cell, capped at the parent cell, "only a few
  bits"; its authors report nested cells 3 to 5 times faster than DAG variants
  and about 10 times with the distances
  ([project page](https://www.cg.tuwien.ac.at/research/publications/2026/ulschmid-2026-naadf/)).
  No byte figure was found.
- A distance field skips empty space. It adds no blocking knowledge to the
  occupancy it is made from and costs more bits per cell (reasoning). Rounded
  down it stays safe for skipping.

## What fits atlas

Reasoning, to be tested in the harness before any choice.

1. **AND tiles at several t** are the cheapest sound test and serve caves and
   hills with one datum. They answer "how much does coarseness cost" directly:
   run the existing line-of-sight model on the reduced mask.
2. **Best-placed partial data** (inner slab, or a dictionary of masks) is the way
   below about 100 B without losing all thin walls.
3. **Shaft bits** are the only option here that keeps direction in under 500 B.
4. Store a proof, not a picture: every lossy step must only turn "blocked" into
   "open".
5. Level L cannot use bits reduced from another level's samples unless the drawn
   mesh matches them (`occluder-policies.md`, last row of the shortcuts table).

## Not found or not verified

- No source for any encoding measured as occlusion metadata on streamed caves or
  terrain.
- Line space: nothing read at first hand; no build time or per-node bytes.
- Brickmaps (van Wingerden 2015,
  [thesis record](https://studenttheses.uu.nl/handle/20.500.12932/20460)): the
  thesis would not load; brick sizes not verified.
- Anisotropic (six-direction) opacity voxels (Crassin et al. 2011): PDF too
  large to fetch; cone-traced opacity is filtered, so not a proof.
- 64-tree and DAG build times at 64³: none found.
