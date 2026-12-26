---
status: current
updated: 2026-12-26
---

# Grass, ferns, flowers, mushrooms: as much and as far as possible

**Question:** how to draw as much ground cover as far as possible in atlas (Bevy 0.16, wgpu, Vulkan
and DX12, GTX 1060 6 GB at 1080p and weaker machines), in a PS2-era look: cut-out cards, light per
vertex, no anti-aliasing, unsmoothed textures.

## Answer

- **Keep grass per LOD node on the CPU, but store 12 bytes a tuft and pull vertices from a storage
  buffer** through an ordinary Bevy `Material`. Bevy still culls, batches and runs the prepass. No
  compute pass, no custom render phase.
- **Four rings to 400 units** (levels 0, 1, 2 carry them); fewer and wider cards with distance; past
  that, the terrain texture's colour. Thin by shrinking tufts, not by screen dither.
- **Pixels are the limit, not triangles or memory** (all *estimated*): about 26 k tufts and 60 k
  triangles in view, under 6 MB of records, 0.5 to 1.5 ms on a GTX 1060.

Nothing here was run. The experiment at the end settles it.

## Where atlas is

From the code (`crates/world/src/foliage/grass.rs`, `src/render/foliage/trees.rs`,
`assets/shaders/foliage/trees.wgsl`, [foliage](../memory/foliage.md)):

- One jittered tuft per 1.25-unit cell, thinned by patch noise and slope: about 0.4 a square unit
  (*estimated*: 1/1.25² × a mean patch of 0.65). Three single-triangle blades, vertex colour, no texture.
- Merged into one mesh per level-0 node. 16 B a vertex, so about 160 B a tuft with indices
  (*estimated* from the layout).
- Faded from 50 to 75 units by a 4×4 dither in the fragment shader. A faded tuft is still
  transformed and rasterised, then discarded pixel by pixel.
- Building grass took 0.3 ms per level-0 node on the pool (*measured here*, [chunk-speed](chunk-speed.md)).
- Level 0 reaches at least about 120 units (`SPLIT` 1.0 and 60-unit nodes;
  [frame-pacing](frame-pacing.md)), so grass beyond that has to come from coarser nodes.
- No MSAA (`Msaa::Off`), depth prepass on (`src/loading.rs`). Lighting is off
  ([rendering](../memory/rendering.md)).

[Art direction](../design/art-direction.md) still says 3DS Ocarina of Time; the newer PS2 brief
([checklist](../plans/graphics-checklist.md)) is what this note follows.

## Ways to draw it

| way | what Bevy 0.16 gives | costs | verdict |
|---|---|---|---|
| merged mesh per node (now) | everything built in | about 180 B a textured two-quad tuft (*estimated*); density fixed at build | fine to about 100 units, not to 400 |
| an entity a tuft | automatic instancing | CPU work per entity every frame ([objects-drawing](objects-drawing.md)); 100 k entities | no |
| own instance vertex buffer, as `custom_shader_instancing` | nothing: you write queue and draw | see below | no |
| **node entity + template mesh + storage buffer** | culling, batching, multi-draw, prepass | a material, a buffer allocator | **take** |
| GPU compute cull + indirect draws | only the raw calls | a render graph node, custom phase items for main pass and prepass, height data on the GPU | not now |
| mesh shaders | not looked into | weaker machines lack them | no |

