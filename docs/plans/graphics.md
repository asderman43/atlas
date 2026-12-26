---
status: proposed
updated: 2026-12-26
---

# Graphics: the plan

Read this first. The details are in four parts: [light](graphics/lighting.md),
[renderer](graphics/renderer.md), [trees and bushes](graphics/vegetation.md),
[look](graphics/look.md). How it should look, on one page: the [art guide](graphics/art-guide.md).
The brief and your decisions: [checklist](graphics-checklist.md).
Nothing is built. Unless it says *measured*, every number here is **estimated**.

## The goal

The colourful look of *Ocarina of Time 3D* near you, and vast openness far off, as the
[art direction](../design/art-direction.md) already says:

- Bright, readable colour on low-poly shapes. Our own textures, gritty as in *Gothic 2*, but colourful.
- Soft, readable sun shadows, also from mountains you have never looked at.
- Varied forests of trees and bushes with cut-out leaves.
- A plain blue sky. A fixed sun: no night, no day cycle.
- You fly as now (noclip). There is no character.

## What exists now

The code is on Bevy 0.20, on branch `feature/far-chunks`, not yet merged into `dev`.

- No light: every surface shows its plain colour, fading into haze.
- You see to 5 km; far chunks are saved on disk after they are first made.
- Trees are flat-coloured blobs without leaf textures. Grass is three triangles a tuft.
- Land in full haze does not match the sky's colour, so the world's end shows as an edge.

## One shared design

Every part obeys this.

**Units.** 1 unit is about 0.5 m.

**Light.** Vertex lighting and vertex shadows, the old way: kept in the corners of the triangles.
Worked out when a chunk is built; after a dig or build, the chunks that only get a new shadow have
their corner values rewritten by the graphics card, without meshing again. No shadow map, no shadow height map, no
Bevy light.

`colour = texel × (shade colour × a + sun colour × s × facing)`, then haze.

| letter | means |
|---|---|
| `s` | how much sun reaches the corner: would the land hide it, and would anything nearby (overhang, arch, build) |
| `a` | how open the corner is: creases and caves are darker, never black |
| `facing` | the surface's angle to the sun: 1 squarely, about 0.58 on flat ground |

The sun is warm, the shade blue and light enough to read. The sun moves 3 degrees lower
(to 35) so that the near shadow test is exact and cheap. Overhangs and builds are shaded only
roughly at first. A tree takes one light value as a whole.

**Sky and haze.** Far mountains fade to violet-blue (your choice), then into the sky. One blue for the sky and the far end of the haze, with no tone mapping, so
they match exactly.

**Textures.** Our own, or free-licence photos; nothing taken from a game. Colourful, with
small-scale grit and little large-scale contrast. Ground 512² covering 32 units (16 dots a
unit); leaves and bark 128 px.

**Texture anti-aliasing** is two settings, chosen at start and both off unless you turn them on:

| setting | off (default) | on |
|---|---|---|
| smooth texels | up close each texture dot is a hard square: a pixel takes the nearest dot | a pixel blends the four nearest dots: soft up close, like the 3DS remake |
| edge smoothing, 4x | edges of land, trunks and leaf cut-outs are stair-stepped and can shimmer | each pixel is tested at four points (4x MSAA, also on leaf cut-outs): smoother edges, more graphics time and memory; the dots inside a surface do not change |

Far off, both use smaller copies of each texture (mips), blended between sizes.

**Rules from the code.** Terrain stays a pure function of position plus edits, ambient occlusion
reads no further than one sample (`APRON`), and the frame never waits for this work.

## The renderer

The game gets its own camera schedule on Bevy 0.20 (its "render graph" is such schedules), with its
own passes, shaders and pipelines, written only for this look. Be clear what that buys: **the game
already gets the graphics card choosing what is on screen, many shapes drawn with one order, and
shared buffers, without asking. Expect control, not speed.** Control means only the passes we need,
light in the corners, each tree with its own colour and light, haze that ends in the sky's colour,
and small shaders.

