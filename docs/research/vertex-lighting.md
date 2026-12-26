---
status: current
updated: 2026-12-26
code: [crates/mesh, crates/world/src/generator, assets/shaders]
---

# Vertex lighting with sun shadows and ambient occlusion

## The question

How to light the flying-edges terrain per vertex, PS2 style, with sun shadows and ambient
occlusion, when the mountain that casts a shadow is often not built at all. Constraints: LOD
out to 3400 units, a world that is a pure function of position plus edits, a fixed sun, a GTX 1060.

## Answer in short

The plan is [graphics/lighting](../plans/graphics/lighting.md).

- **Work shadows out when a chunk is meshed, and keep them in its vertices.** No shadow map and
  no world-wide height map or texture (the user refused that).
- **For mountains**, ask the generator's heights along the sun ray: one pass over the chunk's
  columns, fed from a few thousand columns outside its footprint.
- **For near shade**, sweep the chunk's solid bits toward the sun, 64 samples at a time, as sky
  light is spread. This needs the sun along (-1, 1, 1), 3 degrees lower than now.
- **Ambient occlusion** from the chunk's samples, together with today's sky light.
- The vertex stays 24 bytes. Costs are estimates until the trials.

## What exists

From the code and [graphics-baseline](graphics-baseline.md):

- Nothing is lit now. A 24-byte vertex; `normal.w` holds sky light (15 levels, spread inside one
  chunk, `crates/mesh/src/sky.rs`) and the flat flag; `weights2.w` is unused by the shader
  (`terrain.wgsl:149`).
- Sun `(-0.55, 0.62, 0.55)` (`src/app.rs:47`): 38.6 degrees up (*calculated*), and exactly on
  the diagonal (-x, +z) of the sample grid. A thing `h` high throws a shadow `1.25 h` long, so
  with summits under 720 nothing farther than about 900 units sunward matters (*calculated*).
- A chunk no line from the eye gets to has no mesh ([culling](../memory/culling.md)), so no
  shadow map can see it. That is the missing mountain.
- `shape(x, z).height` is the ground before 3D rock noise, caves and ravines
  (`generator/shape.rs`: ravines come out as separate fields). It costs 70 to 89 `perlin2`, 3 to
  5 ms for 4,356 columns, about 1 µs each (*reported*, [chunk-generation](chunk-generation.md)).

## The ways, for the missing mountains

| way | how | cost | misses | verdict |
|---|---|---|---|---|
| Shadow maps plus proxy meshes | a coarse, cast-only mesh of unbuilt ground | GPU pass over far casters; today's cascades stop at 450 and cost 2.8 to 3.4 ms on an RTX 3050 laptop (*reported*, [frame-pacing](frame-pacing.md)) | low resolution far off; not per vertex | no |
| March `shape()` per vertex at mesh time | a ray to the sun from each vertex | about 14k vertices × 20 steps × 0.23 µs = 65 ms (*estimated*) | overhangs, edits | no |
| **Sweep per chunk footprint, sparse outside** (recommended) | one pass along the sun's diagonals; outside columns at growing steps | about 6,500 columns, 1.5 ms a footprint (*estimated*) | thin far crests | yes |
| World-wide shadow-height map | coarse heights round the camera, swept, read by the shaders | 4 to 8 MB, about 1 core-second at start (*estimated*) | overhangs, builds | refused by the user |
| Horizon angles in K directions | a horizon per cell per azimuth | K values a cell | nothing more for a fixed sun | no: the sun does not move |
| Precomputed binary shadows per LOD | offline bake | about 3 bits a sample for a whole day (*reported* [7]) | needs the whole terrain ahead; ours is endless | no |
| 3D world shadow volume | a voxel clipmap of "lit" | 32 MB a level of 512×128×512 (*calculated*) | little | no |

Sources for the ideas: a single linear "crest" sweep away from the sun gives for each cell the
height at which lit turns to shadow, used with a smooth step on the height difference [5].
Ray marching a height field with a step that grows with distance gives shadows and cheap soft
edges [8]. The recommended way is both, done per chunk.

### The sweep over the ground

`C(x, z) = max over k ≥ 1 of ( height(p + k·d) − k·r )`, `d` one diagonal step toward the sun and
`r` the ray's rise in it. A point is in shadow below `C`. With the sun along (-1, 1, 1), `r` is 1
and `C(p) = max(height(p + d), C(p + d)) − 1`: no resampling (*calculated*). The largest term does
not depend on the point's height, so chunks stacked over one footprint share it. Summits under 720
throw at most about 1 km.

Sharing and seams hold only if the value is a pure function of world position. Sampling that starts
at a footprint's edge (steps counted from it, every 4th diagonal of it) is not: neighbours then
differ at shared vertices. The samples must be fixed to the world: diagonals by `x + z`, an exact
near part of one reach for every point, and a far part from a world-aligned lattice.

Ravines and caves are not in `height`, so their floors lie under `C` from the ground beside them
and come out shadowed, which is mostly right.

