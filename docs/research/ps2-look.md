---
status: current
updated: 2026-12-26
---

# The PS2-era look: what makes it, and how atlas would get it

## Question

What exactly makes the look the user wants (a 2000s, PS2-style game: character and shadows of
Halo CE, textures of Gothic 2, foliage feel of *Metal Gear Solid 3*, no AA on textures, night
with a torch), and how to get it in Bevy 0.16?

## Answer

- Dark, warm-to-olive mid-tones, one strong low sun or one torch, coloured distance haze, and
  dense hard-edged cut-out foliage over photo-like ground textures. Not flat bright colour.
- Hard texels: nearest magnification, mipmaps kept, `Msaa::Off` (already set), alpha cut-out
  instead of blending.
- Light baked into vertices (the sun), one torch term in our own shaders, and a Halo-style
  projected shadow texture for the character. No PBR lighting.
- Grade with Bevy's `ColorGrading` and turn the tonemapper off, so authored colours arrive.

This moves away from `docs/design/art-direction.md` (*Ocarina of Time 3D*: colourful, smooth
filtering). If agreed, that note has to change.

## How to read the numbers

- *measured here*: read off this repository's code or files (not a timing; nothing was timed).
- *reported*: from a source listed below, or a constant read in Bevy's source.
- *estimated*: my judgement. **All hex colours are estimated by eye**; no pixel was sampled.

## The reference pictures

The pictures are the user's and are not in the repository.

| # | Picture | Palette (estimated) | Fog and light | Textures and silhouettes | Ground cover |
|---|---|---|---|---|---|
| 1 | Night, torch | sky `#1e1a4a`, far trees `#0e0c1c`, lit ground `#6e5a38` to `#c8a878`, flame `#ffcf6a`, skin `#a8685a` | blue-violet night, no visible fog wall; one warm light, radius about 3-4 character heights, soft falloff; contrast very high | soft (video compressed); trees are black cut-out shapes against the sky | leaf litter texture, a dry pale bush of many thin cards |
| 2 | Favourite trees | needles `#2a3d38` / `#4f6b50` / lit `#8aa86a`, birch bark `#a8a89c`, ground `#46565a`, grass `#3f7a30`, violet `#5a3fc0`, white `#e8e4d8`, orange `#c0502a` | cool blue shade, low warm light from the left; far slope falls to near black | chunky small texels; crowns are many small leaf clumps with gaps, thin pale trunks and branches visible through them; crowns reach near the ground | single upright tufts and flower clusters, spaced, ground seen between |
| 3 | MGS3 | ground `#3a3018` / `#6a5424`, moss `#556030`, haze `#4a6458`, far leaves `#2e4434`, tall grass `#7a8a50`, uniform `#585c38` | grey-green haze starting a few tens of metres off; diffuse light with painted dapples; low saturation, olive cast | bilinear-blurred, photo-based; canopy is layered cards; trunks are simple tubes | long separate grass blades in clumps about waist high, bare litter between |
| 4 | Halo CE | rock `#8a5a20` / `#c8922e` / shade `#3c2408`, sky `#4a70b8`, armour blue `#2838b0`, red `#a82820`, grass `#3a6020` | clear air, hard warm sun, soft-edged dark character shadow on the ground | sharp (re-release at high resolution); rocks are large flat facets with one stretched photo-like texture plus fine detail; little foliage | short flat grass texture, a few card ferns and young trees |
| 5 | Gothic 2 | earth `#4a3c30`, grass `#4c5428`, plaster `#9a988c`, beams `#1c1a18`, leather `#4a2c20`, steel `#8a8c90`, sky `#8890b8` | little fog; overcast, dim, low saturation; no visible character shadow | photo-derived, gritty, high local contrast, painted-in shade; blurred when near | ivy and ground mostly texture, a few upright plant cards |
| 6 | Witcher 3 (world wish) | fern `#5a9a28`, deep shade `#14200c`, caps `#b85a20` / `#b02c40`, sky `#48a8c8` | warm shafts, deep shade | not a PS2 target: wanted for content | ferns, curled shoots, daisies, giant mushrooms, boulders, a landmark tower |
| 7 | *Ocarina of Time 3D* cover (world wish) | grass `#2e7a20` / `#8ac030`, path `#b09030`, snow-pink peaks `#b070a0`, sky `#7890d8` / `#ffe8b8` | soft warm horizon glow, mountains fade to violet-blue | painting, not in-game | rolling meadows with flower speckle, a ring-cloud mountain, a far castle |

