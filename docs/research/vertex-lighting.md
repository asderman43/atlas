---
status: current
updated: 2026-12-26
code: [crates/mesh, crates/world/src/generator, assets/shaders]
---

# Vertex lighting with sun shadows and ambient occlusion

## The question

How to light the flying-edges terrain per vertex, PS2 style, with sun shadows and ambient
occlusion, when the mountain that casts a shadow is often not built at all. Constraints: LOD
out to 3400 units, a world that is a pure function of position plus edits, a fixed sun (time
of day may return), a GTX 1060.

## Answer in short

- **Terrain-scale sun shadows: don't take them from meshes.** Keep a world-anchored
  "shadow height" map made from the generator's heights: per (x, z), the height under which
  the sun is hidden. Terrain, trees, grass and the character all compare their own y with it.
- **Near detail: bake into the vertex** a short ambient occlusion from the chunk's samples,
  and keep today's sky light (which also darkens the sun under roofs).
- **N·L and the light's colours in the shader**, the result multiplied onto the texture,
  with room to go to 2x as the PS2 did.
- No extra bytes a vertex. No shadow maps. What it costs is to be measured (experiments below).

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
| Shadow maps plus proxy meshes | a coarse, cast-only mesh of unbuilt ground | GPU pass over far casters; today's cascades stop at 450 and cost 2.8 to 3.4 ms on an RTX 3050 laptop (*reported*, [frame-pacing](frame-pacing.md)); meshes to build and keep | low resolution far off; not per vertex | no |
| March `shape()` per vertex at mesh time | a ray to the sun, growing steps | hills chunk: about 14k vertices × 20 steps × 1 µs = **0.3 s** (*estimated*), against 5 to 8 ms a build now | overhangs, edits | no |
| Sweep per chunk footprint | one pass along the sun | needs heights 900 units sunward: about 80k columns, **80 ms** a footprint (*estimated*) | same | no, unless heights are shared |
| **Shared shadow-height map** (recommended) | coarse heights cached world-wide, swept once | see below | overhangs, floating builds, things smaller than its spacing | yes |
| Horizon angles in K directions | store the horizon per cell per azimuth | K values a cell; cost linear in cells and K | nothing more for a fixed sun | only if the sweep is too slow for a moving sun |
| Precomputed binary shadows per LOD | offline bake, near shadows ray-traced | about 3 bits a sample for a whole day (*reported* [7]) | needs the whole terrain ahead of time; ours is endless | no |
| 3D world shadow volume | a voxel clipmap of "lit" | 512×128×512 is 32 MB a level (*calculated*) | little | no |

Sources for the ideas: a single linear "crest" sweep away from the sun gives for each cell the
height at which lit turns to shadow, used with a smooth step on the height difference, for
terrain and for objects alike [5] (first used in Sims 2 and SimCity 4, *reported* by its
author). Horizon maps over azimuths with a multiresolution pyramid run on 1024² fields in real
time [6] (*reported*). Ray marching a height field with a step that grows with distance gives
shadows and cheap soft edges [8].

### The shadow-height map

`H(x, z) = max over d > 0 of ( height(p + d·s) − d·tan(elevation) )`, `s` the horizontal way to
the sun. A point is lit if `y ≥ H`.

- With our sun `s` is the grid's diagonal, so on a grid of spacing `g` it is one line:
  `H(i,j) = max(height(i−1,j+1), H(i−1,j+1)) − 1.127 g`. No resampling (*calculated*).
  Another azimuth needs the crest shifted with a lerp each row, as in [5].
- Suggested: 8 units a cell, 1024² (8192 units, past `VIEW` on each side), two 16-bit channels
  (`H` and `height`): **4 MB** (*calculated*). Heights are needed some 900 units further to
  -x and +z: about 1152², 1.33 M columns, **1.3 core-seconds** at start (*estimated*), on the
  pool, near the camera first. Flying at 100 units a second adds about 15k columns a second,
  15 ms of one core (*estimated*). The sweep itself is a max and a subtraction a cell, a few ms
  for all of it (*estimated*).
- Filtered bilinearly, `H` is a height, so shadow edges are straight pieces and not blocks.
  `smoothstep(H − 2, H + 2, y)` gives the soft edge.
- Flat ground cannot shadow itself: the nearest cell looked at already has 9 units taken off
  (*calculated*), more than the 3 units the rock noise moves the surface (*reported*,
  graphics-baseline).
- It is a pure function of position: chunks need no neighbours, seams and levels agree.
- Ravines and caves are not in `height`, so their floors lie under `H` from the ground beside
  them and come out shadowed, which is mostly right. A sun-facing ravine wall goes dark about
  8 units down where about 7 would be true for a 10-wide ravine (*estimated*).

