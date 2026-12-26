---
status: proposed
updated: 2026-12-26
---

# Graphics: the plan

Read this first. The details are in four parts: [light](graphics/lighting.md),
[plants](graphics/vegetation.md), [look](graphics/look.md), [character](graphics/character.md).
The brief and what is done: [checklist](graphics-checklist.md). Nothing is built. Unless it says
*measured*, every number here is **estimated**.

## The goal

A game that looks like it is from the early 2000s, on a PlayStation 2:

- Surfaces with hard, square texture dots and no smoothing, gritty like *Gothic 2*.
- Sunlight and shade painted over the land, also the shade of mountains you have never looked at.
- Many trees, bushes and ferns, and grass as far out as the machine allows.
- A traveller you walk with, with a clear shadow as in *Halo CE*.
- A night where one torch is most of the light.

## What exists now

Read from the code and measured on the GTX 1060 ([baseline](../research/graphics-baseline.md)):

- No light at all. Every surface shows its plain colour, fading into haze far off.
- Trees are flat-coloured blobs without leaf textures. Grass is three triangles a tuft, gone by 75 units.
- No character: it was [removed](../decisions/2026-12-07-no-character-or-sound.md). This plan
  brings it back. Sound stays removed.
- There is much room: a frame takes 2.5 to 3.1 ms, the graphics card about 1 ms of it (*measured*).
  The game's own limit is 12.5 ms (80 frames a second).

## The look

Muted olive and brown ground, deep cool shade, warm sun or torch light, coloured haze. Low-poly
facets stay. Bright colour only for flowers, mushroom caps, flame and clothes. Far off, the aim is
as before: openness and big shapes. No sky, water, weather or day cycle. This replaces the
*Ocarina of Time 3D* [art direction](../design/art-direction.md), if you agree.

## One shared design