Read across them: the wanted feel is in 1, 2, 3 and 5 (muted, deep shade, warm against cool).
4 gives character shading and shadow, not the palette. 6 and 7 are wishes about what stands in
the world (ferns, giant mushrooms, landmarks, far mountains), not about rendering.

## What the old hardware and games did

**PS2 Graphics Synthesizer**

- 4 MB of embedded video memory, shared by frame, depth and textures; output up to 704×448
  NTSC (*reported*, Wikipedia [1]).
- Textures at most 1024×1024; 4- and 8-bit palettised formats with a 16- or 32-bit palette;
  filters from nearest to trilinear (*reported*, ps2tek [2]).
- Fog is one value per vertex, interpolated: `F·colour + (255−F)·FOGCOL` (*reported* [3]).
  Alpha test with a reference value is in the same chapter [3].
- What it looks like: small textures, blur when near, sparkle far off where mips were skipped,
  banding, hard foliage edges. A forum post says MGS3 showed no mipmapping (*reported*, weak,
  search result only, page refused to open).

**Halo CE (Xbox, 2001)**

- Level light is baked lightmaps; they also hold light direction for bump mapping (*reported*,
  c20 [4][5]). A placed object is shaded by the lightmap under it; sun shadows are soft and
  wide (*reported*, a porter's account [6]).
- Moving objects draw run-time shadows into **128×128** maps (*reported* [4]). An emulator
  developer's trace: each character into a 128×128 R5G6B5 target, four samples combined into a
  second one (the softness), projected onto the ground triangles nearby (*reported* [7]).
- Detail maps: a tiled grey texture multiplied ×2 over the base, faded to grey in its far mips
  (*reported* [5][8]). This is why its big rocks stay sharp up close.
- Models: up to 48 nodes (Xbox), 2 bones a vertex, 5 levels of detail (*reported* [9]).

**Gothic 2 (ZenGin)**

- Own `.TEX` container: DXT1/3/5, 16-bit or 32-bit, or 8-bit palette, with mipmaps (*reported*,
  ZenKit [10]); textures compile to 16 bits a pixel by default (*reported* [11]).
- Twice Gothic 1's texture resolution or so: Wikipedia says "by a factor of four" (*reported*
  [12]). Original sizes of 128 to 512 are a modder's claim seen only in a search result; the
  page did not open. **Not confirmed.**
- Static light is baked: lightmaps indoors, **vertex light outdoors**; an object takes the
  light of the ground under it (*reported*, a reimplementation's issue [13]).

**Metal Gear Solid 3**

- No developer account of its foliage was found. A community fix lists an option to force
  grass at all distances (so the game drops grass by distance), and a layered depth of field
  (*reported* [14]). Kojima's team went from 60 to 30 frames a second for the jungle
  (*reported*, search result of a talk write-up, not opened).
- So the "MGS3 feel" below is taken from the picture (*estimated*): separate long blades in
  clumps, layered canopy cards, green-grey haze, dappled ground, olive grade.

## "No AA on textures"

Read here as: no smoothing of texels and no multisampling. `Msaa::Off` is already set
(*measured here*, `src/loading.rs`). The user's wording should still be confirmed with a
side-by-side.

| Choice (`ImageSamplerDescriptor` [15]) | Looks | Costs |
|---|---|---|
| Today: linear mag, min, mip | soft; the 3DS look | none extra |
| **Nearest mag, nearest min, linear mip** (recommended) | crisp squares near; calm far; no visible mip steps | no more than today (*estimated*); rules out anisotropic filtering, which needs all filters linear [15] and is not used today (*measured here*) |
| Nearest mag, nearest min, nearest mip | the most retro; visible lines where mips change | cheapest sampling (*estimated*) |
| Nearest, no mips | sparkle and crawl on all distant ground | cache misses on far pixels, worse frame time (*estimated*); not recommended |

- BC7 (what atlas packs today) softens single texels; with nearest filtering try RGBA8 at 256²
  or 512² as well and compare.
- Alpha cut-out (`AlphaMode::Mask`): hard, crawling edges without MSAA, which is the look.
  Writes depth, needs no sorting; many layers of leaves cost fill. Plain mips make crowns thin
  out with distance; keep each mip's coverage the same [16] (tree cards already do, *measured
  here*, `docs/memory/foliage.md`).
