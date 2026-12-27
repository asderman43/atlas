---
status: current
updated: 2026-12-27
---

# Graphics plan: trees and bushes

Part of the [graphics plan](../graphics.md). **Built** on `feature/graphics-art`, not as planned everywhere: cards start at about 240
units, not 180; there is no bush lattice; cards are baked at load, not cached; there is no light
value a tree; jungle trees and giant mushrooms are not in the game
([foliage](../../memory/foliage.md) says how it is). Grass, ferns, flowers and ground
mushrooms are future work: nothing about them changes now. Research:
[trees and bushes](../../research/trees-and-bushes.md), [baseline](../../research/graphics-baseline.md),
[objects](../../research/objects-drawing.md), and for later [grass](../../research/grass.md).
Every number here is **estimated** unless it says otherwise.

## Aim

Varied, colourful forests in the manner of *Ocarina of Time 3D*: chunky leaf clumps with gaps, thin
trunks and branches seen through them, crowns low to the ground. **Trees keep today's height**
(9 to 13 units, 4.5 to 6.5 m). Textures follow the game's two anti-aliasing settings; leaves are
cut out, not blended. Target: GTX 1060, 1080p.

## Species

12 shapes for every kind, near and far.

| kind | where | shape | wave |
|---|---|---|---|
| Conifer | slopes, high ground, tundra | whorls of drooping bough cards, tapered trunk | 1 |
| Birch | scattered in forest | thin pale trunk, airy clumps | 1 |
| Broadleaf | valleys, meadows | forking limbs, 3 to 6 clumps | 1 |
| Bush | forest edges, under broadleaf | 12 to 40 cards round a centre | 1 |
| Jungle broadleaf (new) | lush land | tall bare trunk, roots, layered flat crowns | 2 |
| Giant mushroom (new) | groves in lush, wet forest | opaque stem and cap, up to 30 units; grows, falls and is drawn as a tree | 2 |
| Acacia, snag, cactus | as today | as today, with textures | 3 |

A variant is `hash(cell)`; yaw, scale, tint, dryness, autumn and lean stay on top of it.

## Asset pipeline

**Preferred: a headless Blender script.** `blender -b --factory-startup -P tools/plant_maker/make.py`
(Blender 5.3.1 in `C:\Users\toth\Tools`) builds all variants from a seed per variant and writes glb
files to `assets/models/plants/`. Script and glb are both committed, so building and playing need no
Blender. The MCP server is for looking and tuning by hand only; what is kept goes back into the
script. Leaf and bark pictures are our own, in `assets/textures/plants/`, never from the references.

- A model is made from a skeleton and a few clump or bough meshes per kind; both levels of detail
  come from the same skeleton (level 1: a third of the cards, each about 1.7 times as wide).
- Leaf normals point out from the clump and crown; bark keeps its own. Occlusion (inner and low
  leaves darker), sway, flutter, phase and texture layer are written per vertex.
- On load the game takes the primitive only and repacks to 28 bytes a vertex: position 12, normal 4,
  UV 4, colour 4, wind and layer 4; 16-bit indices. One material and one layout for all of them.
- **Alternative: a Rust generator** (space colonisation for crowns, rules for conifers):
  no files or tools, testable, but more of our code. Experiment E1 decides.

## Drawing

The game's own pipelines draw them ([renderer](renderer.md), stage 6). Near: one entity a tree on a
shared variant mesh, so a shape is stored once and drawn with few orders. Each tree's tint, dryness,
autumn and light sit in the renderer's own list. Far: merged flat cards as today, moved in from
about 1 km to 180 units. This departs from [objects](../../research/objects-drawing.md) (keep
merged), rightly: at 2,000 triangles a tree, merged copies are about 600 MB in closed forest.

**Light** ([lighting](lighting.md), "Trees"): one value a tree, from both shadow tests at two thirds
of its height, stored with the tree and in the far cache. It tints the instance or the card. Trees
cast no shadow on the ground or on each other at first. Today's merged trees and cards get this light in
phase 2, before the new trees.

## Detail by distance

| what | distance (units) | drawn as | triangles each | closed forest, in view |
|---|---|---|---|---|
| Tree, full | 0 to 55 | instance | 2,000 (conifer 1,800, jungle 3,000) | 60 trees, 120 k |
| Tree, middle | 55 to 180 | instance | 500 | 575 trees, 290 k |
| Tree card | 180 to the end of the view | merged | 2 | as far as the forest goes |
| Bush | 0 to 55 / 55 to 150 / to 250 | instance / instance / card | 300 / 100 / 2 | 40 k |
| Giant mushroom | as trees | instance, card | 600 / 150 / 2 | few |
| Acacia | as trees | instance, card | 2,000 / 500 / 2 | savanna only |
| Snag, cactus | as trees | instance, card | 600 or less / 150 / 2 | few |

Outlines, colours and the 12 variants: [plants](art-plants.md). Switches: dither bands 50 to 60 and 170 to 190, by distance to the root, complementary on the two
sides. Card meshes hold every tree of their node and hide the near ones in the shader. If cards look
flat at 180: push to 300, or add merged crossed quads (6 to 8 triangles) from 180 to 400.

**Textures** (mips that keep leaf coverage, built at load): leaf and bark stack, 128 px, about 32
layers, 3 MB.

