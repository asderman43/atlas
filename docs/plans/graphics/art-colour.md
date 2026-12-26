---
status: proposed
updated: 2026-12-26
---

# Graphics: colour, value and haze

The detail behind the [art guide](art-guide.md); adds to [look](look.md) and [lighting](lighting.md). Nothing
is built or seen on screen: hex chosen by eye with the reference pictures as a guide (none sampled),
lit values calculated by hand.

## Rules in plain words

1. **Colour says what a thing is.** Each material has its own hue; grit stays inside it.
2. **Warm light, blue shade.** Shade changes hue and drops one step; it never turns black or grey.
3. **Bright ground, darker leaves, pale sky.** A tree reads against ground and sky by value alone.
4. **Far is simple.** Things lose contrast, then turn sky blue. Only big shapes survive.
5. **Saturation is spent in spots:** flowers, mushroom caps, autumn crowns. Rock and earth are quieter.
6. **From picture 1, the feeling, not the night:** a warm lit patch in cool surroundings, leaf litter,
   dense dark plants framing light ground. From 7: fresh meadows, violet-blue distance. From 6: layered plants.

## Sun, shade, haze, sky

`colour = texel × (shade × a + sun × s × facing)`, **in linear light**, sRGB only at the two ends
([lighting](lighting.md)). Done on sRGB values instead, shade would be far darker.

| | linear multiplier | as a hex |
|---|---|---|
| sun | (1.15, 0.95, 0.55) | hue `#ffeab8` (at full strength) |
| shade | (0.55, 0.62, 0.80) | a white surface in shade: `#c4cee7` |
| flat ground in sun, facing 0.577 | (1.217, 1.171, 1.119) | on screen about 9%, 7%, 5% over the texture |
| slope square to the sun | (1.70, 1.57, 1.35) | |
| sky, clear colour and end of haze | | `#9ec4f0` |
| haze | ramp 260 to 4800 | the same blue; option to try: `#9aaee0` mid way, ending in `#9ec4f0` |

What these sums mean for textures:

- **Ceiling.** No clipping anywhere needs every texel, after its tint, at or under R `#ca`, G `#d1`,
  B `#df` (1 ÷ 1.70, 1.57, 1.35). Ground and plant colours obey it, brightest dots included.
- **To get a texture from a wanted on-screen colour** (flat, sunlit), multiply sRGB by (0.92, 0.94, 0.95).
- **Caves can go black.** At `s` = 0 and `a` = 0.45, a mid `#4a4a62` shows about `#202237`. A darker texel
  `#202030` at `a` = 0.35 shows `#080915`. So: `a` never under 0.45, deep rock never under `#34344a`.
- **Warm colours dull in blue shade** (sand `#c79e5b` shows about `#977e52`). If pictures look khaki,
  raise shade's red to 0.62.

## Ground materials (texture colours: dark / mid / light)

| material | hex | note |
|---|---|---|
| dirt | `#4a2e1a` `#7a5030` `#a87848` | |
| sand | `#93693a` `#c79e5b` `#cab47c` | also desert ground |
| stone | `#3b383d` `#767372` `#b1ada0` | warm light, cool cracks |
| deep stone | `#34344a` `#4a4a62` `#676576` | |
| snow | `#9cacc8` `#bcc8dc` `#cad1df` | sunlit about `#cdd6e7`, shade `#8fa1c7` |
| gravel | `#4a4038` `#675a4c` `#948470` | |
| moss | `#3a5420` `#58782a` `#80a83c` | |
| badlands rock | `#62220f` `#a94f26` `#ca8648` | pale band `#caa677` |

`stone` is a photo now (marble): recolour it to the stone row.

## Per biome (texture colours, dark / mid / light)