- Avoid alpha blending for leaves: sorting and overdraw.
- Also off: FXAA, SMAA, TAA. None was found in `src` (*measured here*, by search for `Msaa`;
  the default camera adds none, *estimated*).

## Lighting and shadows

atlas's terrain, trees and cards are unlit today (*measured here*,
`docs/memory/rendering.md`). That suits the look: keep our own few terms.

**Sun.** Bake per vertex: `normal·sun` × sun visibility along the voxel grid, plus sky light
(already in the normal's w). Gothic outdoors did vertex light [13]; PS2 lit and fogged per
vertex [3]. Cost and the problem of mountains that are not loaded belong to the lighting note.
Vertex shading on coarse LODs gets blocky; fog hides most (*estimated*).

**Character shadow.**

| Way | Look | Cost |
|---|---|---|
| Blob quad | dark oval; floats or cuts into voxel slopes | near zero; needs a decal or a shader term |
| Planar projection of the mesh [17] | exact shape on flat floors only | second draw; wrong on our terrain |
| **Projected 128×128 silhouette** (Halo [4][7]) | soft character-shaped shadow that follows slopes | one tiny extra pass plus 1-4 samples in the terrain shader |
| Bevy cascaded shadow maps | real shadows everywhere | needs lit materials; the game's cheap setting is 2×2 on 1024² (*measured here*, `src/loading.rs` comment) |
| Stencil volumes [18] | hard crisp edges | much overdraw and custom pipeline work |

Recommendation: the projected silhouette. A second camera on its own render layer, ortho along
the sun (or from the torch), into a 128² image; the terrain shader takes a matrix and samples
it within a few units of the character. First step while there is no character shader work: a
blob term.

**Torch.** Bevy's `PointLight` does nothing to unlit materials, so add one term to the
terrain, foliage and character shaders: position, colour, radius. Starting values
(*estimated*): colour `#ffb060`, radius 16 units (8 m), falloff `(1 − d²/r²)²`, intensity
flicker ±8% at about 8 Hz from two sines; a small flame billboard at the hand. No torch
shadows (the picture shows none that matter). Per pixel, since the range is short.

**Night.** Picture 1 needs only a dark fog colour (`#1a1640`), a dim blue ambient
(`#2a2a55`) and the torch. Sky, stars, moon and a day cycle were removed by the user's choice:
see the questions.

## Haze, grading, resolution, glow

**Haze.** Keep Bevy's `DistanceFog` (`Linear`, `Exponential`, `ExponentialSquared`,
`Atmospheric` [19]). Now linear 260 to 3200 units (*measured here*). MGS3's close haze (tens
of metres) fights the far view the user asked for before. Proposal (*estimated*): exponential
squared, about 10% at 200 units, 50% at 900, full at 3000; tinted `#7f9a90` by day in forest.
A second, near green tint only under canopy is the MGS3 feel without hiding mountains.

**Grading.** Bevy's `ColorGrading` has exposure, temperature, tint, hue, saturation and
lift/gamma/gain for shadows, midtones and highlights [20]; `terrain.wgsl` already calls
`tone_mapping(out, view.color_grading)` (*measured here*). Note:

- The camera sets no `Tonemapping`, so Bevy's default (`TonyMcMapface`) applies [21] and
  reshapes the authored colours. Set `Tonemapping::None`; grading still applies with it [22].
  Not yet checked by screenshot.
- A 32³ LUT (a 256×128 strip, about 128 KB) is the other way [23]; it needs a post pass of
  our own. Use only if `ColorGrading` cannot reach the target.
