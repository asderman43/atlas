---
status: current
updated: 2026-12-26
---

# Instanced trees and bushes in a PS2-era look

How to draw higher-poly trees (trunk and branches as geometry, leaves as alpha cut-out
cards, no anti-aliasing, unfiltered textures), 12 variants per species, plus bushes, with
forests to 3400 units ([`lod::VIEW`](../../crates/world/src/lod.rs)). Today's trees are in
[foliage](../memory/foliage.md). What Bevy 0.16 multi-draws is in
[objects-drawing](objects-drawing.md) and is not repeated here. The game was not run.

## Answer

- **Instance the near trees, keep the far ones merged.** To about 180 units: one entity a tree
  on a shared variant mesh, two levels of detail. Beyond: today's merged impostor cards,
  moved in from about 1400 units. (Distances *estimated*.)
- **One leaf-and-bark atlas, one material, one vertex layout, one index format**, so all
  variants can share a multi-draw.
- **Make the variants with a generator in Rust** (space colonisation for crowns, a few rules
  for conifers), with headless Blender as the other candidate in an experiment.
- Budgets: about 2000 triangles near, 500 middle, 2 far.

## Why instancing now

[objects-drawing](objects-drawing.md) said keep merged meshes: an instance cost more than a
low-poly tree. Higher-poly trees turn that round.

| | today's shapes | proposed |
|---|---|---|
| mesh of a full broadleaf | 1.2 KB (*estimated*, objects-drawing) | about 60 KB (*estimated*: 1900 vertices of 24 B, 6000 16-bit indices) |
| copy of it per tree, merged | cheap | every near tree stored again |
| full detail to 360 units (levels 0–1), closed forest of about 10,000 trees | — | about 600 MB merged (*estimated*) |

Closed forest is taken as a tree to 40 square units (*estimated* from `forest.rs`: a
candidate to a 6-unit cell, kept at most 0.9 of the time). That is the worst case.

| way | cost | verdict |
|---|---|---|
| merged, as today | memory above; detail only by node level | no for near trees |
| **entity per near tree, merged cards beyond** | about 3,100 trees within 200 units, 6,000 entities with two levels (*estimated*) | **recommended** |
| entity per tree everywhere | hundreds of thousands of entities | no |
| own instancing shader | culling, hiding, shadows and prepass are ours ([objects-drawing](objects-drawing.md)) | only if entities prove too slow |

### What Bevy 0.16.1 gives

Read in the source in the cargo registry.

- **Draws.** The opaque batch set key is pipeline, draw function, material bind group, vertex
  slab, index slab (and lightmap slab); the bin key is the mesh
  ([core_3d](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_core_pipeline/src/core_3d/mod.rs)).
  So entities of one mesh are instances of one indirect command, and variant meshes that share
  the key are commands of one multi-draw, where GPU preprocessing is supported (Vulkan:
  objects-drawing). A second material, vertex layout or index width splits it. I read the
  opaque and prepass keys, not the alpha-mask phase's: capture to confirm.