It goes in stages that each run and can be compared; the first two change nothing on screen.
If the own schedule fails, the passes run inside Bevy's. If it disappoints after stage 3, it can stop there ([renderer](graphics/renderer.md)).

## The parts in short

- **[Light](graphics/lighting.md).** The two shadow tests, ambient occlusion, tree light,
  updates after digging and building, far chunks on disk.
- **[Renderer](graphics/renderer.md).** Own schedule, passes and pipelines, the sky and haze, the two settings,
  instanced trees, a check of hiding what hills cover.
- **[Trees and bushes](graphics/vegetation.md).** Conifer, birch, broadleaf and bush first,
  12 shapes for every kind, cut-out leaves; later jungle tree, giant mushrooms, then cactus,
  snag and acacia. Today's tree height. Full trees to 180 units, flat cards beyond. Models by script.
- **[Look](graphics/look.md).** New ground textures, colours per biome, sky and haze.

## Budget

GPU time on the GTX 1060 at 1080p. Memory is graphics memory.

| part | GPU ms | memory MB |
|---|---|---|
| today's game, seeing 5 km (*measured*, depth and solid passes) | about 4.3 | 13 (ground textures) |
| vertex light | about 0.2 | about 11, to relight (the light itself uses free bytes) |
| new textures, sky, haze | about 0 | 0 |
| trees, bushes, giant mushrooms | 1.0 to 2.5 | 50 (38 of it far cards) |
| leaf and bark textures | in the above | 3 |
| **sum** | **5.5 to 7.0** | **77 added or replaced** |

- The 4.3 is from three still views, two runs each, with a card whose clock varies. It counts
  today's trees and grass; the trees get replaced. Measure again before trusting the sum.
- **The limit is 8 ms of GPU** of the 12.5 ms frame (80 frames a second).
- **4x edge smoothing is not in the sum.** Its cost is unmeasured; renderer stage 5 writes it down.
- **If GPU time runs over, cut:** fewer leaf cards a tree, then full detail to 40 units, then
  middle trees to 300 triangles. **Never cut:** sun shadows and readability.
- **Processor:** under 1 ms a frame for 6,000 trees (unmeasured). A chunk build (5.4 to 7.8 ms,
  *measured* before far chunks) takes about 1 to 1.5 ms more for shadows and occlusion, in the background.

## Roadmap

In order. Each step is its own branch or branches and ends in something to look at.

