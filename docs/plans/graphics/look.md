---
status: proposed
updated: 2026-12-26
---

# Graphics: look, textures, image settings

Part of the [graphics plan](../graphics.md). Sources:
[ps2-look](../../research/ps2-look.md), [graphics-baseline](../../research/graphics-baseline.md).
Numbers are **estimated** unless marked *now*. Hex colours are sRGB, judged by eye. Nothing is built.

**In one line:** a PS2-era game: muted, gritty, hand-made surfaces with hard texels, deep shade, warm light against
cool haze, and a night where one torch is the world.

| Picture (`data/graphics-refs/`) | What we take |
|---|---|
| 1, night torch (favourite) | blue-violet night, warm pool, black tree shapes: the mood target |
| 2, conifers and birches | cool blue-green shade, warm low light, small bright flower spots |
| 3, MGS3 | olive and brown, green-grey haze under trees, dappled ground |
| 4, Halo CE | large facets, one clear sun side and shade side, a solid character shadow; not its saturation |
| 5, Gothic 2 | the textures: photo-like grit, high local contrast, shade painted in, low saturation |
| 6, Witcher 3 | content: ferns, giant mushrooms, boulders. Not a rendering target |
| 7, Ocarina 3D cover | content: meadows, violet mountains, landmarks. Not a surface target |

## Art direction: what replaces *Ocarina of Time 3D*

If agreed, [art-direction](../../design/art-direction.md) is rewritten and a note goes in
`docs/decisions/`. Proposed text:

- **Near:** a 2000s PS2-era game. Character and shadow as Halo CE, textures as Gothic 2, foliage as
  MGS3. Low-poly facets stay. Colour is muted; saturation is kept for flowers, caps, flame, clothes.
- **Far:** unchanged in aim: vast openness, big silhouettes, haze that fades and tints.
- **Old feeling** comes from texels, palettes, vertex light and cut-out leaves, not from a filter.
- No sky dome, weather or water ([decision](../../decisions/2026-12-12-no-sky-or-weather.md)). The
  clear colour is the haze's colour. Night is one fixed look, not a day cycle.

## Image settings

| Setting | Proposed | Now |
|---|---|---|
| Resolution | native; no render scale (the user had it removed, [frame-pacing](../../research/frame-pacing.md)) | native |
| Multisampling, FXAA, TAA | off | `Msaa::Off` |
| World textures | nearest magnify and minify, **linear between mips**, mips kept, no anisotropy | all linear |
| Which textures | terrain, its code-made fallback, leaves, grass, cards, character, flame. Not UI text, not the data maps (`broad`, `climate`) | |
| Cut-outs | alpha test at 0.5, coverage kept per mip; no blending | |
| Tonemapping | `Tonemapping::None`: authored colours arrive, values over 1 clip | Bevy's default |
| Grade | day: saturation 0.85, warm highlights, shadows toward `#101820`, gamma 0.97; night: saturation 1.0. No bloom or dither | none |
| Light range | texel times vertex light, 0 to 2, 1 = as painted | unlit |

## Palettes

**Ground, by biome** (mean colour on screen at noon, before haze):

| Biome | Ground: dark / mid / light | Accent |
|---|---|---|
| mixed forest | `#24301c` / `#4a5428` / `#7a8a50` | leaf litter `#6a5424` |
| lush | `#142810` / `#2e4a24` / `#5a7a34` | fern `#5a9a28` |
| plains | `#3a4a20` / `#6a7a34` / `#a0a458` | flowers `#e8e4d8`, `#5a3fc0` |
| autumn woods | `#3a3018` / `#7a6428` / `#b09030` | rust `#a84c24` |
| savanna | `#5a4a24` / `#94803c` / `#c0ac68` | dry bush `#c8b890` |
| desert | `#7a5c34` / `#b08c54` / `#d8bc84` | cactus `#4f6b40` |
| badlands | `#4a2014` / `#8a4824` / `#c08040` | pale band `#c8a878` |
| tundra | `#46565a` / `#7a8a84` / `#d0d8e0` | snow shade `#8a9ac0` |
| rock (all) | `#2c2a28` / `#6a6660` / `#a8a498` | moss `#556030` |
| deep rock, caves | `#141416` / `#34343a` / `#58565c` | gravel `#5a5248` |

The grass texture is painted a neutral olive (`#4c5428`); the biome tints in
`src/render/terrain/climate.rs` get new targets from the mid column. Leaves take the same family,
one step darker than their ground.

**Light and haze, day and night:**

| | Day | Night |
|---|---|---|
| haze and clear colour | `#8a9cb0` (now `#9ec4f0`) | `#1a1640` |
| sun | `#fff0d0`, from the fixed `SUN` | none; a faint moon-like term `#303860` only if shapes vanish |
| ambient (shade side) | `#6a7890` | `#2a2a55` |
| torch | `#ffb060`, radius 16 units, `(1 - d²/r²)²`, flicker ±8 % | the same; it is the main light |
| flame; caves | `#ffcf6a` core, `#e0702a` edge; ambient falls to `#0a0c10` by sky light | the same |

**Haze curve:** exponential squared, density 0.0006 by day: about 1 % at 200 units, 25 % at 900,
65 % at 1700, 97 % at 3200 (now linear 260 to 3200). Night 0.0017: 11 % at 200, 90 % at 900.
A green near-haze under canopy (toward `#4a6458`, at most 25 % by 100 units) is a later trial.

## Texture sizes and texel density