- **Per-instance data.** [`MeshTag`](https://docs.rs/bevy/0.16.1/bevy/render/mesh/struct.MeshTag.html)
  is one `u32`, in the mesh's per-instance uniform
  ([mesh.rs](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_pbr/src/render/mesh.rs)),
  read in WGSL by `mesh_functions::get_tag`. It does not split a batch. Use: tint, dryness,
  autumn, 8 bits each, 8 spare. Yaw, scale and lean go in the `Transform`; lean is a shear
  today and becomes a tilt (at most about 3.4 degrees, from `forest.rs`'s 0.06).
- **Detail by distance.** [`VisibilityRange`](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_render/src/view/visibility/range.rs):
  a near and a far margin on each entity, measured from the camera to the entity's origin,
  with a dithered crossfade in Bevy's own shaders. Directional-light shadow views use the
  camera's ranges ([light](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_pbr/src/light/mod.rs)),
  so shadows use the same level. `trees.wgsl` has its own vertex stage, so it must do the
  dither itself.
- **Culling.** Each entity is frustum-culled (on the GPU for drawing where supported; the CPU
  visibility check still walks all of them: objects-drawing). `check_visibility_ranges` also
  visits every ranged entity every frame, in parallel (same `range.rs`).
- **Memory per instance.** `MeshInputUniform` is 96 B (*estimated* from its fields); with the
  output uniform, box and indirect data about 0.4 KB (*estimated*). 6,000 entities: about
  2.5 MB (*estimated*).

| near field, to 180 units, closed forest | merged | instanced |
|---|---|---|
| vertex and index memory | about 55 MB (*estimated*) | about 6 MB for 72 variants, plus about 2.5 MB instances (*estimated*) |
| draw calls a pass | one multi-draw, a command per group | one multi-draw, a command per variant and level (about 150) (*estimated*) |
| CPU a frame | a few hundred entities | about 6,000 entities (cost **not found**) |
| felling one tree | remesh its group | despawn its entities, remake the card mesh |

On DX12 each distinct mesh is a draw call (objects-drawing): about 150, still few.

### How it joins what is there

- **Entities keyed by tree cell**, not by node. Levels 0 and 1 use the same cells
  (`thinning` is 1 up to level 2), so a level swap moves nothing but perhaps the root's height.
- **Card meshes hold every tree of their node.** `cards.wgsl` hides, by dither, those nearer
  than the switch distance; the instanced middle level fades out on the complementary pattern
  over the same band. Do both dithers in our shaders from the distance to the root, so the
  patterns match. Spawn entities some way beyond the band, or there is a hole.
- **Node crossfade** (start time in `MeshTag`) stays for card meshes. Instances need none.
- **Line culling** (`culling.md`, "Objects"): an instance's chunks come from its variant's box
  (`Object::boxed`), found once; hidden ones go to `HIDDEN_LAYER` as groups do.
- `Kind::Tree.reach()`, `TALL` and `WIDE` must cover the largest variant (foliage.md).

## The LOD chain

Height on screen of a 9-unit tree at 1080p and the default 45 degrees: about 11,700 / distance
pixels (*estimated*).

| level | distance (units) | pixels | broadleaf | conifer | birch | jungle tree | bush, fern | drawn as |
|---|---|---|---|---|---|---|---|---|
| 0 full | 0–55 | over 210 | 2000–2500 | 1500–2000 | 1500 | 3000 | 200–500 | instances |
| 1 reduced | 55–180 | 210–65 | 500–700 | 400–600 | 400 | 700 | 60–150 | instances |
| 2 crossed quads (only if cards look flat) | 180–400 | 65–29 | 6–8 | 6 | 6 | 8 | — | merged |
| 3 card | 180 or 400 to 3400 | under 65 | 2 | 2 | 2 | 2 | 2, or gone past 250 | merged |

All triangle figures in this table are *estimated* budgets.

Totals in closed forest, all round the eye: about 240 trees in level 0 (0.5 M triangles) and
2,300 in level 1 (1.2 M); about a quarter of each is in view (*estimated*). Today a wide view
has 1.0–1.5 M tree triangles (*measured here*, foliage design 2026-12-05,
[far-trees](../design/far-trees.md)). `lod.rs` notes that 9 M triangles in view was more than
the laptop GPU drew at 120 fps; that laptop was an RTX 3050
([frame-pacing](frame-pacing.md)), not a GTX 1060. If level 1 is too dear, give it 300.

What games of the time did:

| source | figure (all *reported*) |
|---|---|
| Halo PC editing kit guide ([HEK](https://nikon.bungie.org/misc/hek_tutorial/references/general/general_model_info.html)) | multiplayer scenery: about 500 polygons built, about 1000 triangles drawn at the top level; 2-sided foliage doubles its faces; watch leaf overdraw |
| A community Halo CE scenery tag, not a stock tree ([halomaps](https://halomaps.org/hce/detail.cfm?fid=5834)) | 2194 / 1962 / 1737 / 1355 / 698 faces over five levels |
| SpeedTreeRT and NatFX review, 2003 ([Game Developer](https://www.gamedeveloper.com/programming/product-review-speedtree-rt-natfx-realnat)) | reduced trees in the hundreds of triangles (one pine 380); billboards 1–4; level changes sometimes "too noticeable" |
| Kojima on MGS3 ([interview](https://www.gamedeveloper.com/game-platforms/go3-kojima-talks-i-metal-gear-i-history-future)) | the PS2 struggled with so many trees; the game went from 60 to 30 fps |

So 500 near would be faithful to the time; 2000 is the user's "higher poly" and nearer 2004 PC.

**Cards from 180 units, not 1400.** [far-trees](../design/far-trees.md) kept meshes to level 3
because a card's flatness shows in motion. With instancing, meshes can't go far in numbers,
so this must be tried. Today's middle shapes are about 14 triangles a tree (9 k for 666,
*measured here*, far-trees); keeping them as a merged level 2 is the other fallback.
Crossed quads overdraw more than a card and show as crosses from above (*estimated*).

**Shadows.** Today trees cast shadows to level 1 and cards cast none. With instances to 180,
tree shadows would end there; the shadow cascades reach 450 (`src/loading.rs`). Either cards
cast in the near cascades, or the far shadow comes from baked lighting.

## Crossfades

- Screen-door dither between levels, as today; no blending and no sorting. GPU Gems 2 uses the
  same for foliage ([ch. 1](https://developer.nvidia.com/gpugems/gpugems2/part-i-geometric-complexity/chapter-1-toward-photorealism-virtual-botany)).
- Margins: 50–60 and 170–190 units (*estimated*). By distance, not by timer, so it holds still
  when the camera does; a margin where one stops shows the dither. Try narrow margins, or a
  timed fade, if that shows.
- SpeedTree-era practice offsets the two levels' alpha curves so the tree doesn't thin in the
  middle ([GPU Gems 3 ch. 4](https://developer.nvidia.com/gpugems/gpugems3/part-i-geometry/chapter-4-next-generation-speedtree-rendering)).
  Complementary dither patterns do that exactly.

## How the leaves are built

- **The period recipe:** trunk and main branches as meshes, clumps of leaves as textured quads
  on the small branches; farther off, fewer and larger leaf quads with a bigger-leaf texture,
  then billboards ([GPU Gems 2 ch. 1](https://developer.nvidia.com/gpugems/gpugems2/part-i-geometric-complexity/chapter-1-toward-photorealism-virtual-botany)).
  Level 1 is that: a third of the cards, each about 1.7 times as wide (*estimated*).
- **Near level:** 150–300 cards a broadleaf (*estimated*), each a cluster of 5–15 leaves, one
  quad, drawn from both sides (`cull_mode: None`, as now). Conifers: drooping bough cards in
  whorls round a tapered trunk. Ferns: 5–8 bent fronds of 3–4 quads. Bushes: 12–40 cards
  round a centre, no trunk.
- **Gothic 2** textures were DXT1a (1-bit alpha) or DXT3; Gothic 1 alpha-tested, Gothic 2
  alpha-blended ([ThielHater in GD3D11 issue 6](https://github.com/kirides/GD3D11/issues/6),
  *reported*). Cut-out (1 bit) is what is asked for and needs no sorting.
- **Halo CE and MGS3:** how their leaves are built was **not found** beyond the guide above.

### Atlas and alpha

- One atlas, say 1024 × 1024 *estimated*: leaf clusters of 128 px (some 64), bark strips. Bark
  that repeats up a trunk can't wrap inside an atlas: cut the trunk's UVs into segments.
  An array texture with a layer per picture avoids both this and bleeding, and stays one
  material; prefer it.
- **Filtering:** nearest magnification and minification, no MSAA (the camera already has
  `Msaa::Off`), so no alpha-to-coverage. Keep mips, or cut-out leaves sparkle; compare
  nearest and linear between mips.
- **Coverage in mips:** plain mips lose alpha-test coverage and trees thin with distance. Find
  per mip the threshold that keeps mip 0's share of passing texels, and scale alpha to it
  ([Castaño](https://www.ludicon.com/castano/blog/articles/computing-alpha-mipmaps/)). Do it
  per leaf picture. `render/foliage/impostors.rs` already does this for cards, and dilates
  colour into clear texels; use the same code.
- **Build the mips in Rust at load** and set the sampler there. Don't rely on the glTF's images.
- **Overdraw** is the likely cost, more than triangles (the HEK guide warns of it). The depth
  prepass runs our fragment for the cut-out already. Trim cards to the leaves' outline with a
  few more vertices where much of a card is clear.

## Leaf normals and light

- Give leaf vertices normals **pointing out from the crown's centre** (or a clump's), perhaps
  blended with the card's own, so a crown shades as one soft mass instead of flat planes. Trunk
  and branches keep their own. Artists do this by transferring from a proxy sphere
  ([forum threads](https://forums.unrealengine.com/t/spherical-normals-for-trees-blender/98732),
  seen only as search summaries).
- Don't flip the normal on the back face. Store the normal (today's trees have none; the shader
  takes flat ones from derivatives).
- Darken inner and low leaves in the vertex colour (baked occlusion).
- Light through leaves, if wanted: Crysis adds a wrapped back-side diffuse
  (`-N·L * 0.6 + 0.4`) and a view term, with hemisphere ambient
  ([GPU Gems 3 ch. 16](https://developer.nvidia.com/gpugems/gpugems3/part-iii-rendering/chapter-16-vegetation-procedural-animation-and-shading-crysis)).
  Newer than the look; one cheap constant of it is enough.
- Per vertex or per pixel lighting is the vertex-lighting question, not settled here.

## Wind

- Keep today's scheme: a sway weight per vertex, applied in the vertex stage of every pass so
  shadows and depth match, and zero in screenshot runs. With instances the weight is in the
  asset and the phase comes from the instance's position.
- Add a small leaf flutter if wanted: Crysis bends the whole plant by height, keeping its
  length, then moves leaf edges and leaves with four smoothed triangle waves, with stiffness
  and phase painted in vertex colour (same ch. 16). Here: one wave, phase and stiffness in a
  second `Unorm8x4`.
- Cards don't sway; at 180 units the sway is small. Fade it to nothing before the band.

## Making 12 variants a species

| way | costs | gives |
|---|---|---|
| **Rust generator** | a few hundred lines (*estimated*); leaf art still needed | no asset files or tools, seeded, testable, boxes and card bake straight from it |
| Blender + [Sapling](https://github.com/blender/blender-addons/blob/main/add_curve_sapling/__init__.py) | install Blender (none in its default Windows folder, *measured here*); a script; cleanup of normals and cards | Weber–Penn trees with a seed; operator `curve.tree_add`; GPL-2.0-or-later |
| Blender geometry nodes | building the node trees, by hand or by script; hardest to review | full control |
| [tree-gen](https://github.com/friggog/tree-gen) | GPL-3.0 add-on; supported Blender versions not stated | another generator; says models may be used freely except sale as assets |
| modelled by hand (or through a Blender MCP) | most time for 60–80 trees; not repeatable | best single trees |

- **Space colonisation** ([Runions, Lane, Prusinkiewicz 2007](https://www.algorithmicbotany.org/papers/colonization.egwnp2007.html),
  abstract read; the PDF could not be read here): fill a crown shape with attraction points;
  each pulls the nearest branch tip within an influence radius; tips step toward the average;
  a reached point is removed; thicken by the pipe model. Steps as told by
  [a student report](https://tcyla.github.io/internship-report-2023/Report/1/tg_spacecolonization.html).
  The crown's shape sets the species, the seed the variant. Good for broadleaf, birch, jungle
  and bushes.
- **L-systems or plain rules** suit conifers (a trunk with whorls of boughs shortening upward)
  and ferns (fronds round a point).
- **From parts:** make 4–6 bough or clump meshes a species and put each variant together from
  them on its own skeleton. Card count and levels of detail then follow from the parts.
- 12 variants by `hash(cell)`, with today's yaw, scale, tint and lean on top.

### If Blender

- Run `blender -b --factory-startup -P make_trees.py -- <args>`, one seed per variant.
- Export glb with `export_apply=True`, `export_vertex_color='ACTIVE'`, `export_normals=True`,
  materials off or placeholder
  ([exporter source](https://github.com/KhronosGroup/glTF-Blender-IO/blob/main/addons/io_scene_gltf2/__init__.py),
  main branch; check the names against the installed version).
- In Bevy, load the mesh primitive only and give it atlas's material. The loader reads
  `COLOR_0` as `ATTRIBUTE_COLOR` in `f32`
  ([loader](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_gltf/src/loader/mod.rs),
  [conversion](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_gltf/src/vertex_attributes.rs)):
  repack to `Unorm8x4`. Its samplers come from the file, with defaults where the file says
  nothing ([texture.rs](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_gltf/src/loader/gltf_ext/texture.rs)).

### Cards for 12 variants

Today: 7 kinds × 8 views of 64 px, baked in about 40 ms (*measured here*, far-trees). Six
kinds × 12 variants × 8 views is 576 tiles: over the usual 256 array layers, so put 2 × 2
tiles in a 128 px layer (144 layers). About 25 MB for albedo and normal with mips, and several
times the bake work (*estimated*). Fewer card variants would save memory but a tree would
change shape at 180 units. The bake must learn to sample the leaf textures. It supersamples
4 × 4 today; try without, for the look asked for.

## Species

| species | where (from `forest.rs`) | crown | share of work |
|---|---|---|---|
| Conifer (spruce, pine) | slopes, high ground, tundra | whorls of bough cards, a dense cone | first |
| Birch | scattered in forest | thin pale trunk, airy hanging clusters | first |
| Broadleaf (oak-like) | valleys, meadows | wide trunk, forking limbs, 3–6 clumps | first |
| Jungle broadleaf (new kind) | `lush` biome, today only denser forest | tall bare trunk, buttress roots, layered flat crowns, hanging cards | second |
| Bush | forest edges | cards round a centre | first |
| Fern | under lush and conifer forest | bent fronds; goes with grass (level 0, merged), not the trees | second |

Snag, cactus and acacia stay, with fewer variants at first. Twelve of each is cheap in memory
if the generator makes them.

## Experiments (`experiment/...`, never merged)

1. **Entities.** 1,000, 3,000, 6,000, 12,000 instances of 72 stand-in meshes with ranges, on
   the GTX 1060: CPU and GPU frame time, draw calls in a capture; against merged.
2. **Overdraw.** A grove of level-0 trees with alpha-test cards: GPU time with 100, 200, 300
   cards a tree, trimmed and untrimmed.
3. **Card distance.** Cards from 180, 300, 500 while flying and strafing, against meshes; then
   crossed quads where it fails. The user judges.
4. **Filtering.** Nearest with mips (nearest and linear between them), with and without kept
   coverage: stills and a slow flight.
5. **Generator.** One broadleaf and one bush from a Rust space colonisation and from headless
   Blender, same budgets and textures: pictures, lines of code, time to make 12.
6. **Normals.** Card normals against crown-sphere normals, under a low sun.

## Not found

- How MGS3 or Halo CE build their foliage; stock Halo CE tree counts; any Gothic 2 tree
  triangle count; PS2 SpeedTree budgets.
- A CPU cost per entity in Bevy 0.16, and any measure of these budgets on a GTX 1060.
- The Blender manual, extensions site and API pages refused the fetch (403), as did
  SpeedTree's docs; nothing above rests on them.
- Not checked: that the alpha-mask phase batches as the opaque one; that `VisibilityRange`
  behaves with atlas's custom prepass.

## Sources

Linked where used. Bevy 0.16.1 was read from the local cargo registry, atlas from this branch.