### Near occluders: the density grid

| way | what it gives | cost and limits |
|---|---|---|
| **Bit sweep of the whole chunk** (recommended) | overhangs, arches, boulders, builds; 64 samples at once | exact only for a sun along (-1, 1, 1); a shift and an OR a row, under 0.05 ms (*estimated*); sees nothing outside the chunk |
| Ray march the solid bits per vertex to the sun | the same, any sun angle | about 2 to 4 ms a chunk (*estimated*); same border |
| Sky light as a gate | covered places go dark | already made; knows "covered", not the sun's direction |
| Flood-filled sunlight (Minecraft, Seed of Andromeda) | soft spill into openings | [3]: needs neighbours' light at borders and a removal pass on edits |
| Flood from several directions | a few sun angles at once | 4 more values a voxel [4]; same border trouble |

## Ambient occlusion

| way | notes |
|---|---|
| **Solid share round the vertex, from the chunk's samples** (recommended) | the samples within 1 of it, on the normal's side. `APRON` is 2, but a buffer holds only one sample beyond its high face, so radius 1 is what keeps equal-level seams exact. Cost *estimated* 0.2 to 0.6 ms a chunk |
| Neighbour count at block corners [2] | the Minecraft-like way; made for cubes, not for a density surface. Its lesson holds: split quads by their AO so it interpolates well |
| Rays per vertex, short in the volume and long in the density function [1] | 32 rays of 16 short steps and about 4 long ones (*reported*, a GPU generator); a margin of 6 samples a side to avoid seams. Too dear for our CPU, and a wider apron costs every build |
| Wide occlusion from the height map | valleys and feet of cliffs: how far `height` lies under its blurred self. A channel of the map; no seams; does the far distance |

Radius is in samples, so at level L it is 2^L times wider: fade the vertex AO out by level 2,
or each swap pops.

## Trees, point lights and the range of light

The plan gives a tree one light value, from the same two tests. Torches are not planned (there is
no night). If they come back: a uniform list of the nearest lights, added per vertex in the
shader; flood-filled block light [3] would need a remesh per torch and light across chunk edges.

A PS2 multiplied texel by vertex colour and shifted by 7, so 128 meant "as painted" and more
brightened [9]; the same range (0 to 2) suits here. A PS2 title baked static scenery's light
and shadows and darkened moving objects as a whole [10] (*reported*).

## Where the weak points are

- **Chunk borders**: the near sweep on one side sees an overhang the other does not. The sweep
  over the ground agrees only with world-fixed samples (above).
- **Edits**: a shadow from an edit reaches chunks that were not edited, so they need a remesh, and
  a far chunk's disk copy must not be used.
- **A sun that moves later** would mean baking again. It is fixed by the user's word.

The mitigations and trials are in the plan.

## Not found, not checked

- No shipped game's account of a shadow-height map over an endless generated world. A search
  for the Far Cry 5 terrain talk showed nothing about shadows; the talk was not read.
- Not read (found by search only, or the page would not open): Max's horizon mapping (1988),
  Hoffman and Mitchell (GDC 2001, the PDF's text could not be extracted), Timonen and Westerholm
  (2010, HTTP 403), Tevs et al. on maximum mipmaps (2008).
- How Halo CE or Gothic 2 light vertices: not looked into from a primary source.
- Every cost of the recommended way is *estimated* or *calculated*; nothing was measured here.
  The 0.23 µs a column is *measured* in [graphics-baseline](graphics-baseline.md).

## Sources

1. [GPU Gems 3, ch. 1: procedural terrains on the GPU](https://developer.nvidia.com/gpugems/gpugems3/part-i-geometry/chapter-1-generating-complex-procedural-terrains-using-gpu)
2. [0 FPS: ambient occlusion for Minecraft-like worlds](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/)
3. [Seed of Andromeda's flood-fill lighting, an archived retelling](https://notverymoe.github.io/md-gamedev-gems/voxel/lighting/soa/index.html)
4. [0 FPS: voxel lighting](https://0fps.net/2018/02/21/voxel-lighting/)
5. [Willmott, height-map shadow sweep: code](https://github.com/andrewwillmott/height-map-shadow) and [notes](https://andrewwillmott.com/tech-notes)
6. [Snyder and Nowrouzezahrai, soft self-shadowing on dynamic height fields (abstract)](https://www.microsoft.com/en-us/research/?p=344873)
7. [Chajdas et al., shadows for streaming terrain (project page)](https://cs.cit.tum.de/cg/research/publications/2015/high-quality-shadows-for-streaming-terrain-rendering)
8. [Quilez, terrain ray marching](https://iquilezles.org/articles/terrainmarching/)
9. [ps2tek: GS texture functions](https://israpps.github.io/ps2tek/PS2/GS/Textures.html)
10. [Godbolt, SWAT's PS2 renderer](https://www.xania.org/201003/swat-ps2-renderer)
