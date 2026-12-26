---
status: current
updated: 2026-12-26
code: [assets/shaders/terrain, examples/make_textures, src/render/terrain]
---

# Hiding a tiled terrain texture's repetition at one sample a pixel

**Question:** the cheapest good ways to stop a tiled texture visibly repeating, near one
sample a pixel, in fixed memory, for cracked slab rock (1024² over 32 units).

**Answer:** make the same 1024² layer a set of 16 corner tiles of 8 units, picked by a hash:
one sample, no extra memory, cracks whole because the generator draws the tiles to fit. It
removes the lattice, not a standout slab's recurrence, so the texture needs flattening too.
Marks: **[S]** sourced, **[R]** reported by others, **[E]** my estimate. Nothing was built
or timed; no number here is measured here.

## Why it shows now

- `stone/colour.png`: slabs about 2.3 x 1.5 units (`slabs: [14, 21]`), 45% of them broken
  into small pieces, per-slab tone and tilt (`examples/make_textures/materials.rs`). Clumps
  of broken slabs, odd tones and runs of open cracks are the landmarks [E], each back every
  32 units (four tree heights). Mips average away cracks, not those, so the grid lasts far [E].
- The old way (`untiled`, read in the main checkout's shader, not through git): patches of
  0.8 repeats with variant, turn and offset. Its comment reports correlation at the repeat of
  0.24 over a 0.11 floor with patches of 1.3, flat at 0.8 [R, this repo].

## The options

| Way | Samples | Extra memory | Cracks and slabs |
|---|---|---|---|
| Corner or Wang tiles | 1 | 0 | whole, if the tiles are drawn for it |
| Offset patches, cut by height | 1, 2 at borders | 0 | cut at borders, partly hidden [E] |
| Hex tiling (Mikkelsen) | 3 (1 to 3 with skips) | 0 | ghost or cut at borders [E] |
| Histogram-preserving (Heitz & Neyret) | 3, plus a table | 2 textures an input | not meant for them |
| Quilez 1 / 2 / 3 | 4 / 9 / 2 | 0 | blends, so double cracks near borders [E] |
| Texture bombing [S][bombing] | 4 or 9 cells, more samples | an atlas | for scattered objects |
| Random copy per pixel | 1 | 0 | noise without TAA |
| Warp the coordinates | +0 | 0 | bends, does not remove |
| Second scale | +1 | 0 | adds large shapes of its own |
| Virtual texture | 4 per lookup [R] | page cache | any, but a subsystem |

### Wang and corner tiles
- Tiles with edges matching by colour are laid at random; packed so that atlas neighbours
  match too, plain bilinear filtering is right. It takes an index read and a tile read; mips
  are bounded by the tile size and need matching edges averaged [S][gems2].
- Wang tiles do not constrain diagonal neighbours (the "corner problem"); corner tiles do
  (Lagae & Dutré 2006, search result only) [lagae].
- For atlas [E]: no index texture, a hash of integer coordinates does it. Two corner colours
  give 16 tiles, exactly 4 x 4 of 256² in today's layer. A 4 x 4 binary torus holding every
  2 x 2 block once exists [S][debruijn], so the layer can itself be a valid tiling that
  wraps. Texels per unit, derivatives and mips stay as now. Below one pixel a tile (mip 8 on)
  tiles bleed together, by then all near one colour.
- Cost [E]: a few integer hashes and ops, no noise; far cheaper than the old `untiled`.
- The work is in the generator [E]: cell seeds near a corner or edge come from its colour,
  interior seeds from the tile; warp and grain noise must agree at edges; all tiles need the
  same mean tone and share of broken slabs. A user's ordinary picture cannot be used this
  way, so `materials.yaml` needs a flag.

### Offset patches, borders decided by height
- Quilez 3 blends two shifted copies chosen by a slow value, two samples everywhere [S][iq].
- One-sample form [E]: cut `slow`'s noise into bands, each with a hashed offset; sample a
  second copy only in a narrow strip at a band's edge, the taller texel winning (as atlas
  does between materials). Height alone can't skip the second read: its height is unknown.
- Booth blends by height to avoid three full samples, favouring raised texels (search result
  only; the article refused the fetch) [booth].
- A border cutting a slab will read as a new crack or step [E]. Works with any picture.
  Patches from `broad` would stretch on walls, whose lookup is `x + 0.37 y`.
- A cut along the cracks needs each texel's slab known before its content is chosen: a
  region map and a second read. Vanhoey et al. 2013 exchange patch contents at run time
  (search result only) [vanhoey].
### Hex tiling
- Three randomly shifted and turned copies on a hexagon grid, three `SampleGrad`s; weights
  from luminance (0.6) raised to the 7th power, no preprocessing [S][hextile-code], in place
  of histogram preservation [S][hextile].
