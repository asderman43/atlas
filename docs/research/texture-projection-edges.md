---
status: current
updated: 2026-12-26
---

# No hard cut where the texture projection changes, near one sample a pixel

Question: `terrain.wgsl` takes one projection per triangle (the face's largest
axis); neighbours that differ cut the stone's cracks dead at the shared edge.
What do others do, and what fits atlas (GTX 1060, 1080p, stone flat-shaded)?
Out of scope: the tile's repeat, light, normal maps.

Marks: **[S]** sourced, page opened; **[O]** measured by others; **[M]** my own
reasoning or estimate, not tested. Nothing was built or timed for this note.

## Answer

Blend two projections, only in a narrow band, weighted by a **smooth** normal
(the density gradient), not the face's; mix the two by the height in alpha as
materials already are. Elsewhere one sample, as now. About 1.1-1.3 samples a
pixel [M]. The mesher already works the gradient out and throws it away for stone
(`flying_edges.rs` `emit`), and the flat vertex's normal bytes are spare (zero).
Cost in vertex memory: none. Cost in vertex output: 2 numbers [M].

**Built on 2026-12-26** as option 1, with d = 0.15 (`docs/memory/rendering.md`). Differences: the
samples stay at three with the rock's patches too, and a side the face hardly shows is left out,
because near creases the streaks foreseen below did come. Seen and timed: `terrain-texturing.md`.

## Why it cuts [M]

The face normal is constant over a triangle, so the choice changes only on a mesh
edge, in one step; a face-normal blend steps there too. Terrain is unlit, so the
texture cut is what shows. On a top/side border the uv's are `(x,z)` and
`(z,-y)`: nothing lines up. I know of no world-space uv that is continuous and
unstretched over any surface.

## What others do