Every part obeys this. Storage and trials are [at the end](#for-whoever-builds-it).

**Units.** 1 unit is about 0.5 m. The character is 3.6 units (1.8 m).

**Light.** One rule for everything, and none of Bevy's own lights or shadow maps:

`colour = texel × (sunlight × s + shade light × a + torch colour × t)`, then haze.

| letter | means | comes from |
|---|---|---|
| `s` | how much sun reaches the point | the shadow-height map, sky light, the surface's angle, tree shade |
| `a` | how open the point is (creases and caves are darker) | sky light and ambient occlusion |
| `t` | torch light, up to 8 torches, one colour, no torch shadows | the nearest lights |

Terrain and trees work it out at each corner of a triangle. A grass tuft takes the light of its
root. Far tree cards take no torch light. The character takes one sun value for its whole body.
Brightness runs from 0 to 2, where 1 is "as painted".

**Shadow-height map.** A table round the camera that says, for each spot on the ground, how high
you must be to see the sun. It is worked out from the world generator, so a mountain shades even
when it was never built. 1024 × 1024 cells of 8 units, soft edge of 2 units. Player edits update it.

**Textures.** Nearest-texel, with smaller copies (mips) for distance, no anti-aliasing, hard
cut-out edges, no blending. One pick of how mips change (from pictures) holds for all.

| textures | size |
|---|---|
| ground and rock | 512² covering 32 units, 16 texels a unit, at most 32 colours each |
| leaves and bark | a stack of 128 px pictures, about 32 |
| grass, flowers | a stack of 64 px pictures, about 32 |
| character and torch | one 256², under 64 colours |

All are our own or free-licence photos. Nothing is taken from a game.

**Rules from the code.** Terrain stays a pure function of position plus edits, ambient occlusion
reads no further than one sample (`APRON`), and the frame never waits for this work.

## The parts in short

- **[Light](graphics/lighting.md).** The shadow-height map, ambient occlusion, tree shade on the
  ground, torches. It is approximate under overhangs, arches and floating builds.
- **[Plants](graphics/vegetation.md).** Conifer, birch, broadleaf and bush first, 12 shapes each,
  with cut-out leaves; later a jungle tree and giant mushrooms. Full trees to 180 units, flat cards
  to 3400. Grass in four rings to 400 units, then the ground's colour. Models made by script.
- **[Look](graphics/look.md).** Hard texels, new ground textures, colours per biome, haze, grading.
- **[Character](graphics/character.md).** A hooded traveller, third-person camera, walking on the
  land (also on what you just dug), a silhouette shadow, a hand torch. Tab gives the flying camera.

## Questions for you

Unanswered ones go on with the recommendation. The parts' smaller questions do too.

| # | question | recommendation |
|---|---|---|
| 1 | May this muted, darker PS2 look replace the colourful *Ocarina of Time 3D* one? | yes |
| 2 | "No AA on textures": hard square texture dots, not only unsmoothed edges? | hard dots; confirm from pictures |
| 3 | Night: a choice at start beside day, or always night? Still no sky? | a choice, day by default; no sky |
| 4 | Is a lean hooded traveller with a pack, about 1.8 m, right? | yes |
| 5 | Start as the character, or as the flying camera? | the character; Tab for flying |
| 6 | Shadows soft-edged with readable blue-grey shade, or crisp and near black? | soft and readable |
| 7 | May overhangs, floating builds and deep dug pits be shaded only roughly at first? | yes |
| 8 | Tall grass to your waist (it hides things) or to your knee? | to the waist, in patches only |
| 9 | Trees are 4.5 to 6.5 m now. Make them about 1.5 times as tall? | yes, checked by picture |
| 10 | 12 shapes for every kind, also cactus, snag and acacia, near and far? Or 4 a kind far off (saves 25 MB, a tree may change shape)? | 12 everywhere, as you asked |

## Budget

GPU time in ms on the GTX 1060 at 1080p. Memory is graphics memory.

| part | day | night | at most | memory MB |
|---|---|---|---|---|
| terrain and today's drawing (*measured*, 1.0) | 1.0 | 1.0 | 1.0 | 13 (ground textures) |
| sun, shade, occlusion, tree shade | 0.5 | 0.5 | 0.5 | 8 |
| torches | 0 | 0.4 | 0.4 | 0 |
| texels, haze, colour | 0 | 0 | 0 | 0 |
| trees, bushes, giant mushrooms | 1.0 to 2.5 | 1.0 to 2.5 | 2.5 | 50 (38 of it far cards) |
| grass, ferns, flowers, small mushrooms | 0.5 to 1.5 | 0.5 to 1.5 | 3.0 | 10 |
| leaf and ground-cover textures | in the above | | | 4 |
| character, its shadow, flame | 0.25 | 0.3 | 0.3 | 1 |
| **GPU and memory sum** | **3.3 to 5.8** | **3.7 to 6.2** | **7.7** | **86** |
| processor, ms a frame (trees, character) | 1.3 | 1.3 | unmeasured | |

- **The 1.0 ms base is the least frame of 120 in three still views**, not a worst case. Measure
  the worst view and a flight before trusting the sum.
- **The limit: 8 ms of GPU** of the 12.5 ms frame. Every part at its most (7.7) still fits. The
  first row counts today's trees and grass (0.3 ms), which are replaced.
- 86 MB is **added or replaced textures and plants, and the shadow map**, not all the game uses.
  It is small on a 6 GB card. Before the jungle tree and giant mushrooms it is 9 MB less.
- **If GPU time runs over, cut in this order:** (1) grass density back to the table's, at most 1.5 ms;
  (2) fewer leaf cards a tree, full detail to 40 units, middle trees to 300 triangles; (3) 4 torches
  for 8; (4) no rock facets; (5) grass ends at 220 units. **Never cut:** sun shadows, hard texels,
  the character.
- **If memory runs over:** 4 far-card shapes a kind (25 MB less), compressed ground textures (9 MB).
- **In the background:** shadow heights about 1.2 core-seconds at start, up to 0.5 ms more a chunk
  for occlusion (today 5.4 to 7.8 ms, *measured*), about 2 ms a near chunk group for grass.

## Roadmap

In order. Each phase is its own branch and ends in something to look at. Task numbers are the parts'.

| phase | work | you see | needs |
|---|---|---|---|
| 0 Choose | move to Bevy 0.20 lands; baseline redone, with worst view and flight; trials light 1 and 2, plants E1, E2, E3, E5, look A and B, character size | pictures and timings; you pick | your yes to start coding |
| 1 Surface | look 1 to 7 | hard texels, new ground, haze and colours | 0 |
| 2 Sun and shadow | light 1 to 7; colours and haze (look 6, 7) checked again when lit | lit land, mountain shadows, dark caves | 0; better after 1 |
| 3 Trees | plants 2 to 7 with 6b, light 8a and 9 | new trees and bushes, lit, with shade under them | 2 for light; 0 for the model method |
| 4 Ground cover | plants 8 to 10, light 8b | grass to 400 units or farther, ferns, flowers | 3 (textures), 2 |
| 5 Walk | character 2 to 4, with a plain stand-in body | walking the land in third person | 0 (size) |
| 6 Traveller | character 5 to 8 | the animated character, lit, with shadow | 5, 2, 4 (grass shadow) |
| 7 Night | light 10, character 9 and 10, look 8 | torch, flame, night | 2, 3, 4, 6 |
| 8 Wider world | plants 11 and 12 | jungle trees, giant mushrooms, new cactus and acacia | 3 |

Phase 5 can run beside 2 to 4. Until phase 3, old trees only take the map's shadow. Each phase
updates its own `docs/memory/` files; look 9, plants 13 and character 11 are the docs tasks.

## Left out

Water, sky, weather, sound, day and night cycle. Shadow maps, bounce light, torch shadows (but the
character's), trees shading trees. Grass that casts shadows or bends round you, felling animation.
Screen effects such as bloom, a low-resolution mode, detail textures. GPU-driven culling.

## Risks

- Chunks that arrive late are already the open problem; occlusion and grass add to their work.
- Cut-out leaves drawn over each other are the likely cost, and they shimmer without anti-aliasing.
- Sloping ground may blotch with false shade; it has its own pass mark.
- Scripted models and animation may look stiff. Judged from pictures early.
- A 3.6-unit body may not fit caves and tunnels made for a flying camera.
- Unlit textures have shade painted in; lit on top, they may look doubly dark.
- The cost of thousands of separate trees on the processor is unmeasured.
- The move to Bevy 0.20 may change what the parts rely on (table below).
- The unfinished trials sit inside a temporary agent folder. Removing that folder loses them.

---

# For whoever builds it

## Vertex data and shader outputs

| what | bytes | holds |
|---|---|---|
| terrain | 24, as today | ambient occlusion goes in a byte that is free now |
| near trees, bushes | 28 | position, direction, texture place, colour, wind and leaf picture |
| far tree cards | 32, as today | |
| grass, ferns, flowers | 12 a tuft, plus a few shared shapes | layout in the plants part |
| character | standard animated model, at most 2 bones a corner | |

Terrain passes 13 numbers a corner today, each about 0.1 ms, and gets three more: `s`, `a`, `t`,
kept apart so the character's shadow can darken only sun (or only torch). Faceted rock may need
one more. Count the 0.3 ms as spent: rebuilding the position from depth to free three is under
"Tried and dropped" in [terrain-texturing](../research/terrain-texturing.md). Measure the three
added outputs early, in trial light 2.

## Trials

On `experiment/...` branches, never merged. GTX 1060, 1080p, one game at a time. Those marked 0
run in phase 0; the rest are checks inside the phase given.

| trial | phase | question | pass mark |
|---|---|---|---|
| light 1 | 0 | does the map agree with exact shadows | 97% at 8-unit cells (else 4); 15 to 38 degree slopes facing away: under 3% wrongly shaded; heights under 2 core-seconds; sweep under 5 ms |
| light 2 | 0 | shade at corners or at pixels; cost of three more outputs | corners add under 0.4 ms; pixels only if clearly better and under 0.5 ms |
| light 3 | 2 | smooth or faceted rock | you pick; facets add under 0.1 ms |
| light 4 | 2 | ambient occlusion | under 0.5 ms a chunk; no seam between chunks |
| light 5 | 2 | mountain out of sight | same shadow as with everything built |
| light 6 | 2 | tower built, saved, loaded, dug away | shadow 50 ± 8 long, same after load, within 0.2 s |
| light 7 | 7 | 8 torches | under 0.4 ms |
| light 8 | 2 | detail changes while flying | at most 10% more changed pixels than unlit |
| plants E1 | 0 | Blender script or our own generator | Blender, unless it misses budgets, 60 s, same seed same mesh, or you like the other better |
| plants E2 | 0 | thousands of separate trees and bushes | 6,000 trees plus bushes: under 1 ms processor, under 200 draws |
| plants E3 | 0 | cost of leaf cards | trees and bushes at most 2.5 ms |
| plants E4 | 3 | where flat cards can start | you see no flatness or swap |
| plants E5 | 0 | how dense grass can be | ground cover at most 3 ms |
| plants E6 | 4 | the new grass path | same on Vulkan and DX12; records at most 9 MB; p99 at most 1 ms worse |
| plants E7 | 3 | mips and leaf light | coverage kept within 5%; you pick |
| plants E8 | 4 | grass to 400, 800 or 1200 units | at most 3 ms and 9 MB; you pick |
| look A, B | 0 | filtering, texel density and colours | you pick from pictures |
| look C to F, task 3 | 1 (night: 7) | colour, haze, mood, night, format | you pick from pictures |
| character size | 0 | height | you accept it |
| collision | 5 | walking against the drawn ground | gap under 0.3 units |
| character shadow | 6 | silhouette cost | under 0.3 ms, else simpler capsule shadows |

**Four trials were started and then stopped, uncommitted, with no results**, when you said no
coding yet. They are in `.claude/worktrees/agent-a5fd2de2aedd1cdd7/data/`:

| branch | folder | holds (unfinished, not checked) | for |
|---|---|---|---|
| `experiment/vertex-light` | `wt/light` | shadow map, occlusion, a timing example | light 1, 4 |
| `experiment/grass-far` | `grass-far/wt` | far-grass scatter and shader | plants E5, E6 |
| `experiment/ps2-look` | `wt/look` | shader and sampler changes, trial textures | look A to F |
| `experiment/blender-foliage` | `wt/blender` | plant scripts for Blender | plants E1 |

The started occlusion code reads more than one sample out, against the rule above: change it
before trusting its numbers.

## What depends on Bevy 0.16

The parts are written for Bevy 0.16. A move to Bevy 0.20 is running now in another session
(branch `feature/bevy-0-20`). Order: land the move, redo the baseline, then run the trials, and
check this list against 0.20.

| part | depends on the engine |
|---|---|
| plants | batching and multi-draw, `MeshTag`, `VisibilityRange` (moved crate by 0.17), a storage buffer in a `Material`, prepass `specialize` |
| light | partial texture writes, shader bindings |
| character | glTF scene events, `AnimationGraph`, skinning, a second camera |
| look | `Tonemapping`, `ColorGrading`, `DistanceFog`, texture samplers |
| all shaders | they hard-code `@group(2)` for materials; whether that changed is unverified |

Independent of it: the height sweep, occlusion, placement, collision, models, textures.

## Words

| word | means |
|---|---|
| mip | a smaller copy of a texture, used far off |
| sweep | one pass over the shadow table, each cell taking its answer from the one before |
| facet | a flat face of a low-poly shape |
| draw | one order to the graphics card to draw something |
| p99 | the time 99 frames in 100 stay under: how bad the stutters are |
| record | the few bytes that describe one grass tuft |