- Starting grade (*estimated*): saturation 0.85, warm highlights, shadows lifted slightly
  toward `#101820`, gamma a little below 1.

**Low resolution.** Render the 3D scene into an image and draw it enlarged with nearest
sampling and an integer factor, as Bevy's `pixel_grid_snap` example does in 2D [24]. At 1080p:
540 lines (×2) or 360 (×3). PS2's 448 does not divide evenly. 360 makes thin grass and far
trees shimmer (*estimated*). UI stays at full resolution. Make it a setting and pick by eye.
16-bit colour with ordered dither is a cheap optional extra.

**Bloom.** MGS3 has glare. Bevy's `Bloom` needs an HDR camera [25], which also changes where
tone mapping happens, and our shaders would need checking. Leave for last, off by default.

## Style guide numbers

Scale: 1 unit ≈ 0.5 m (a 2 m photo is 4 units, `assets/textures/terrain/README.md`; *measured
here* as the stated rule).

| Thing | Number (*estimated* unless said) |
|---|---|
| Terrain texel density | **16 texels a unit** (32 a metre): 512² over 32 units. Today 32 a unit, stone 16 (*measured here*) |
| Trial set | 256² over 16 units (same density, more repeat); 8 a unit for the crunchiest |
| Texture memory, 8 layers RGBA8 with mips | 512²: about 11 MB; 256²: about 2.8 MB (arithmetic) |
| On screen | at 540 lines and 60° vertical view, 1 unit at 10 units covers about 47 px: a 16 t/u texel is about 3 px |
| Detail layer (Halo) | one grey 128² tiled every 2-4 units, ×2 multiply, gone by about 30 units |
| Palette per texture | 16-64 colours, made by quantising our own sources |
| Leaf, grass, bush atlases | 256² per species, leaf clumps of 64²; alpha cut at 0.5 |
| Character mesh | 3 000 to 5 000 triangles |
| Character textures | one 256² body, one 128² head, one 64² gear; nearest |
| Skeleton | 25 to 35 bones, at most 2 weights a vertex |
| Character height | 3.6 units (1.8 m) |
| Camera | third person, about 7 units behind, 3.5 up, pulled in when terrain is in the way |

## The character

- Budgets of the time (*reported*): Kratos in *God of War II* 5 700 triangles, 1 200 of them
  face, five textures [26]; Halo CE 48 nodes, 2 weights [9]. No figure for Master Chief or
  Snake from a developer was found.
- Original design only, textures our own. Suggestion (*estimated*): a traveller with hood or
  hat, short cloak, pack, boots and a torch; a readable outline from behind.
- Bevy 0.16: author in Blender, export glTF, load with `SceneRoot` and `GltfAssetLabel`,
  play with `AnimationGraph` and `AnimationPlayer` [27]. Up to 256 joints [28], far above
  need. Clips: idle, walk, run, jump, torch arm.