**Where to read it.** In the vertex shader it is true vertex lighting, one fetch. But vertices
are 2^L units apart and a triangle covers 18 to 27 px at any distance (*reported*,
`world/lod.rs`), so far shadow edges would be soft blobs that change at each level swap. One
fetch per pixel does not depend on the level. Try both and look (experiment 2).

### Near occluders: the density grid

| way | what it gives | cost and limits |
|---|---|---|
| **Sky light as a gate** (recommended first) | `sun × sky`: caves, overhangs, roofs go dark | free, already made. Knows "covered", not the sun's direction |
| Ray march the solid bits per vertex to the sun | true shadows of overhangs, builds, boulders | inside one chunk only; a blocker in the next chunk is lost: a seam |
| Bit sweep of the whole chunk | the same, 64 samples at once | exact only for a sun along (-1, +1, +1), 35.3 degrees (`SUN` would move 3.3 degrees); a shift and an OR a row, 4,096 rows, well under 0.1 ms (*estimated*); same seam |
| Flood-filled sunlight (Minecraft, Seed of Andromeda) | soft spill into openings | [3]: 4 bits a voxel, breadth-first, removal pass on edits, neighbours' light needed at borders; ours is rebuilt per chunk instead |
| Flood from several directions | a few sun angles at once | 4 more values a voxel [4]; same border trouble |

## Ambient occlusion

| way | notes |
|---|---|
| **Solid share round the vertex, from the chunk's samples** (recommended) | the samples within 1 of it, on the normal's side. `APRON` is 2, but a buffer holds only one sample beyond its high face, so radius 1 is what keeps equal-level seams exact. Cost *estimated* 0.2 to 0.6 ms a chunk |
| Neighbour count at block corners [2] | the Minecraft-like way; made for cubes, not for a density surface. Its lesson holds: split quads by their AO so it interpolates well |
| Rays per vertex, short in the volume and long in the density function [1] | 32 rays of 16 short steps and about 4 long ones (*reported*, a GPU generator); a margin of 6 samples a side to avoid seams. Too dear for our CPU, and a wider apron costs every build |
| Wide occlusion from the height map | valleys and feet of cliffs: how far `height` lies under its blurred self. A channel of the map; no seams; does the far distance |

Radius is in samples, so at level L it is 2^L times wider: fade the vertex AO out by level 2
and leave the far distance to the map, or each swap pops.

Bake the value into `weights2.w` (free). The vertex shader has no free output
([graphics-baseline](graphics-baseline.md)): one more costs about 0.1 ms at 1080p (*reported*),
or folds sun, sky and AO into one or two numbers there.

## Trees, grass, point lights

- **Light on trees and grass:** sample the same map at the vertex in `trees.wgsl` and
  `cards.wgsl`. A mountain's shadow then falls on a forest with no extra data, and a tall tree
  at the edge is lit at the top only. Darker undersides are baked into the model's colours.
- **Tree shadows on the ground:** level-0 vertices are 1 unit apart, coarser ones too few. A
  small ground "canopy shadow" texture round the camera (1 unit a texel), a blob per tree moved
  `1.25 × crown height` down-sun, is cheap and of the period. Trees are known without building
  their chunk (`foliage/rim.rs` `reaching`). Trees on trees: leave out.
- **Grass:** takes the light of the ground under it (the map and the canopy texture).
- **Torches, per vertex in the shader** (recommended): a uniform list of the nearest 8 to 24,
  `N·L × falloff` added to the vertex's light. 1 unit spacing near is enough for a 22-unit
  light; flicker costs nothing. No shadows, so light leaks through walls (as the 24 point
  lights do now). Cost grows with vertices × lights: skip chunks no light reaches.
- **Per pixel** would be Bevy's clustered lights in our shader: smoother, dearer, not the look.
- **Flood-filled block light** [3] is blocked by walls, but needs a remesh per torch and light
  crossing chunk edges, which our per-chunk spread does not do.

A PS2 multiplied texel by vertex colour and shifted by 7, so 128 meant "as painted" and more
brightened [9]; the same range (0 to 2) suits here. A PS2 title baked static scenery's light
and shadows and darkened moving objects as a whole [10] (*reported*).

## Shortcomings and what to do about each