| biome | grass | leaves and bush | accent |
|---|---|---|---|
| mixed forest | `#28451b` `#467226` `#7fad41` | `#1e3a18` `#356020` `#628c30` | litter `#80641f` |
| lush | `#124019` `#21712a` `#55ad3d` | `#0e3c24` `#1c6c38` `#48a848` | fern `#62bc28` |
| plains | `#446420` `#6e9e32` `#a9c45b` | `#34541c` `#5a8428` `#8ab040` | flowers `#cad0d2`, `#6446c8` |
| autumn woods | `#533513` `#a2711e` `#caa42d` | crowns `#9c2c1c` `#c0621c` `#caa42d` | litter `#8a4a1c` |
| savanna | `#70561e` `#b19339` `#cabc68` | acacia ([plants](art-plants.md#kinds)) | dry bush `#c8bc86` |
| desert | sand row | cactus ([plants](art-plants.md#kinds)) | bloom `#c8508c` |
| badlands | rock row | dry bush `#6a5428` `#948040` `#bca860` | cactus as desert |
| tundra | `#445e72` `#849eaf` `#c6d0de` | conifer, dusted `#bcc8dc` | snow patches, snow row |

Rock, deep stone, dirt, gravel and moss are the same in every biome; only grass is tinted by climate.
The grass mids are the targets for `climate.rs`. Today's grass tufts stay: judge ground against them.

Trunk, leaf picture and mushroom colours are in [plants](art-plants.md). The leaf column above is what
the biome's tint turns a leaf picture toward.

## Value contrast

Approximate lightness (L*, 0 black to 100 white), flat in sun → in shade: grass 46 → 34, dirt 41 → 30,
stone 52 → 38, sand 72 → 54, snow 85 → 65; the sky 78.

- Conifer, broadleaf and jungle crowns sit about 7 to 12 L* under their ground after the tint; birch,
  acacia and autumn crowns are the light exceptions. Trunks under or clearly over, never equal.
- Inside one texture: neighbouring dots up to about ±12 L*, more only in thin cracks and single
  highlights; patches wider than 4 units within ±4.
- Between materials that meet: at least 10 L* apart, or a clear change of hue (grass 46, dirt 41: hue).
- Sun against shade on one surface: 12 to 20 L*. Much less is flat, much more hides the shade's colour.
- Snow against the sky differs by only 7: give peaks grey rock flanks and blue shade, not more white.
- Check a picture in greyscale: path, ground, trunk, crown and sky should still be apart.

## Avoid

- Olive-brown-grey everywhere (the grade in [ps2-look](../../research/ps2-look.md), pictures 3 and 5):
  take their grit, not their colour.
- Black shadows, pure white, pure `#00ff00`-like greens.
- Tone mapping, grading, bloom, or a haze colour that differs from the sky at the far end.
- Close thick fog: it hides the openness asked for.
- Large light and dark blotches painted into textures; they fight the vertex light and repeat.
- Painted-in shade from one side: the sun comes from the light, texture shade only marks cracks.
- Clouds, sky dome, water, night: not wanted. The cover's pink clouds are not a target.

## What the two games do, and how sure

- **Breath of the Wild** (CEDEC 2017 talk as reported by IGN Japan, [repost][b]): near, middle and far are
  treated differently; far things are simplified because full detail looked cluttered; the haze was tuned
  for effect over physics; classic fog only in some places. Producer Aonuma calls the style gouache-like,
  to guide the eye (search summary only, article not opened). Takizawa stresses that the style serves
  visibility ([interview][t]).
- **Ocarina of Time 3D:** Miyamoto says many textures were redone ([Iwata Asks][i], search summary only).
  Players report brighter, more saturated colour and less fog than on the N64 (forum posts, search only).
- **Not confirmed:** no developer account of either game's palettes, value rules, shade colour or haze
  numbers was found. Every number here is our own choice.

[b]: https://www.thefamicast.com/2017/12/part-5-art-and-implementation-of-3d.html
[t]: https://zeldauniverse.net/2017/03/14/takizawa-explains-how-the-wind-waker-hd-inspired-the-visual-style-for-breath-of-the-wild/
[i]: https://iwataasks.nintendo.com/interviews/3ds/zelda-ocarina-of-time/4/5/
