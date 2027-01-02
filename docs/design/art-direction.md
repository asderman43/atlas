---
status: agreed
updated: 2027-01-02
now: docs/memory/rendering.md
---

# Art direction

The target look for atlas, in the user's words (2026-10-19):

> Ocarina of Time DS look: low-poly, colorful, good looking, but with an old feeling.

The reference is the **3DS remake, *The Legend of Zelda: Ocarina of Time 3D* (2011)**,
not the Nintendo 64 original or the DS Zelda games.

For the far distance the user added (2026-10-19):

> When looking in the distance I want more of that Breath of the Wild feeling of vast openness.

So the look is split by distance: **near is *Ocarina of Time 3D*, far is *Breath of the
Wild*.**

This is a goal, not a design decision. It is the yardstick for design decisions:
when two options are otherwise close, pick the one that fits this look.

## What the look means

- **Low-poly.** Few, large, visible faces. Facets are part of the style, not a
  defect to smooth away.
- **Colorful.** Saturated, readable colors. Surfaces read by color first,
  texture detail second.
- **Good looking.** Clean and deliberate, not noisy. Old hardware limits, done
  well, rather than a broken-looking retro filter.
- **Old feeling.** The look of the 3DS remake: a small screen (400×240 on the top
  screen), low-poly models with cleaner, more colorful textures than the N64
  original, simple lighting, and distance fading away instead of sharp detail
  all the way to the horizon. It is a polished handheld look, not a deliberately
  rough retro one.

## Near and far

| | near (around the player) | far (the horizon) |
|---|---|---|
| reference | *Ocarina of Time 3D* | *Breath of the Wild* |
| feel | chunky, colorful, readable | vast, open, calm |
| geometry | low-poly facets, visible steps | big silhouettes only: mountains, ridges, landmarks |
| color | saturated material colors | fades into the fog colour with distance (aerial perspective; the clear colour is the fog's, there is no sky dome) |
| distance cue | — | haze that tints and lightens, not an opaque fog wall |

The two fit together because the low-poly style hides coarse LOD well: a far chunk
meshed at a coarse LOD still looks like the near terrain, only simpler. The haze does
the rest.

### Where they collide

- **Fog vs. view distance.** *Ocarina of Time 3D* hides the world's end and LOD
  swaps behind close fog. Vast openness needs a long view and thin haze, so LOD
  changes become visible. Mitigations: haze that grows with distance, LOD swaps far
  enough out to fall inside the haze, and a dithered cross-fade instead of a hard
  swap (as built for trees; terrain swaps hard, see "As decided").
- **Low internal resolution vs. far readability.** A 400×240-style resolution makes
  thin far silhouettes shimmer and break up. Options: render at a higher resolution
  and keep the old feeling through color, geometry and lighting instead, or use a
  low resolution only up close (not practical in one frame), or accept some shimmer.
- **View distance vs. memory and streaming.** A long view means more LOD rings. This
  pushes toward far chunks being kept as meshes only, with no voxel grid, very
  coarse far LODs, and a cheap way to generate them. As built, the generator has no
  world bounds, and the view reaches 8000 units (`lod::VIEW`), up to 24,000 by
  `--view-distance`, into the fog.

## As decided

These were open when this note was written (the decision tables they pointed to
are gone; they are in git history). How each was settled:

- **Samples:** `S_MAX` 255 and `ISO` 127, fixed constants in `atlas-voxel`, not the
  small max the look leaned toward. The facets come from flat-shaded stone instead.
- **Normals:** flying edges takes each vertex's normal from the sample gradient.
  Stone and deep stone are flat-shaded (`Material::flat_shaded`), grass is smooth.
- **Material borders:** per-vertex material weights (one-hot from the mesher),
  height-blended in `terrain.wesl` by each texture's height map, rather than hard
  borders.
- **Textures:** 32×32 procedural pixel-art textures per material, 4 variants each
  (`render/terrain/textures.rs`), sampled linearly with the texels kept hard-edged
  in the shader. (Since 2026-12-26 files, 1024×1024 over 32 units, painted in the same
  palettes and sampled smoothly, as the 3DS remake's are: `docs/memory/rendering.md`.)
- **LOD swap:** trees crossfade by a dither (0.4 s). Terrain swaps hard:
  transition patches close the seams between levels, and a replaced mesh
  stays drawn 3 more frames (`OVERLAP_FRAMES`).
- **Mesh compression:** packed 24-byte vertices, 16-bit indices where they fit
  (`render/terrain/material.rs` `terrain_mesh`).

## Rendering ideas to evaluate

Candidates when this was written; notes say which were built:

- Flat or near-flat shading, possibly from face normals (built: flying edges flat-shades
  stone and deep stone, `Material::flat_shaded`).
- A limited color palette per material, set by material ID.
- Low-resolution textures, if textures are used at all. Smooth (bilinear) filtering is closer to
  the 3DS remake; nearest-neighbour is more retro than the reference.
- Rendering at a low internal resolution (around the 3DS's 400×240) and upscaling.
- Aerial-perspective haze: blend toward the sky color with distance, lightly near and strongly at
  the horizon, instead of a close opaque fog. (Built as distance fog from 260 to 200 short of
  the view distance, into the clear colour.)
- Simple lighting: ambient plus one directional light; baked or per-vertex shading instead of
  per-pixel detail.

## Open questions

- Is a fixed low internal resolution part of the look, or should it scale with the screen? A long
  view distance argues for scaling (see "Where they collide").
- How far should the player see? It sets the number of LOD rings, memory, and world bounds.
