---
status: proposed
updated: 2026-12-26
---

# Graphics: the art guide

One page on how the game should look. Part of the [graphics plan](../graphics.md). The detail is in
[colour](art-colour.md), [textures](art-textures.md) and [plants](art-plants.md). Nothing is built
or seen on screen: every colour was chosen by eye and every lit value worked out by hand.

**The style:** *Ocarina of Time 3D* colour, textures gritty in the manner of *Gothic 2*, soft
shadows kept in the triangle corners, a plain blue sky, a fixed sun. Near is detailed, far is simple.
No character, no day or night. Grass tufts stay as they are. Trees keep their height.

## The style in ten rules

1. **Colour says what a thing is.** Each material has its own hue.
2. **Warm light, blue shade.** Shade is bluer and one step darker, never grey or black.
3. **Light ground, darker crowns, pale sky,** so a tree reads against both.
4. **Far is simple.** Things lose contrast, then turn sky blue. Only big shapes are left.
5. **Strong colour in spots:** flowers, mushroom caps, autumn crowns. Rock and earth are quieter.
6. **Grit up close, calm from afar:** pebbles and cracks, no big blotches in a texture.
7. **Textures have no sun in them.** Shape comes from the light; texture shade only marks cracks.
8. **Chunky plants with gaps,** told apart by outline, trunk and lightness alone.
9. **Nothing burns out.** No colour in any picture is above the ceiling below.
10. **All pictures are ours or free to use,** never taken or colour-sampled from a game.

## Light and haze