| shortcoming | mitigation |
|---|---|
| Seams between chunks | the map is world-anchored; AO stays within `APRON`; caps (`caps.rs`) must take the same AO and sky as the mesher |
| Sky light stops at chunk edges (today) | gates the sun too, so it shows more. A wider spread needs neighbours' samples; watch it at cave mouths, and prefer the map's answer where the point is above `height` |
| A roof in the chunk above does not darken the one below (`open_top` looks at the generator's ground only, `stream.rs:922`) | feed edits' top heights into `open_top` and the map |
| Seams and pops between LOD levels | nothing level-dependent beyond level 1: fade vertex AO, sky from the map far off. Coarse sky light spreads 2^L units a step, so cave mouths differ by level |
| Coarse meshes dip under the true ground and shadow themselves | from level 3 compare `max(y, height)` from the map, not `y` |
| Vertices too sparse far off | read the map per pixel there |
| Edge aliasing, stripes along the sun (each diagonal line is swept alone) | bilinear `H`, soft step; blur `height` across the diagonal before the sweep if stripes show; 4 units a cell near (one more 1024² level) |
| Spires thinner than 8 units cast nothing | keep the highest of a few samples a cell for crests, or the finer near level |
| Overhangs, arches, floating builds: a height map has one height a column | generated land has few (caves are under `H` anyway); for builds, the map would fill the air under a platform with shadow. Accept at first; the bit sweep is the cure |
| Edits | per column the new top solid (from `EditStore`) replaces `height`; re-sweep down-sun only (+x, -z), `1.25 ×` the change in height, **no remesh** for shadows. Digging lowers it the same way. Sky and AO come with the chunk's own remesh |
| Moving sun | vertex data has no sun in it. Re-sweep the cached heights (any azimuth with [5]'s shift), a few ms on a worker (*estimated*), and fade between two maps. The bit sweep would not survive it |
| Memory | terrain vertex stays 24 bytes; map 4 MB, canopy texture about 1 MB (*calculated*) |
| Mesh time | only AO is added to a build; the map is its own job. Late chunks are already the open problem |
| Flat-shaded rock | the shader's face normal from `dpdx` for `N·L` (one dot a pixel); smooth vertices light per vertex. Sun visibility and AO stay Gouraud |
| Uploading the map | rewriting a Bevy `Image` sends all 4 MB, and a re-bake needs a new handle ([generator](../memory/generator.md)); partial writes need render-world code |
| Shadows of trees on a far mountain side | none past the canopy texture; tint the far ground where the forest is instead |

## Recommended design, in the order to build

1. `atlas-world`: heights cache and the sweep, pure, tested against a brute-force march.
2. Shader: sun = `N·L × map × sky`, ambient = `sky × AO`, two colours, 0 to 2, fog after.
   Trees and cards read the same map. No Bevy lights or shadow maps.
3. Vertex AO into `weights2.w` (mesher, `flying_edges`, caps).
4. Edits into the map; canopy shadows; torches per vertex.
5. Only if roofs and builds look wrong: the chunk bit sweep.

## Experiments

| # | what | measure | pass |
|---|---|---|---|
| 1 | map in a pure example, five places with mountains | agreement with a 1-unit march at 100k surface points; build time; sweep time | at least 97% agree at 8 units (else try 4); under 2 core-seconds for 1152²; sweep under 5 ms |
| 2 | read in vertex against fragment shader, GTX 1060, 1080p | added GPU ms, median of two flights; screenshots far and near | vertex under 0.3 ms, fragment under 0.5 ms; user picks the look |
| 3 | the user's problem: a `--view` behind a mountain, culling on against everything built | `image_diff` of the shadowed ground | no difference in shadow |
| 4 | vertex AO, radius 1 | ms a chunk (`chunk_speed`); light of shared-face vertices | under 0.5 ms added; equal bytes at one level; mean difference under 0.1 of full across levels |
| 5 | LOD swaps while flying | changed pixels in shadowed ground at swaps (`pops` example) | no more than unlit today, plus 10% |
| 6 | a 40-high tower, then dug away | shadow length; time to show; chunks remeshed | 50 ± 8 units; under 0.2 s; only the chunks the edit touches |
| 7 | 24 torches per vertex, a low view over forest | added GPU ms | under 0.5 ms |
| 8 | sun turned to a non-diagonal azimuth | re-sweep time; stripes in a screenshot | under 10 ms on one worker; none seen |

## Not found, not checked

- No shipped game's account of a shadow-height map over an endless generated world. A search
  for the Far Cry 5 terrain talk showed nothing about shadows; the talk was not read.
- Not read (found by search only, or the page would not open): Max's horizon mapping (1988),
  Hoffman and Mitchell (GDC 2001, the PDF's text could not be extracted), Timonen and Westerholm
  (2010, HTTP 403), Tevs et al. on maximum mipmaps (2008).
- How Halo CE or Gothic 2 light vertices: not looked into from a primary source.
- Every cost of the recommended way is *estimated* or *calculated*; nothing was measured here.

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