- **GPU Gems 3 ch. 1** [S]: `(abs(N) - 0.2) * 7`, clamped, normalised; N is the
  interpolated vertex normal; 10-20 degrees of blend; 3 colour samples.
  [link](https://developer.nvidia.com/gpugems/gpugems3/part-i-geometry/chapter-1-generating-complex-procedural-terrains-using-gpu)
- **godot_voxel** [S]: blend from the vertex normal varying, 3 samples a
  texture. Its flat look replaces `NORMAL` in the fragment stage, which by my
  reading leaves the blend smooth.
  [docs](https://voxel-tools.readthedocs.io/en/latest/smooth_terrain/)
- **Unity Shader Graph** [S]: `pow(abs(N), Blend)`, 3 samples.
  [node](https://docs.unity3d.com/Packages/com.unity.shadergraph@14.0/manual/Triplanar-Node)
  **Unreal** `WorldAlignedTexture` [S]: a contrast input for the same.
  [docs](https://dev.epicgames.com/documentation/en-us/unreal-engine/texturing-material-functions-in-unreal-engine)
- **Offset and exponent** narrow the band; heights multiply the weights [S]
  ([Catlike Coding](https://catlikecoding.com/unity/tutorials/advanced-rendering/triplanar-mapping/)).
- **Biplanar** (Quilez) [S]: the two strongest axes. Where the second and third
  swap (normal near (1,1,1)) it shows a seam unless weights are remapped with
  `(w - 0.5773)/(1 - 0.5773)`, which narrows the blend. Needs derivatives taken
  before the axis choice (atlas has them). He also names the two others: one
  random axis (needs temporal denoising) and skipping zero-weight fetches.
  [article](https://iquilezles.org/articles/biplanar/)
- **Dithered, one sample** [S]: in one Unreal comparison the cheapest and the
  worst looking ("temporal noise near edges, especially corners"); its author
  relies on TAA and offers nothing without. No timings.
  [post](https://ryandowlingsoka.com/unreal/triplanar-dither-biplanar/)
  Stochastic texture filtering leaves its error to denoising or many samples [S]
  ([abstract](https://arxiv.org/abs/2305.05810)).
- **Height blend** [S]: keep what is within a `depth` of the tallest of
  `height + weight` ([Mishkinis](https://gamedeveloper.com/programming/advanced-terrain-texture-splatting)).
  atlas does this between materials (`BLEND_DEPTH`).
- **Volume-encoded UV maps** (Tarini 2016) [S, abstract only]: uv from position
  through a small volume built for that one surface. atlas's surface is made and
  edited at run time [M: does not fit].
  [page](http://vcg.isti.cnr.it/publication/2016/Tar16/)
- **No Man's Sky** [S]: triplanar; a patch "tightened triplanar texture blend
  areas" ([notes](https://www.nomanssky.com/next-update/)).
- **Astroneer** [S]: flat colours, no terrain textures
  ([art blog](https://blog.astroneer.space/p/the-art-of-astroneer-low-poly/)).

## For atlas

**The normal.** Keep each flat vertex's gradient normal in `ATTRIBUTE_TERRAIN_NORMAL`
xyz (w < 0 still says flat). It is per position, so both triangles on an edge see
the same value and the weights are continuous. It reads nothing past `APRON`,
so chunks still agree [M]. Changes: `Surface` carries it beside the face normal
(`terrain_mesh` detects flat by normal == face), and `--experiment lit` must use
`xyz * (1 - flat)`.

**The varyings.** 11 now, 8 of them weights. Pass `|n.x|, |n.z|`, rebuild `|n.y|`:
13. A 12th took 0.1 ms here (project's figure, `rendering.md`; the
`terrain-texturing.md` it rests on is not in this tree). 13 is unmeasured.

**The weights** (continuous everywhere but the one exact corner direction) [M]:

```
w = max(n - (max(n) - d), 0)        // d ~ 0.15
w = w - min(w)                      // third axis out, no jump
s = second(w) / (sum(w) + 1e-5)     // 0 .. 0.5; second sample only if s > 0
```

Then the materials' height blend with weights `1-s, s`, the height difference
scaled by `min(1, s / 0.2)` so the band's outer edge does not step.

**Samples** [M]: for normals spread evenly over a sphere the band holds about
`1.7 d` of pixels: 17% at d = 0.1, 25% at 0.15, 33% at 0.2. Ground-heavy views
have less; a large wall at 45 degrees is all band, 2 samples. Near a material
border, sample the second material on the major axis only: at most 3.

**What still shows** [M]:
- In the band, cracks interlock by height: one stops under the other's plate, a
  ragged end instead of a straight one. A wide band (45-degree wall) shows denser,
  doubled cracks. This is not one continuous crack.
- At sharp creases the smooth normal and the face differ: a steep facet can get
  part of the top projection and streak. Without it the worst stretch is 1.7.
- LOD levels have their own gradients: the band may step at a level border.

**Other ways** [M]:
- *An axis per vertex*, from the gradient; interpolated one-hot weights blend
  only triangles whose corners disagree. Same 2 outputs, less maths, but the band
  is one triangle wide, not tunable, and a noisy 45-degree wall turns patchy.
  Real uv charts per chunk would duplicate vertices and still have seams.
- *Dithered, no TAA*: screen noise swims over the rock as the camera moves;
  world-fixed noise sparkles with distance. Not advised.
- *Wandering border*, one sample: shift the threshold by `slow.y` (already
  sampled, 2 units a texel). Still a hard cut, but wavy, not along triangle
  edges. It needs the smooth normal too: noise cannot move a cut between
  clearly different faces.
- *Textures*: long thin dark lines give the cut away (`stone` is plates outlined
  in black). Grain, speckle, short broken cracks and softer outlines hide it far
  better, at no run cost.

## Ranked recommendation

| # | What | Samples/px [M] | Vertex data | User still sees [M] |
|---|---|---|---|---|
| 1 | Band blend, smooth normal, height | 1.1-1.3, max 3 | 0 bytes, +2 outputs | ragged crack ends; doubled cracks on 45-degree walls |
| 2 | Per-vertex axis, height blend | about 1.1-1.4, max 3-4 | 0 bytes, +2 outputs | triangle-wide bands, some patchiness |
| 3 | Softer, shorter cracks (with 1, or alone) | +0 | 0 | alone: the cut stays, fainter |
| 4 | Wandering hard border | 1.0 | 0 bytes, +2 outputs | cracks still cut, along a wavy line |
| 5 | Dither | 1.0 | 0 bytes, +2 outputs | crawling grain |

## To measure

1. A debug colour for `s > 0`: share of pixels in the band in the rock views,
   a 45-degree wall and a cave.
2. GPU time over rock: now, then +2 outputs unused, then the blend, d = 0.1,
   0.15, 0.25 (`fps_bench.py`, GTX 1060).
3. Screenshots of those views and motion: doubling, streaks. 4. Before any code: the stone with fainter, shorter cracks, one screenshot.

## Not found or not read

No developer account of Deep Rock Galactic's texturing, nor of Voxel Plugin's
cost beyond "triplanar". Ben Golus's and Jason Booth's articles refused the fetch
(403); Lengyel's dissertation and the full stochastic-filtering and
volume-UV papers were too large. No biplanar-against-triplanar timing on a GTX
card. Nothing on blending flat-shaded terrain by a second normal as such: that
part is my own design.
