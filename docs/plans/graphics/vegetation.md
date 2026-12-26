---
status: proposed
updated: 2026-12-26
---

# Graphics plan: vegetation

Trees, bushes, grass, ferns, flowers and mushrooms. No code yet. Research:
[grass](../../research/grass.md), [trees and bushes](../../research/trees-and-bushes.md),
[look](../../research/ps2-look.md), [baseline](../../research/graphics-baseline.md),
[objects](../../research/objects-drawing.md), [light](../../research/vertex-lighting.md).
Every number here is **estimated** unless it says otherwise.

## Aim

A lush world in a PS2-era look: the trees of picture 2 (chunky leaf clumps with gaps, thin trunks
and branches seen through them, crowns low to the ground), the foliage of picture 3 (long separate
blades in clumps, layered canopy cards), the ferns and giant mushrooms of picture 6. A unit is
about 0.5 m. Nearest filtering, no MSAA, hard alpha, no blending. Target: GTX 1060, 1080p.

## Species

| kind | where | shape | variants | wave |
|---|---|---|---|---|
| Conifer | slopes, high ground, tundra | whorls of drooping bough cards, tapered trunk | 12 | 1 |
| Birch | scattered in forest | thin pale trunk, airy clumps | 12 | 1 |
| Broadleaf | valleys, meadows | forking limbs, 3 to 6 clumps | 12 | 1 |
| Bush | forest edges, under broadleaf | 12 to 40 cards round a centre | 12 | 1 |
| Jungle broadleaf (new) | lush land | tall bare trunk, roots, layered flat crowns | 12 | 2 |
| Acacia, snag, cactus | as today | as today, with textures | 12 | 3 |
| Giant mushroom (new) | groves in lush, wet forest | opaque low-poly stem and cap, 4 to 30 units | 12 | 2 |
| Grass: short, tall, dry | grass ground | textured cards; tall clumps 1.5 to 2 units, in patches | atlas layers | 1 |
| Flowers | meadows, plains | one card: white, violet, orange, yellow | atlas layers | 1 |
| Fern, curled shoot | under lush and conifer forest | 5 or 6 bent cards, about 24 triangles | 4 meshes | 2 |
| Small mushrooms | forest floor; glowing in caves | opaque mesh; the glow stays | 3 meshes | 2 |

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
- **Alternative: a Rust generator** (space colonisation for crowns, rules for conifers and ferns):
  no files or tools, testable, but more of our code. Experiment E1 decides.

## Drawing

**Trees and bushes.** Near: one entity a tree on a shared variant mesh, so Bevy instances and
multi-draws them. Far: merged impostor cards as today, moved in from about 1 km to 180 units.
This departs from [objects](../../research/objects-drawing.md) (keep merged), rightly: at 2,000
triangles a tree, merged copies are about 600 MB in closed forest.

**Ground cover.** Per LOD node on levels 0 to 2: 12 bytes a tuft in one storage buffer, pulled by
shared template meshes of 256 x 2^n tufts, through an ordinary `Material`. No compute pass.
Records are sorted by hash, so a prefix thins evenly. Tufts shrink to nothing, never dither.

| word | bits of the 12-byte record |
|---|---|
| 0 | x in the node 12, z 12, yaw 4, height 4 |
| 1 | y in the node 16, texture layer 5 (32 layers), tint 4, dryness 4, spare 3 |
| 2 | ground `N·L` 4 (the sun is fixed), sky 4, AO 4, spare 20 |

A moving sun would need `N·L` rebuilt.

**Light**, the terrain's model, per vertex: sun = N.L x shadow-height map x sky gate, ambient =
sky gate x occlusion, plus torches; then haze. No shadow cascades, so no alpha-tested shadow pass.
- Trees: each vertex compares its height with the map, so a tall tree can be lit at the top only.
- Grass: the whole tuft takes its root's light and the ground's `N·L`, so no card side goes dark.
  The record holds `N·L`, sky and occlusion; the sun's shadow is read from the map, so edits to
  the map need no rebuild. Torches light a tuft as flat ground.
- Cards: baked normal, map read at the card's top and bottom. No torch.
- Tree shadows on the ground are the lighting plan's canopy texture; this plan only feeds it.

## LOD table