| memory | size |
|---|---|
| tree, bush, mushroom meshes: 108 shapes (9 kinds), two levels, about 80 KB | 9 MB |
| instances, about 6,000 | 2.5 MB GPU, plus CPU entities |
| cards: 12 x 8 views at 64 px, colour and normal, 4 views a layer (under 256 layers), all 9 kinds | 38 MB (29 MB for today's 7) |
| textures | 3 MB |
| **sum** | **about 53 MB** |

The card bake grows to about a second: run it on a worker and cache it in `data/cache/`.

## Placement, culling, streaming, felling, saves

- **Placement** stays pure functions of position, in `atlas-world`. Trees keep cells and jitter.
- **Bushes get their own lattice**, pure, in `atlas-world`: today a bush is one of the kinds a
  6-unit tree cell may grow (`forest.rs`), which cannot put them under broadleaves or thick along
  edges. A felled bush then needs its own key in the save, a format addition (or bushes can no
  longer be felled): settle in task 5b.
- **Trees are entities keyed by cell**, not by node, so a swap between levels 0 and 1 moves nothing
  but at most the root's height. Lean becomes a tilt.
- **Culling:** the object rule is unchanged ([culling](../../memory/culling.md)). Groups by touched
  chunks stay the unit of decision; a hidden group moves its members to the hidden layer. Trees of
  unbuilt chunks stand as today. `Kind::Tree.reach()`, `TALL`, `WIDE` and `DEEP` must cover the
  largest variant; giant mushrooms need their own bound or must fit these.
- **Never block the frame:** spawns and uploads have a cap a frame.
- **Felling:** unchanged by cell; it despawns the entities and remakes that node's card mesh.
  Giant mushrooms fell the same way; bushes are walked through.
- **Saves:** apart from felled bushes (above), no new data; variant and kind come from position. A new
  kind may change what grows in a cell; a felled cell stays empty. Giant mushrooms take a cell from a tree.
- **Wind:** sway and flutter in the vertex stage of every pass, none on cards, zero in screenshot
  runs. Keep the near-camera canopy dither.

## Left out

Grass, ferns, flowers, ground mushrooms and boulders (future). Water, weather and animals. Shadow maps, a
falling-tree animation, light through single leaves.

## Experiments (`experiment/...`, never merged)

GTX 1060, 1920x1080, `--gpu-times`, fixed `--view`s: meadow, down from 40 up, forest edge, inside
forest, a hillside. One game at a time.

| id | what | pass |
|---|---|---|
| E1 | a conifer and a birch, 12 each, Blender script against Rust generator, same textures | Blender wins unless it fails one: budgets met, all regenerate under 60 s, same seed gives same mesh, attributes survive glb, or you prefer the other's pictures |
| E2 | 1,000 to 12,000 instances of 72 stand-ins, against merged; bushes counted on top of trees | at 6,000 trees plus their bushes (about 3,000): under 1 ms CPU added, under 200 draws |
| E3 | a grove, 100 to 300 cards a tree, trimmed or not, with and without 4x edge smoothing | trees and bushes at most 2.5 ms GPU in the worst view; no sky fringes; the 4x cost written down |
| E4 | cards from 180, 300, 500 while flying | you see no flatness or swap at the chosen distance |
| E5 | mips nearest or linear between, coverage kept, card against crown normals | coverage within 5% of mip 0; you pick from pictures |

## Order of work

Needs from other parts: the tree light value (light task 6, done in phase 2) and the renderer's stages 2 and 6.

| # | task | check |
|---|---|---|
| 1 | E1, E2, E3 | the numbers and pictures, shown to you |
| 2 | Leaf and bark pictures and their texture stack with kept coverage | `cargo test -p atlas` on coverage; a sheet screenshot |
| 3 | Plant maker for conifer, birch, broadleaf, bush, two levels | a run prints triangles and bounds within budget |
| 4 | Load and repack the models; bounds tests against `TALL`, `WIDE`, `reach` | `cargo test --workspace` |
| 5 | Trees and bushes as entities with groups, culling, felling (renderer stage 6) | `cargo test -p atlas`; `image_diff` against culling off; fell and reload |
| 5b | Bush lattice, its culling and felling | `cargo test -p atlas-world`: pure, the same from any node; forest-edge `--view` |
| 6 | The leaf look: cut-out, light, wind, level dither, in every pass | E5 views; a still picture repeats bit for bit |
| 7 | Cards from the new models, cached; switch at the E4 distance | flight pictures; `fps_bench.py` |
| 8 | Jungle tree and giant mushrooms in `forest.rs` | `cargo test -p atlas-world`; lush `--view` |
| 9 | Acacia, snag, cactus moved over; old shapes removed | no old mesh code left; tests pass |
| 10 | `docs/memory/foliage.md`, design note, `check_docs.py` | the script passes |

## Budget and risks (estimated)

Trees, bushes and giant mushrooms: 1 to 2.5 ms of GPU, under 1 ms a frame of processor for 6,000
entities. If they do not fit: trim cards, full detail to 40 units, middle trees to 300 triangles.

- **Overdraw** of cut-out leaves in the depth and solid passes is the likely cost, not triangles.
- **Entity cost** on the CPU is unmeasured; if E2 fails, merged meshes with lower-poly trees beyond 55.
- **Shimmer** with edge smoothing off, worst on far crowns.
- Coarse ground differs from fine, so trees may shift at a level swap.
- Generated models may look worse than hand-made ones; the look is judged on pictures, not budgets.

Open questions are in the [graphics plan](../graphics.md#questions-for-you). Autumn and dry tints
stay on the new leaves.