1 unit is about 0.5 m; the character is 3.6 units ([character](character.md)).

| Thing | Size | Covers | Texels a unit |
|---|---|---|---|
| terrain, every material | 512² | 32 units | **16** (now 32; marble 16 at 1024² over 64) |
| `--texture-quality low` | 256² | 32 units | 8 |
| leaf and bark | array, 128², about 32 layers | | see the [vegetation plan](vegetation.md) |
| grass and flower cards; flame | 32 or 64 square; 8 frames of 32 x 64 | | |
| character and torch | one 256² atlas | | under 64 colours |

- One density everywhere on terrain, so `stone: marble` moves from 64 units a copy to 32.
- Palette: at most 32 colours a terrain material, 64 a leaf picture or the character.
- Array format: RGBA8 (about 11 MB, 8 layers with mips) if BC7 smears single texels, else BC7
  (about 2.8 MB). Task 3 decides by picture.
- Repetition shows more at 512² with grit. First flatten the picture (no standout stones); corner
  tiles ([texture-repetition](../../research/texture-repetition.md)) only if that fails.

## How our textures are made

**Our own, or CC0 photos. Never ripped, traced or colour-picked texel by texel from a game.**

1. Source: the user's own photo, a CC0 photo (Poly Haven, as `marble` is now), or a drawing by
   `examples/make_textures`. Each folder's source and licence go in
   `assets/textures/terrain/README.md`.
2. Cut and tile with `tools/texture_maker`; delight it (flatten large light and dark).
3. New steps in the tool: downscale to 512², raise local contrast, darken cracks and lows from the
   height map (painted-in shade), then quantise to the material's palette with no dithering.
4. Keep `height.png`: it decides borders between materials.
5. Judge in the game, not in an image viewer: near (2 units), 30 units, 300 units.

Gothic 2 means: visible pebbles, roots, crumbs and cracks at 0.1 to 1 units; strong small contrast,
weak large contrast; earth tones; nothing smooth or cel-like.

## Order of work

Fixed views for every check: meadow, forest and vista of graphics-baseline, plus one rock face at
2 units. Each picture is compared with `image_diff` against the one before.

| # | Task | Check |
|---|---|---|
| 1 | Nearest magnify and minify on terrain samplers, both paths; same helper for later textures | four views; a near view shows square texels; frame time within 0.1 ms |
| 2 | `Tonemapping::None` | four views; a flat known colour arrives within 2/255 in a far-from-fog pixel |
| 3 | One trial material (dirt) at 512², 256², and RGBA8 against BC7 | pictures to the user (set B) |
| 4 | Quantise, contrast and shade steps in the texture maker | its unit tests; same input gives the same bytes |
| 5 | Remake the eight terrain materials and rock at one density | `cargo test -p atlas`; four views; memory as said |
| 6 | New haze curve and day clear colour | vista: the far ridge still reads; world edge not visible from a peak |
| 7 | Biome tints and `ColorGrading` | one picture a biome against the palette table |
| 8 | Night colours (needs the lighting plan and the torch) | night picture beside `1.png` |
| 9 | Art direction, decision note, `docs/memory/rendering.md`, textures README | `python scripts/check_docs.py` |

1, 2, 4 and 6 need no other plan; 5 follows the picks from 3.

## Pictures to show the user

| Set | Choice | Default |
|---|---|---|
| A | filtering: linear (now); nearest with linear mips; nearest with nearest mips | middle |
| B | density on dirt: 32, 16, 8 texels a unit; 32 colours or full | 16, 32 colours |
| C | tonemapper: as now; none; none with grade | the last |
| D | haze: as now; new curve; new curve with green canopy haze | new curve |
| E | day mood: clear (`#8a9cb0`), overcast Gothic grey (`#8890a0`), warm evening (`#b09880`) | clear |
| F | night: haze `#1a1640`, darker `#0c0a20`, brighter `#24205a`, each with the torch | first |

Stills from the same four views; A also as a moving clip: shimmer shows only in motion.

## Budget (estimated, GTX 1060, 1080p)

| Item | GPU | Memory |
|---|---|---|
| nearest filtering | 0 | 0 |
| tonemapping off, grade | 0 to -0.05 ms | frees the tonemap table at most |
| haze curve | under 0.01 ms | 0 |
| terrain at 512² | 0 to -0.05 ms | 12.8 MB now; about 4.5 MB BC7, 13 MB RGBA8, with the maps |
| leaf, character, flame textures | counted in their plans | about 5 MB |

## Risks

- Nearest without MSAA or anisotropy shimmers on slopes and leaves; linear mips soften only part.
- Muted colour and hard haze can read as grey and flat before vertex light exists (the vista is
  one flat grey unlit, *now*): judge task 5 and 6 again after lighting.
- A 512² copy over 32 units repeats visibly on wide flat ground.
- Few colours plus height-blended borders may make ragged, noisy seams.

## Questions for the user

Work goes on with the answer in brackets.

1. "No AA on textures": hard square texels, or only no smoothing of edges? [hard texels, set A]
2. May the new look replace *Ocarina of Time 3D* as the art direction? [yes, as above]
3. Native resolution stays, or try a 540-line PS2-like picture as an option? [native]
4. Night as a start option beside day, or always night? [option, day default]
5. No sky stays, though pictures 4, 5 and 7 show one? [stays: plain haze colour]
6. Will you give photos of ground and rock of your own? [CC0 photos and drawn ones]