- The narrow blends would let small weights skip samples: perhaps 1.5 a pixel [E].
- Turning is wrong for atlas rock, whose slabs lie flat: offsets only [E].
- The paper's words on structured textures and timings: **not read** [hexpaper].
### Histogram-preserving blending
- Unity's form: three samples, a table and two precomputed textures an input, for
  "stochastic and near-stochastic" textures without precise shapes [S][unity].
- It keeps the colour histogram, not where lines run, so cracks would overlay [E]. Burley
  reports that sharper weights keep structure better (search result only) [burley].
### One random copy per pixel, and derivatives
- Picking a term with probability equal to its weight is unbiased but relies on temporal
  reconstruction; white noise is visibly distracting [S][stf]. This shader has no such
  filter. Rejected. A choice per world texel would dither in blocks and alias far off [E].
- A jump in coordinates makes the hardware pick a needlessly coarse mip at borders: pass the
  unshifted derivatives [S][iq], turned if the copy is turned [S][hextile-code]. atlas's
  `along`/`down` already are those; keep them.
### What engines do (no terrain engine found using corner tiles)
- Far Cry 5 (third-party notes): far cliffs blend two tiling scales, one stochastic
  triplanar sample each, 8 samples; a virtual texture caches blended results; choosing one
  material at random saved samples but left noise [R][fc5].
- Frostbite: low-resolution unique colour maps under tiled detail faded in by distance
  (search result only) [frostbite].
- atlas's `broad` map is that macro map already. A virtual texture would be a large system
  of its own beside a streamed world [E].

## The texture itself (all [E])

- No standouts: halve the per-slab tone spread (today `0.24 * lift`), spread broken slabs
  evenly, no crack longer than 2 or 3 slabs. Leave variation over 8 units to `broad`.
- Keep 32 units for the layer: at 64 it repeats half as often but has 16 texels a unit, and
  slabs twice as large unless there are twice as many.
- Seed the tile hash with the projection axis, so two faces do not show the same tiles.

## Ranked recommendation

1. **Corner tiles in the same layers**, stone and deep stone first, with the rules above.
   1 sample near and far (2 only at material borders, as now), memory unchanged. Still seen:
   a memorable slab again elsewhere (as often as now, about once per 32 x 32 units, but at
   random places); a faint 8-unit grid if the edge strips get a look of their own.
2. **Offset patches cut by height** if textures must stay plain pictures. About 1.15 to 1.3
   samples near [E], 1 past `BLEND_REACH` with a hard cut. Still seen: odd steps in slabs.
3. **Hex tiling, offsets only**, if 1 and 2 look wrong: about 1.5 samples, at most 3 [E].
   Still seen: soft double cracks in narrow bands.

A warp of `uv` by about half a unit of `broad`'s noise is a free extra, not a cure [E].
**Measure before keeping any:** frame time on the GTX 1060 against today's shader, same
views; screenshots of a stone wall near, at 50 to 150 units and far; the picture's
correlation with itself at 32 and 8 units (top-down, flat ground); aliasing when moving.
First, cheaply: a flattened stone picture alone, to see how much is the picture.

## Not found, not verified

No source tests any of these on cracked stone: verdicts on structure are [E] or follow from
a method's stated scope. Not read (PDFs unreadable here or fetch refused): the hex-tiling
paper, Burley, Heitz & Neyret, Deliot & Heitz, Cohen et al., Lagae & Dutré, Vanhoey, Booth.
No GTX 1060 timings; `docs/research/terrain-texturing.md`, named by the shader, is not in
this tree.

## Sources (each mark above links to its own)
[iq]: https://iquilezles.org/articles/texturerepetition/
[gems2]: https://developer.nvidia.com/gpugems/gpugems2/part-ii-shading-lighting-and-shadows/chapter-12-tile-based-texture-mapping
[lagae]: https://doi.org/10.1145/1183287.1183296
[debruijn]: https://en.wikipedia.org/wiki/De_Bruijn_torus
[booth]: https://medium.com/@jasonbooth_86226/stochastic-texturing-3c2e58d76a14
[vanhoey]: https://www.researchgate.net/publication/262405409_On-the-Fly_Multi-Scale_Infinite_Texturing_from_Example
[hextile]: https://github.com/mmikk/hextile-demo
[hextile-code]: https://raw.githubusercontent.com/mmikk/hextile-demo/main/hextile-demo/hextiling.h
[hexpaper]: https://jcgt.org/published/0011/03/05/
[unity]: https://unity.com/blog/engine-platform/procedural-stochastic-texturing-in-unity
[burley]: https://jcgt.org/published/0008/04/02/paper.pdf
[stf]: https://arxiv.org/html/2407.06107v1
[fc5]: https://wolfand11.github.io/blogs/graphics/TerrainRenderingInFarCry5.html
[frostbite]: https://media.contentapi.ea.com/content/dam/eacom/frostbite/files/chapter5-andersson-terrain-rendering-in-frostbite.pdf
[bombing]: https://developer.nvidia.com/gpugems/gpugems/part-iii-materials/chapter-20-texture-bombing