A dot on screen is its texture colour times the light, worked out **in linear light** (the
computer's true brightness, not the numbers in a paint program).

| thing | value |
|---|---|
| sun, a multiplier | (1.15, 0.95, 0.55), a warm `#ffeab8` |
| shade, a multiplier | (0.55, 0.62, 0.80), a blue: white in shade shows `#c4cee7` |
| flat ground in sun | 5 to 9% lighter on screen than the texture, a little warm |
| slope square to the sun | times (1.70, 1.57, 1.35) |
| ceiling for any texture or tint | red `ca`, green `d1`, blue `df`: `#cad1df` |
| openness in caves (`a` in [lighting](lighting.md)) | never under 0.45; raise it if caves look black |
| sky and far end of the haze | `#9ec4f0`, the same colour |
| haze on far mountains | violet-blue `#9aaee0` half way out (decided by the user), then into the sky's blue |
| haze | straight from 260 to 4800 units (130 m to 2.4 km) |

To try, shown to you side by side: a curved haze (10% at 900 units, 75% at 3000, 97% at 4800).
The violet-blue ends in the sky's blue, so no edge shows where the world stops.

## Palettes

Texture colours, dark / mid / light. Rock, deep rock, dirt, gravel and moss are the same everywhere.

| material | colours |
|---|---|
| dirt | `#4a2e1a` `#7a5030` `#a87848` |
| sand | `#93693a` `#c79e5b` `#cab47c` |
| stone | `#3b383d` `#767372` `#b1ada0` |
| deep stone (nothing darker) | `#34344a` `#4a4a62` `#676576` |
| snow | `#9cacc8` `#bcc8dc` `#cad1df` |
| gravel | `#4a4038` `#675a4c` `#948470` |
| moss | `#3a5420` `#58782a` `#80a83c` |
| badlands rock (a tint on stone) | `#62220f` `#a94f26` `#ca8648`, pale band `#caa677` |

| biome | ground | crowns after tint | accent |
|---|---|---|---|
| mixed forest | `#28451b` `#467226` `#7fad41` | `#1e3a18` `#356020` `#628c30` | litter `#80641f` |
| lush | `#124019` `#21712a` `#55ad3d` | `#0e3c24` `#1c6c38` `#48a848` | fern `#62bc28` |
| plains | `#446420` `#6e9e32` `#a9c45b` | `#34541c` `#5a8428` `#8ab040` | flowers `#cad0d2`, `#6446c8` |
| autumn woods | `#533513` `#a2711e` `#caa42d` | `#9c2c1c` `#c0621c` `#caa42d` | litter `#8a4a1c` |
| savanna | `#70561e` `#b19339` `#cabc68` | acacia, below | dry bush `#c8bc86` |
| desert | the sand row | cactus, below | bloom `#c8508c` |
| badlands | the badlands row | dry bush `#6a5428` `#948040` `#bca860` | cactus |
| tundra | `#445e72` `#849eaf` `#c6d0de` | conifer, dusted `#bcc8dc` | snow patches |

| plant | leaf or cap | bark or stem |
|---|---|---|
| conifer | `#123828` `#1f6040` `#4c9a58` | `#3a2018` `#6a3c28` `#96603c` |
| birch | `#3c6a18` `#74aa28` `#b4d04c` | `#2c2a2c` `#c8c4b4` `#cac8c0` |
| broadleaf | `#1c4418` `#3c7c20` `#86bc34` | `#3c2a1c` `#6c4c30` `#9c7850` |
| jungle | `#083c28` `#10743c` `#48bc48` | `#384030` `#707860` `#a8ac88` |
| acacia | `#44541c` `#7c9028` `#c0c450` | `#4c2c1c` `#885030` `#b87c4c` |
| giant mushroom, red | `#7c1810` `#bc3020` `#ca6028` | `#806c50` `#c8b890` `#cac0a4` |

Bush, snag, cactus and the other caps are in [plants](art-plants.md). A leaf picture is painted in
the colours above; each biome's tint moves it toward the crown colours. Conifer, broadleaf and
jungle crowns read darker than their ground; birch, acacia and autumn crowns are the light exceptions.

## Textures

Ground pictures cover 16 m (512 dots a side), leaf and bark pictures are 128. A ground picture has
at most 32 colours, a leaf picture 64. They must wrap with no seam (leaves do not wrap). Two
[settings](../graphics.md#one-shared-design), both off unless you turn them on, smooth the texture
dots and the edges; every picture is painted once and judged both ways.

| ground | shows |
|---|---|
| grass | blade clumps, dark soil between, clover, a few flowers |
| dirt | warm trodden earth, half-buried stones, roots, cracks |
| sand | broken wind ripples, grain, rare pebbles |
| stone | flat layered slabs, sharp cracks, ochre and green-grey stains |
| deep stone | tight blue-grey blocks, faint veins |
| snow | soft wind-packed lumps, blue hollows, faintest contrast |
| gravel | packed stones in ochre, rust, slate and pale |
| moss | round cushions, deep clefts |

Leaf pictures (10): conifer bough and top tuft, birch spray, two broadleaf clusters, three bush,
jungle rosette and vine; acacia later. Briefs, sources and licences: [textures](art-textures.md).

## Plants

Every kind has **12 shapes**: 3 outlines, each with 4 variations. Turn, size, tint and lean come on
top. Triangle budgets are in [trees and bushes](vegetation.md#detail-by-distance).

| kind | height, units (1 = 0.5 m) | seen from 200 m as | wave |
|---|---|---|---|
| conifer | 13 | narrow dark spire with saw-tooth sides | 1 |
| birch | 10 | white stick under a light, broken oval | 1 |
| broadleaf | 9 | wide lumpy dome | 1 |
| bush | 2.2 | low mound | 1 |
| jungle tree | 13 | bare pole, flat stacked plates | 2 |
| giant mushroom | 10 to 30 | wide cap on a fat stem | 2 |
| acacia, snag, cactus | 7.5, 8, 3.6 | umbrella, grey fork, green column | 3 |

Boulders, ferns, flowers and ground mushrooms are later work.

## What to make first

Once you say yes to coding, three things, each shown to you before the next:

1. **Dirt texture** on the ground, in two sharpnesses. It tests grit with bright colour.
2. **The same view lit:** warm sun, blue shade, the sky's blue; plus a cliff, a cave and snow or sand
   facing the sun. It tests the light and the ceiling.
3. **Stone on a mountain wall, then one broadleaf clump on a plain trunk.** They test repetition and
   cut-out leaves. Grass ground follows: it covers most of the screen and waits on the tints.

## How you will judge it

Pictures from the same views before and after, at 1 m, 15 m and 150 m, plus a short moving clip.

| look for | good when |
|---|---|
| colour | bright and cheerful, not olive or muddy; sand does not turn khaki in shade |
| shade | blue and readable; nothing black, nothing burnt white |
| grit | pebbles seen up close; one calm colour far off; no repeating pattern from above |
| reading | with colour removed, path, ground, trunk, crown and sky are still apart |
| distance | mountains show kilometres away and no edge at the horizon |
| settings | you pick hard or smooth texture dots, and edge smoothing off or on, from the clip |

## Against your pictures

The colour comes from the *Ocarina* cover: rich meadows, ochre paths, violet-blue distance. Its pink
clouds are not copied: the sky stays plain blue. The forest picture gives tree shapes and flower
spots; ours is brighter and warmer. *Gothic 2* gives grit, not its dull colour. The *Witcher* picture
gives giant mushrooms and layered plants. The night walk gives only the warm patch in cool surroundings.
