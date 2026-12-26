---
status: proposed
updated: 2026-12-26
---

# Graphics: look, textures, sky

Part of the [graphics plan](../graphics.md). Sources:
[ps2-look](../../research/ps2-look.md), [graphics-baseline](../../research/graphics-baseline.md).
Numbers are **estimated** unless marked *now*. Hex colours are sRGB, judged by eye. Nothing is built.

**In one line:** *Ocarina of Time 3D* colour: low-poly, bright and readable, our own textures with
*Gothic 2* grit, a warm sun, blue shade, a plain blue sky.

The [art direction](../../design/art-direction.md) stays: near as *Ocarina of Time 3D*, far as
*Breath of the Wild*. Only its note that textures are sampled smoothly becomes a setting.

| Picture (`data/graphics-refs/`) | What we take |
|---|---|
| 7, Ocarina 3D cover (the target) | meadows, violet mountains, landmarks, the colour |
| 2, conifers and birches | the trees, small bright flower spots |
| 5, Gothic 2 | how textures are made: grit and crumbs, not its dull colour |
| 6, Witcher 3 | content: giant mushrooms, boulders |

## Image settings

| Setting | Proposed | Now |
|---|---|---|
| Resolution | native; no render scale (you had it removed, [frame-pacing](../../research/frame-pacing.md)) | native |
| Smooth texels, edge smoothing 4x | two settings, both off ([graphics](../graphics.md#one-shared-design)) | smooth texels, no edge smoothing |
| Which textures they act on | terrain, its code-made fallback, leaves, bark, cards. Not UI text or the data maps (`broad`, `climate`) | |
| Mips | blended between sizes, coverage kept on cut-outs; no anisotropy | |
| Cut-outs | alpha test at 0.5; no blending. Under 4x: leaf alpha sets how many of a pixel's four points it covers, the same in the depth and colour passes ([renderer](renderer.md)) | |
| Tone mapping and grading | none: colours arrive as authored, values over 1 clip | Bevy's default tone mapping |

## Sky, haze and light

| | |
|---|---|
| sky and far end of the haze | one blue, `#9ec4f0` (the haze colour *now*) |
| haze | keep *now*'s straight ramp, 260 to 4800 units; also try a curve: about 10% at 900 units, 75% at 3000, 97% at 4800 |
| sun and shade colours | warm and blue, [lighting](lighting.md) |
| caves | darker by ambient occlusion and sky light, never black |

No sky dome, clouds, weather or water ([decision](../../decisions/2026-12-12-no-sky-or-weather.md)),
and no night. Haze must stay thin enough to show mountains kilometres away.

## Ground colours

By biome, on screen in sunlight before haze. A starting point, picked again from pictures.

| Biome | Ground: dark / mid / light | Accent |
|---|---|---|
| mixed forest | `#2c4a1c` / `#4c7a28` / `#8ab844` | leaf litter `#8a6a28` |
| lush | `#14441a` / `#24782c` / `#5cb840` | fern `#6ac828` |
| plains | `#4a6a20` / `#78a834` / `#b8d060` | flowers `#f4f0e0`, `#6a4ae0` |
| autumn woods | `#5a3814` / `#b07820` / `#e8b830` | rust `#c8501c` |
| savanna | `#7a5c20` / `#c09c3c` / `#e0cc70` | dry bush `#d8c890` |
| desert | `#a0703c` / `#d8a860` / `#f0d490` | cactus `#4f8a40` |
| badlands | `#6a2410` / `#b85428` / `#e89850` | pale band `#e8c088` |
| tundra | `#4a6478` / `#90a8b8` / `#e4eef8` | snow shade `#90a8e0` |
| rock (all) | `#403c40` / `#807a78` / `#c0b8a8` | moss `#60802c` |
| deep rock, caves | `#202030` / `#44445c` / `#706c7c` | gravel `#706050` |

The grass texture is painted a neutral green; the biome tints in
`src/render/terrain/climate.rs` get new targets from the mid column. Leaves take the same family,
one step darker than their ground. Grass tufts are left as they are.

## Texture sizes and density

1 unit is about 0.5 m.

| Thing | Size | Covers | Texels a unit |
|---|---|---|---|
| terrain, every material | 512² | 32 units | **16** (now 32; marble 16 at 1024² over 64) |
| `--texture-quality low` | 256² | 32 units | 8 |
| leaf and bark | stack of 128², about 32 layers | | see [vegetation](vegetation.md) |

- One density everywhere on terrain, so `stone: marble` moves from 64 units a copy to 32.
- Palette: at most 32 colours a terrain material, 64 a leaf picture.
- Format: RGBA8 (about 11 MB, 8 layers with mips) if BC7 smears single texels, else BC7
  (about 2.8 MB). Task 1 decides by picture.
- Repetition shows more with grit. First flatten the picture (no standout stones); corner tiles
  ([texture-repetition](../../research/texture-repetition.md)) only if that fails.

## How our textures are made

**Our own, or free-licence (CC0) photos. Never ripped, traced or colour-picked from a game.**

1. Source: your own photo, a CC0 photo (Poly Haven, as `marble` is now), or a drawing by
   `examples/make_textures`. Each folder's source and licence go in `assets/textures/terrain/README.md`.
2. Cut and tile with `tools/texture_maker`; flatten large light and dark.
3. New steps in the tool: downscale to 512², raise local contrast, darken cracks and lows from the
   height map (painted-in shade), then recolour to the material's bright palette with no dithering.
4. Keep `height.png`: it decides borders between materials.
5. Judge in the game, not in an image viewer: near (2 units), 30 units, 300 units.

Gothic grit means visible pebbles, roots, crumbs and cracks at 0.1 to 1 units; strong small
contrast, weak large contrast; nothing flat or cel-like. The colour is Ocarina's, not Gothic's.

## Order of work

Fixed views for every check: meadow, forest and vista of graphics-baseline, plus one rock face at
2 units. Each picture is compared with `image_diff` against the one before.

| # | Task | Check |
|---|---|---|
| 1 | One trial material (dirt) at 512² and 256², RGBA8 against BC7, hard and smooth texels | pictures to you (sets A, B) |
| 2 | Contrast, shade and palette steps in the texture maker | its unit tests; same input gives the same bytes |
| 3 | Remake the eight terrain materials and rock at one density | `cargo test -p atlas`; four views; memory as said |
| 4 | Sky and haze colour, haze shape (with renderer stage 3) | vista: the far ridge still reads; no edge at the horizon |
| 5 | Biome tints | one picture a biome against the colour table |
| 6 | `docs/memory/rendering.md`, art-direction note, textures README | `python scripts/check_docs.py` |

The two settings themselves are [renderer](renderer.md) stage 5.

| Set | Choice shown to you | Default |
|---|---|---|
| A | hard or smooth texels; edge smoothing off or 4x | both off |
| B | density on dirt: 32, 16, 8 texels a unit; 32 colours or full | 16, 32 colours |
| C | haze: straight ramp or curve | as now |

Set A also as a moving clip: shimmer shows only in motion.

## Budget (estimated, GTX 1060, 1080p)

| Item | GPU | Memory |
|---|---|---|
| hard texels, tone mapping off, haze | about 0 | 0 |
| terrain at 512² | 0 to -0.05 ms | 12.8 MB now; about 4.5 MB BC7, 13 MB RGBA8, with the maps |
| 4x edge smoothing | unmeasured | unmeasured, grows with the screen |

## Risks

- Hard texels without edge smoothing shimmer on slopes and leaves; mips soften only part.
- Bright colour with grit can look busy; judge task 3 again once the land is lit.
- A 512² copy over 32 units repeats visibly on wide flat ground.
- Few colours plus height-blended borders may make ragged, noisy seams.