| what | distance (units) | drawn as | triangles each | closed forest or meadow, in view |
|---|---|---|---|---|
| Tree L0 | 0 to 55 | instance | 2,000 (conifer 1,800, jungle 3,000) | 60 trees, 120 k |
| Tree L1 | 55 to 180 | instance | 500 | 575 trees, 290 k |
| Tree card | 180 to 3400 | merged | 2 | as far as the forest goes |
| Bush, fern-like bush | 0 to 55 / 55 to 150 / 250 end | instance / instance / card | 300 / 100 / 2 | 40 k |
| Giant mushroom | as trees | instance, card | 600 / 150 / 2 | few |
| Grass R0 | 0 to 40 | two crossed quads | 4 | 3.8 k tufts at 3 a unit², 15 k |
| Grass R1 | 40 to 100 | one turned quad | 2 | 7.9 k at 1.2, 16 k |
| Grass R2 | 100 to 220 (node level 1) | wider quad | 2 | 9 k at 0.3, 18 k |
| Grass R3 | 220 to 400 (level 2) | clump card, 3.5 wide | 2 | 5.3 k at 0.06, 11 k |
| Grass beyond | 400 on | terrain colour, matched | 0 | 0 |
| Fern | 0 to 100 | bent cards | 24 | 0.1 a unit², 20 k |
| Flowers / small mushrooms | 0 to 100 / 0 to 75 | card / mesh | 2 / 40 | under 10 k |

Switches: dither bands 50 to 60 and 170 to 190, by distance to the root, complementary on the two
sides. Card meshes hold every tree of their node and hide the near ones in the shader. If cards look
flat at 180: push to 300, or add merged crossed quads (6 to 8 triangles) from 180 to 400.

**Textures** (RGBA8, mips that keep alpha coverage, built at load): leaf and bark array, 128 px,
about 32 layers, 3 MB; ground cover array, 64 px, about 32 layers, 1 MB.

| memory | size |
|---|---|
| tree, bush, mushroom meshes: 108 variants, two levels, about 80 KB | 9 MB |
| instances, about 6,000 | 2.5 MB GPU, plus CPU entities |
| cards: 12 x 8 views at 64 px, colour and normal, 4 views a layer (under 256 layers). Today's 7 kinds; all 9 with jungle tree and giant mushroom | 29 MB; 38 MB (13 MB with 4 per kind) |
| grass records (12 bytes a tuft) / templates | 6 to 9 MB / under 1 MB |
| textures | 4 MB |
| **sum** | **about 54 MB, then 64 MB with all 9 kinds** |

The card bake grows to about a second: run it on a worker and cache it in `data/cache/`.

## Placement, culling, streaming, felling, saves

- **Placement** stays pure functions of position, in `atlas-world`. Trees keep cells and jitter.
  Grass runs for levels 0 to 2 on each node's own buffer, so it stands on the ground as drawn and
  follows edits and caves. Ferns and floor mushrooms follow the forest field.
- **Bushes get their own lattice**, pure, in `atlas-world`: today a bush is one of the kinds a
  6-unit tree cell may grow (`forest.rs`), which cannot put them under broadleaves or thick along
  edges. A felled bush then needs its own key in the save, a format addition (or bushes can no
  longer be felled): settle in task 6b.
- **Trees are entities keyed by cell**, not by node, so a swap between levels 0 and 1 moves nothing
  but at most the root's height. Tint, dryness and autumn go in `MeshTag`; lean becomes a tilt.
- **Culling:** the object rule is unchanged ([culling](../../memory/culling.md)). Groups by touched
  chunks stay the unit of decision; a hidden group moves its members to the hidden layer. Trees of
  unbuilt chunks stand as today. `Kind::Tree.reach()`, `TALL`, `WIDE` and `DEEP` must cover the
  largest variant; giant mushrooms need their own bound or must fit these.
- **Ground cover** is hidden with its chunk. A node's slot is freed with the node.
- **Never block the frame:** records are built on the pool; spawns and uploads have a cap a frame.
- **Felling:** unchanged by cell; it despawns the entities and remakes that node's card mesh.
  Giant mushrooms fell the same way; bushes and ferns are walked through.
- **Saves:** apart from felled bushes (above), no new data; variant and kind come from position. A new kind may
  change what grows in a cell; a felled cell stays empty. Giant mushrooms take a cell from a tree.
- **Wind:** sway and flutter in the vertex stage of every pass, none on cards or rings R2 and R3,
  zero in screenshot runs. Keep the near-camera canopy dither.

## Left out

Water, sky, weather and animals. GPU compute culling, mesh shaders, own instancing pipeline.
Grass shells, shadow maps, grass that casts shadows, trails in grass, a falling-tree animation,
per-leaf light through. Grass bending round the character is in neither this plan nor the character's.

## Experiments (`experiment/...`, never merged)

GTX 1060, 1920x1080, `--gpu-times`, fixed `--view`s: meadow, meadow to the horizon, down from 40 up,
forest edge, inside forest, a hillside. One game at a time.