**Own instancing.** The [example](https://github.com/bevyengine/bevy/blob/v0.16.1/examples/shader/custom_shader_instancing.rs)
queues into `Transparent3d` only (no prepass, no shadows), puts `NoFrustumCulling` on the entity and
`NoIndirectDrawing` on the camera, and draws with `draw_indexed`. `NoIndirectDrawing` turns off
indirect mode for the whole view (`bevy_render-0.16.1/src/view/mod.rs`), terrain included.

**Compute and indirect.** `TrackedRenderPass` has `draw_indirect`, `draw_indexed_indirect` and the
multi and count forms (`bevy_render-0.16.1/src/render_phase/draw_state.rs`). Bevy's own GPU culling
and two-phase [occlusion culling](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_render/src/experimental/occlusion_culling/mod.rs)
work per mesh instance, not on instances inside your buffer; occlusion culling is marked experimental
and atlas found it slower ([commands](../guides/commands.md)). On DX12 an indirect draw's first
index is not seen by the shader (wgpu 24; [objects-drawing](objects-drawing.md)), so a compute design
must not rely on it. The pieces exist in the examples `compute_shader_game_of_life`,
`custom_phase_item` and `custom_render_phase`. At 26 k tufts in view there is nothing for the GPU to
save that would pay for this.

**Crates.** The latest `bevy_feronia` (0.10.1) is on Bevy 0.20
([Cargo.toml](https://docs.rs/crate/bevy_feronia/latest/source/Cargo.toml)). An older release may
suit 0.16; not checked. `bevy_procedural_grass` and `warbler_grass` showed no 0.16 support in a
search (pages not opened).

## Recommended design

**Data.** Per node, an array of 12-byte records (8 cannot hold all of this; *estimated* layout):

| field | bits | note |
|---|---|---|
| x, z in the node | 12 + 12 | 1.5 cm at level 0, 6 cm at level 2 |
| yaw, height | 4 + 4 | end of word 0 |
| y in the node | 16 | |
| type (atlas layer) | 5 | 32 layers |
| tint, dryness | 4 + 4 | 3 spare bits end word 1 |
| ground `N·L` | 4 | the sun is fixed |
| sky, ambient occlusion | 4 + 4 | from the terrain's own vertex light; 20 spare bits end word 2 |

**Buffer.** One large storage buffer cut into slots, written with `RenderQueue::write_buffer` and
bound as a raw `Buffer` (`#[storage(0, read_only, buffer)]`,
`bevy_render-0.16.1/src/render_resource/bind_group.rs`). Not a `ShaderStorageBuffer` asset: a changed
asset makes a new GPU buffer (`storage.rs`, `prepare_asset`).

**Template meshes.** A few shared meshes of 256 × 2ⁿ tufts, two quads or one. Each vertex carries its
tuft number and corner as an attribute: `vertex_index` cannot be used, as Bevy draws from a shared
slab with a base vertex (`bevy_pbr-0.16.1/src/render/mesh.rs`, `draw_indexed`). A node entity is the
template it needs, the one material, a `MeshTag` with its slot
([storage_buffer example](https://github.com/bevyengine/bevy/blob/v0.16.1/examples/shader/storage_buffer.rs)
indexes a buffer this way), and its own `Aabb` (the template's is meaningless). The same template and
material batch and multi-draw as other meshes do ([objects-drawing](objects-drawing.md)). `MeshTag`
is one number, so crossfade times go in the slot's header.

**Thinning for free.** Sort a node's records by a hash. Any prefix is then an even sample of the
node, so a far node draws the first N by taking a smaller template, with no upload.

**Placement.** `grass()` as it is, run for levels 0 to 2 against the node's own buffer, so tufts stand
on the ground that is drawn, and edits and caves need nothing new. It stays a pure function of world
position. Seven times the density costs about 2 ms a level-0 node on the pool (*estimated*, linear
from 0.3 ms).

**Light and colour.** Unlit, colour times the root's light byte, then fog. All four corners of a tuft
take the ground's light, so cards seen from either side don't flip dark. The bottom of a tuft should
be the ground's own colour: sample the climate tint map (`render/terrain/climate.rs`) in the vertex
shader rather than keep a second biome table.

**Shadows.** Grass casts none (`NotShadowCaster`); it takes the terrain's.

## Rings

Card size rule: at 1080p and a 45° view, one unit at distance d covers about 1300/d pixels
(*estimated*, geometry). Keep a card at least 8 pixels tall; grow cards and drop count beyond that.

Recommended preset. "In view" is a quarter of the ring (72° across, plus node slack).

| ring | distance | node level | card | tufts/unit² | tufts all round | tufts in view | triangles in view | records drawn | GPU ms, GTX 1060 |
|---|---|---|---|---|---|---|---|---|---|
| R0 | 0–40 | 0 | two crossed quads, 0.7 high | 3 | 15 k | 3.8 k | 15 k | 0.18 MB | 0.3–0.8 |
| R1 | 40–100 | 0 | one quad turned to the camera | 1.2 | 32 k | 7.9 k | 16 k | 0.38 MB | 0.2–0.5 |
| R2 | 100–220 | 1 | one quad, 1.8 wide | 0.3 | 36 k | 9 k | 18 k | 0.43 MB | 0.05–0.15 |
| R3 | 220–400 | 2 | one clump, 3.5 wide | 0.06 | 21 k | 5.3 k | 11 k | 0.25 MB | under 0.05 |
| R4 | 400+ | | none: terrain colour | 0 | 0 | 0 | 0 | 0 | 0 |
| **sum** | | | | | **104 k** | **26 k** | **60 k** | **1.25 MB** | **0.5–1.5** |

All *estimated*. Stored is more than drawn, since a level-0 node keeps its full density to about 120
units: about 2.4 MB of records, under 6 MB with slot rounding. Merged meshes would be about 35 MB for
the same.

What the ms rest on:

- A full 1080p view of terrain in one flat colour took 0.2 to 0.8 ms of main pass on the GTX 1060
  (*measured here*, [terrain-texturing](terrain-texturing.md)). I take 0.2 to 0.4 ms for each
  screenful of one-sample alpha-tested pixels, and 1.5 to 3 screenfuls for grass, prepass included.
- 60 k triangles are nothing beside the 9 M in the heaviest views over forest on an RTX 3050 Laptop,
  whose GPU time was 9.3 ms a frame at the median and 14 at p95 (*measured here*,
  [frame-pacing](frame-pacing.md)).
- Traditional alpha test of a 386 k-triangle beech at 1080p took 0.39 ms on a GTX 1080
  (*reported*, [Wyman and McGuire 2017](https://research.nvidia.com/sites/default/files/pubs/2017-02_Hashed-Alpha-Testing/Wyman2017Hashed.pdf), table 1).

**Presets.** Weak machine: R0 at 1.2, R1 at 0.5, nothing past 100 (about a quarter of the cost,
*estimated*). High: three times every density, about 180 k triangles and 7.5 MB; only fill decides
whether that holds. All are prefix lengths and one distance, so a setting can change them live.

## Pop, overdraw and shimmer

**Fading.** Shrink, don't dither. Give each tuft a threshold from its place in the sorted order, and
scale its height to nothing over a short band there. A zero-height card makes no pixels, density
changes continuously across rings, and there is no stipple, which shows plainly without
anti-aliasing. Keep the dither crossfade only where a node changes level.

**Overdraw.**

- `discard` puts off the depth write until the shader has run and makes early-Z less effective; the
  usual fix is a depth prepass with the discard, then a main pass that only compares
  ([Pettineo](https://therealmjp.github.io/posts/to-earlyz-or-not-to-earlyz)).
- Atlas has the prepass. Bevy draws opaque before alpha-masked in both prepass and main pass
  (`bevy_core_pipeline-0.16.1`, `prepass/node.rs`, `core_3d/main_opaque_pass_3d_node.rs`), so hills
  hide grass early. The main pipeline still writes depth and compares `GreaterEqual`
  (`bevy_pbr` `render/mesh.rs`); trying `Equal` with no write for grass is one line in `specialize`.
- Front-to-back sorting is not on offer: items inside a binned phase are not sorted
  (`bevy_render-0.16.1/src/render_phase/mod.rs`). Do not move to `Transparent3d` or alpha blending.
- Trim each card's polygon to its picture, and keep cards short near the camera.
- Do not add **grass shells** (the ground drawn again in layers): each layer repeats millions of
  terrain triangles here.

**Shimmer, with unsmoothed textures.**

- Small textures (32 or 64 texels), magnified and minified by nearest.
- Keep mips: without them far cards sparkle. Plain mips thin an alpha-tested card with distance
  because fewer texels pass; scale each mip's alpha so the same share passes as at the top
  ([Castaño](https://www.ludicon.com/castano/blog/articles/computing-alpha-mipmaps/)). Atlas already
  keeps coverage in its impostor atlas. Whether to blend between mips (`mipmap_filter` linear) or
  switch (nearest) is a look decision: show both.
- Hashed alpha testing keeps far coverage too, but adds noise that its authors pair with temporal
  anti-aliasing (same paper). Not here.
- Widening far cards as their number falls hides the thinning
  ([AMD GPUOpen](https://gpuopen.com/learn/mesh_shaders/mesh_shaders-procedural_grass_rendering/):
  width × full count / kept count).
- Match R3's and the terrain's mean colour, so what is left beyond needs no cards.

## Wind and the player

- **Wind:** as now, in the vertex shader, the same function for prepass and main pass; top corners
  only, per tuft rather than per vertex, so the picture isn't bent
  ([GPU Gems, ch. 7](https://developer.nvidia.com/gpugems/gpugems/part-i-natural-effects/chapter-7-rendering-countless-blades-waving-grass)).
  Off in R2 and R3, where it is under a pixel and only flickers. Still in screenshot runs.
- **Player:** atlas has no character now. When it does: a uniform of a few positions and radii; top
  corners within a radius are pushed away and down. Lasting trails would need a small texture round
  the camera; leave that out.

## Ferns, flowers, mushrooms

One system, three template shapes, one texture array:

| what | shape | reaches | note |
|---|---|---|---|
| grass, flowers | crossed quads / one quad | R3 (flowers R1) | a flower is another layer, not extra geometry |
| ferns | 5 or 6 bent cards round a point, about 24 triangles | 100 | forest floor, by the tree field; about 0.1 a unit² (*estimated*) |
| mushrooms | small opaque low-poly mesh | 75 | the glow stays a flag; no wind; caves |

The record is the same; each shape is an entity of its own per node. Bushes are sized and culled like
trees and belong to the tree plan.

## What others did

| game | what was found | source, kind |
|---|---|---|
| Ghost of Tsushima | single blades made on the GPU; 15 vertices near, 7 far; in far tiles 3 of 4 blades dropped; beyond, a terrain texture | [a reader's summary](https://tigerabrodi.blog/grass-in-ghost-of-tsushima) of the GDC 2021 talk (*reported*, secondary) |
| Shadow of the Colossus (PS2) | fur as 6 to 8 stacked layers plus single quads, a 64×64 alpha texture tinted by vertex colour; "a similar one" for grass in places | [Froyok's breakdown](https://www.froyok.fr/blog/2012-10-breakdown-shadow-of-the-colossus-pal-ps2/) |
| Halo CE | painted sprites turned to the viewer, tinted by the ground's colour and lightmap, faded by distance; 8-unit cells drawn within 8 units (about 24 m at 1 unit ≈ 10 ft) | [Reclaimers](https://c20.reclaimers.net/h1/tags/detail_object_collection/), [scale](https://c20.reclaimers.net/general/scale/) (*reported*) |
| Source engine | detail sprites to 1200 units by default, fading over the last 400, sorted per leaf | [SDK source](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/client/detailobjectsystem.cpp) |
| GPU Gems | three crossed quads a clump, alpha blended and sorted | chapter 7, above |

Halo and Source are the closest to the brief: textured cards, tinted by the ground, short draw
distance. Atlas can go much farther with the same method.

**Not found:** anything from a developer on grass in Breath of the Wild, Genshin Impact, MGS3 or
Gothic 2 (searched; nothing to cite, so no claim is made). The Ghost of Tsushima
[talk](https://gdcvault.com/play/1027033/Advanced-Graphics-Summit-Procedural-Grass) was not watched
and a slide copy was too large to open. No GTX 1060 grass benchmark with counts and times.

## The experiment that would settle it

Branch `experiment/grass`, on the GTX 1060, 1920×1080, `--gpu-times`, fixed `--view`s: flat meadow at
head height, meadow to the horizon, looking down from 40 up, forest edge, a hillside facing the camera.

1. **Fill first.** Fake the rings cheaply (today's merged path with textured two-quad tufts) at ×1,
   ×3 and ×7 density to 100 units. Time prepass and main pass against no grass. Repeat at half
   resolution to see what is pixels.
2. **Then the path.** Build the storage-buffer material for level 0 only; same views, same tufts.
   Compare GPU ms, memory and node build time, and check DX12 (`WGPU_BACKEND=dx12`).
3. **Then distance.** Levels 1 and 2; flights with `scripts/fps_bench.py` for streaming cost.
4. **Look**, as pictures for the user: nearest or linear mips; shrink or dither; `--screenshot-frames`
   with `--screenshot-move` for shimmer.

**Pass:** under 1.5 ms added (the worst view, recommended preset), 6 MB of records, no frame-time
spikes while flying. **Overturns the design:** fill over budget even at ×1 (then fewer, larger tufts
and R2/R3 off), or template batching costing more than merged meshes (then stay merged and use this
note's rings).

**How sure:** about 75% on storage-buffer pulling over compute culling; 50% on the ms, which are
anchored on terrain shaders, not on grass. Untested: that a custom material with a raw buffer
batches as expected, and its prepass bindings.