| phase | work | you see | needs |
|---|---|---|---|
| 0 Ready | merge far chunks into `dev`; renderer stage 0 (count and time today's drawing, occlusion culling too); trials marked 0 | numbers and pictures | your yes to start coding |
| 1 Own drawing | renderer stages 1 to 3b | the same picture, then a matching blue sky | 0 |
| 2 Light | light tasks 1 to 6, renderer stage 4 | lit land and trees, mountain shadows, readable caves | 1 for the shader; the sums can start at once |
| 3 Surfaces | look tasks, renderer stage 5 | new textures and colours, the two settings | 1; best after 2 |
| 4 Trees | plants tasks 1 to 7, renderer stage 6 | new trees and bushes, lit | 2 |
| 5 Wider world | plants tasks 8 and 9 | jungle trees, giant mushrooms, new cactus and acacia | 4 |
| 6 Tidy | renderer stages 7 and 8, docs | the old drawing path gone | 4 |

## Trials

On `experiment/...` branches, never merged. GTX 1060, 1080p, one game at a time.

| trial | phase | question | pass mark |
|---|---|---|---|
| light 1 | 0 | does the land test agree with an exact march | 97% within 0.25; under 2 ms a chunk footprint |
| light 2 | 0 | pictures: slopes, cliff, arch, forest | you call it soft and readable; no burnt-out patches; under 0.3 ms GPU added |
| light 3 | 0 | seams: an arch across a chunk border | no step seen; else feed shade in from the sunward faces, timed |
| light 4 | 2 | cost of shadows and occlusion | under 1.2 ms added a chunk |
| light 5, 6 | 2 | digging and building, unseen mountains | shadows update within 0.1 s; no more late chunks while digging; see [light](graphics/lighting.md) |
| light 7 | 0 | new light into a built chunk, on the graphics card | at most 5 µs of CPU a chunk, no vertex copy; see [light](graphics/lighting.md) |
| plants E1 | 0 | Blender script or our own generator | Blender, unless it misses budgets or you like the other better |
| plants E2 | 0 | thousands of separate trees | 6,000 trees and their bushes: under 1 ms processor, under 200 draws |
| plants E3 | 0 | cost of leaf cards, also with 4x edge smoothing | trees and bushes at most 2.5 ms; the 4x cost written down |
| plants E4, E5 | 4 | where flat cards can start; mips and leaf light | you see no swap; you pick |
| look A, B | 0 | hard or smooth texels, texture density | you pick from pictures |

**Four earlier trials were stopped, uncommitted, with no results**, when you said no coding yet.
They are in `.claude/worktrees/agent-a5fd2de2aedd1cdd7/data/`, on the old Bevy 0.16 code:

| branch | folder | holds | now |
|---|---|---|---|
| `experiment/vertex-light` | `wt/light` | shadow height map, occlusion | the map is refused; the occlusion reads too far |
| `experiment/grass-far` | `grass-far/wt` | far grass | waits with the grass |
| `experiment/ps2-look` | `wt/look` | samplers, trial textures | partly useful for look A, B |
| `experiment/blender-foliage` | `wt/blender` | plant scripts for Blender | useful for plants E1 |

## Questions for you

Unanswered ones go on with the recommendation.

| # | question | recommendation |
|---|---|---|
| 1 | The own renderer gives control, not speed. Still worth it? | yes; stop after stage 3 if it disappoints |
| 2 | May trees cast no shadow on the ground at first? | yes; add shade under crowns later |
| 3 | Grass stays as it is, so it will stay bright inside a shadow. Accept that for now? | yes; judge from pictures |
| 4 | May the old `lit` test mode and its lantern be removed at the end? | yes |
| 5 | Giant mushrooms: how tall, and where? | up to 30 units (15 m), in groves of their own |
| 6 | Will you give your own photos of ground and rock? | not needed: free-licence photos and drawn ones |

## Left out

- **A character**: a later, separate story. The camera stays noclip. No torch, night or day cycle.
- Shadow maps, shadow height maps, bounce light. Water, weather, clouds, sound.
- Screen effects such as bloom, a low-resolution mode, detail textures.
- A renderer that does its own culling: Bevy's already does it.

## Future

Nothing here changes now; today's grass and mushrooms stay as they are.

- **Grass**, as dense and far as the card allows ([research](../research/grass.md)).
- **Ferns, flowers and ground mushrooms.**
- **Boulders**, as in the reference pictures. No task yet.

## Risks

- Chunks that arrive late are already the open problem; shadows add to their work.
- Cut-out leaves drawn over each other are the likely cost, and they shimmer without smoothing.
- Hard texels shimmer far off and on slopes. That is what the settings are for.
- Slopes nearly in line with the sun may blotch with false shade.
- Bevy's inner interfaces change with each release; our own drawing code must follow.
- The cost of thousands of separate trees on the processor is unmeasured.
- The unfinished trials sit inside a temporary agent folder. Removing that folder loses them.

## Words

| word | means |
|---|---|
| texel | one dot of a texture |
| mip | a smaller copy of a texture, used far off |
| pipeline, shader | the small programs, with their settings, that tell the graphics card how to paint |
| draw | one order to the graphics card to draw something |
| card | a flat picture standing in for a far tree |