| id | what | pass |
|---|---|---|
| E1 | a conifer and a birch, 12 each, Blender script against Rust generator, same textures | Blender wins unless it fails one: budgets met, all regenerate under 60 s, same seed gives same mesh, attributes survive glb, or the user prefers the other's pictures |
| E2 | 1,000 to 12,000 instances of 72 stand-ins with ranges, against merged; bushes counted on top of trees | at 6,000 trees plus their bushes (about 3,000): under 1 ms CPU added, under 200 draws, ranges work with our prepass |
| E3 | a grove, 100 to 300 cards a tree, trimmed or not | trees and bushes at most 2.5 ms GPU in the worst view |
| E4 | cards from 180, 300, 500 while flying | the user sees no flatness or swap at the chosen distance |
| E5 | today's path with textured tufts at 1, 2, 3, 7 times density | ground cover at most 3 ms; picks the preset |
| E6 | storage-buffer path, levels 0 to 2, Vulkan and DX12 | same picture on both; records at most 9 MB; level-0 build adds at most 2.5 ms on the pool; flight p99 at most 1 ms worse |
| E7 | mips nearest or linear between, coverage kept, card against crown normals | coverage within 5% of mip 0; the user picks from pictures |
| E8 | grass ending at 400, 800, 1200 units (node levels 3 and 4, wider clumps) | ground cover at most 3 ms, records at most 9 MB; the user picks the farthest worth having |

## Order of work

Needs from other parts: the lit vertex model and the shadow-height map (until then, sun = 1), and
the haze.

| # | task | check |
|---|---|---|
| 1 | E1, E2, E3, E5 | the numbers and pictures, shown to the user |
| 2 | Leaf, bark, ground pictures and the two texture arrays with kept coverage | `cargo test -p atlas` on coverage; a sheet screenshot |
| 3 | Plant maker for conifer, birch, broadleaf, bush, two levels | a run prints triangles and bounds within budget |
| 4 | Load and repack the models; bounds tests against `TALL`, `WIDE`, `reach` | `cargo test --workspace` |
| 5 | The plant material: cut-out, light, wind, level dither, in every pass | E7 views; a still picture repeats bit for bit |
| 6 | Trees and bushes as entities with groups, culling, felling | `cargo test -p atlas`; `image_diff` against culling off; fell and reload |
| 6b | Bush lattice, its culling and felling | `cargo test -p atlas-world`: pure, the same from any node; forest-edge `--view` |
| 7 | Cards from the new models, cached; switch at the E4 distance | flight pictures; `fps_bench.py` |
| 8 | Ground-cover records and slots, level 0 | E6 views; build time printed |
| 9 | Rings to 400, shrink thinning, tall grass, flowers, presets low, default, high; then E8 | `--gpu-times` within 3 ms; screenshots |
| 10 | Ferns and small mushrooms | screenshots; budget holds |
| 11 | Jungle tree and giant mushrooms in `forest.rs` | `cargo test -p atlas-world`; lush `--view` |
| 12 | Acacia, snag, cactus moved over; old shapes removed | no old mesh code left; tests pass |
| 13 | `docs/memory/foliage.md`, design note, `check_docs.py` | the script passes |

## Budget (estimated)

| part | GPU ms, GTX 1060, worst view | build or CPU |
|---|---|---|
| grass, ferns, flowers, small mushrooms | 0.5 to 1.5 at the table's density, of 3 | about 2 ms a level-0 node on the pool |
| trees, bushes, giant mushrooms | 1 to 2.5, of 2.5 | under 1 ms a frame for 6,000 entities |

Ground cover has room: the default preset raises R0 and R1 towards twice the table's density if E5
allows. Trees may not fit; in this order: trim cards, L0 to 40 units, L1 to 300 triangles.

## Risks

- **Overdraw** of cut-out leaves in prepass and main pass is the likely cost, not triangles.
- **Entity cost** on the CPU is unmeasured; if E2 fails, merged meshes with lower-poly trees beyond 55.
- **Shimmer** without MSAA, worst on thin grass and far crowns.
- The alpha-mask phase may not batch as read; `VisibilityRange` may clash with our prepass.
- Coarse ground differs from fine, so grass and trees may shift at a level swap.
- A fern or grass record on level 1 or 2 may stand in a dug hole or under a roof until rebuilt.
- Generated models may look worse than hand-made ones; the look is judged on pictures, not budgets.

## Questions for the user

1. Trees are 9 to 13 units now (4.5 to 6.5 m). Picture 2 reads taller: make them 1.5 times as tall?
2. Tall grass to the waist (about 2 units), which hides things, or only to the knee?
3. Giant mushrooms: how big at most, and in their own groves or all through lush forest?
4. 12 variants for cactus, snag and acacia too, as asked, or fewer? [12]
5. Far trees: 12 distinct card shapes (38 MB) or 4 a kind (13 MB, a tree may change shape at 180)?
6. Keep autumn and dry tints on the new leaves?