- Its material: our own unlit shader (sun term per vertex, torch, fog, ambient from the sky
  light of the voxel it stands in, as Halo and Gothic took the ground's light [6][13]).
- The character, orbit camera and collision were removed on 2026-12-07
  (`docs/decisions/2026-12-07-no-character-or-sound.md`); they are in `c32a1c3^` to reread.

## What fits atlas, in order

1. Nearest sampling and `Tonemapping::None`: two small changes, screenshot each.
2. Textures remade at 16 texels a unit, gritty, few colours (the texture maker plus our own
   photos; a quantise step would be new). Never from games.
3. `ColorGrading` and the haze.
4. Baked sun light, then the torch term and night colours.
5. Low-resolution setting.
6. Character, then its projected shadow.
7. Detail layer, bloom: only if still missing.

Each costs GPU time that nobody has measured yet; use a fixed `--view` and the frame numbers
of `docs/research/frame-pacing.md`.

## Questions for the user

1. Does "no AA on textures" mean hard square texels (recommended reading) or only no
   multisampling on edges?
2. The pictures are muted and dark; the agreed art direction is colourful *Ocarina 3D*. Does
   the new look replace it?
3. Night needs a time of day. Fixed night as an option, or a day cycle (removed before)?
4. Pictures 3, 4, 5, 7 have a sky with clouds; 4 has water. Both were removed. Bring a sky
   gradient back? Water?
5. MGS3's close haze or the far mountain view, where they collide?
6. Low internal resolution: yes, and how low?
7. Character: who is it (look, sex, gear)?

## Not found or uncertain

- How MGS3 draws foliage, grades colour or blooms: no developer source.
- Gothic 2's original texture sizes: not confirmed.
- PS2 mipmap level selection, dither matrix and edge AA details: the reference pages were
  unclear or empty.
- Halo CE's and Snake's triangle counts.
- Whether the tonemapper visibly changes our terrain: read in code, not seen.
- Hex values are by eye; picture 1 is a compressed video frame and 4 a high-resolution
  re-release, so neither shows original texel size.

## Sources

Opened:

1. [PlayStation 2 technical specifications](https://en.wikipedia.org/wiki/PlayStation_2_technical_specifications)
2. [ps2tek, GS textures](https://israpps.github.io/ps2tek/PS2/GS/Textures.html)
3. [ps2tek, whole document: GS fog, tests](https://israpps.github.io/ps2tek)
4. [c20, Halo renderer](https://c20.reclaimers.net/h1/engine/renderer/)
5. [c20, shader_environment](https://c20.reclaimers.net/h1/tags/shader/shader_environment/)
6. [Mjolnir, Lighting the classics](https://mjolnircore.com/blog/lighting-the-classics)
7. [hakuX issue 1038, Halo character shadows](https://github.com/jreinach-alt/hakuX/issues/1038)
8. [c20, bitmap](https://c20.reclaimers.net/h1/tags/bitmap/)
9. [c20, gbxmodel](https://c20.reclaimers.net/h1/tags/gbxmodel/)
10. [ZenKit, texture format](https://zk.gothickit.dev/engine/formats/texture/)
11. [Gothic Modding Community, textures](https://gothic-modding-community.github.io/gmc/zengin/textures)
12. [Gothic II, Wikipedia](https://en.wikipedia.org/wiki/Gothic_II)
13. [Gothic-Unity issue 488, how the original lights](https://github.com/Gothic-Unity-Project/Gothic-Unity/issues/488)
14. [MGSHDFix](https://github.com/ShizCalev/MGSHDFix)
15. `bevy_image` 0.16.1, `src/image.rs`, `ImageSamplerDescriptor`
16. [Castaño, Computing alpha mipmaps](https://www.ludicon.com/castano/blog/articles/computing-alpha-mipmaps/)
19. `bevy_pbr` 0.16.1, `src/fog.rs`
20. `bevy_render` 0.16.1, `src/view/mod.rs`, `ColorGrading`
21. `bevy_core_pipeline` 0.16.1, `src/tonemapping/mod.rs`
22. `bevy_core_pipeline` 0.16.1, `tonemapping_shared.wgsl`; `bevy_pbr` `render/mesh.rs`
23. [GPU Gems 2, chapter 24, lookup tables](https://developer.nvidia.com/gpugems/gpugems2/part-iii-high-quality-rendering/chapter-24-using-lookup-tables-accelerate-color)
24. `bevy` 0.16.1, `examples/2d/pixel_grid_snap.rs`
26. [PlayStation Blog, polygonal evolution](https://blog.playstation.com/2019/12/16/the-polygonal-evolution-of-5-iconic-playstation-characters/)
27. `bevy` 0.16.1, `examples/animation/animated_mesh.rs`
28. `bevy_pbr` 0.16.1, `src/render/skin.rs`, `MAX_JOINTS`

Seen only as search results (not opened; treat as leads):

17. Blinn's planar shadows, as cited in [lecture notes](https://www.cg.tuwien.ac.at/courses/Realtime/slides/VU.WS.2015/07Shadows_2015.pdf)
18. Stencil volume cost, [Chan and Durand](https://people.csail.mit.edu/ericchan/papers/smoothie/smoothie.pdf)
25. Bloom needing HDR: from Bevy's API as I know it, not reread here.
