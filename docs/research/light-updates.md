---
status: current
updated: 2026-12-26
code: [crates/mesh, src/terrain, assets/shaders]
---

# Updating light and shadows after an edit

## The question

After a dig or a build, what do games recalculate, do they rebuild meshes, and how can atlas
avoid rebuilding neighbour chunks? Extends [vertex-lighting](vertex-lighting.md).

## Answer in short

- A baked shadow that crosses a chunk border must be **recalculated** next door. It need not be
  **rebuilt**: that follows only when light is stored inside the mesh.
- Minecraft stores it inside the mesh and does rebuild neighbour sections [1][2][3].
- The other way is light outside the mesh (a texture or volume [6][7][8]), or shadows redone
  every frame (shadow maps [11], ray tracing [9]).
- For atlas: **(a)**, a light buffer beside each chunk's mesh. An edit rewrites bytes in it; no
  marching cubes, no geometry upload, for chunks whose ground did not change.

**Since then** the user chose light stored in the vertices, rewritten after an edit. The
[lighting plan](../plans/graphics/lighting.md) does that by writing into Bevy's vertex buffer;
(a) is its fallback.

## What others do

| game or way | recalculated | mesh rebuilt? | reach of one edit | cost (*reported*) |
|---|---|---|---|---|
| Minecraft Java, vanilla and Starlight | flood fill over light values, an increase and a decrease queue [1] | yes: each changed value marks the 3×3×3 sections round it [2]; the client turns that into a section rebuild (call chain from a bug report) [4] | stops where values stop changing [1]; block light levels 0 to 15; sky light runs far down columns | Starlight 12 to 37 times faster than vanilla at the light itself (1.16.5) [1] |
| Sodium (renderer mod) | nothing of the light; rebuilds sections it is told to [5] | yes, light is in the vertex, 20 bytes [3]; near player edits are marked important, the rest wait in a queue [5] | as above | upload budget a frame [5] |
| Seed of Andromeda | flood fill, add and remove passes, crossing into neighbour chunks | yes: "the lighting is baked into the mesh" [12] | light level range | not given |
| Vintage Story | block light updates; a relight command exists | yes: its API has `RedrawNeighbouringChunk` to fix light and occlusion next door [13] | not found | not found |
| Vespertales (Unity, 2D-like) | flood fill on a worker, into a texture round the player, sampled by world position [6] | not said; the article has shaders read the texture [6] | the 48×48 window | 8.5 ms on the worker, 0.23 ms main thread [6] |
| The Tomorrow Children (voxel, diggable) | cone tracing through 3D texture cascades on the GPU: sun and 3 bounces, no baking [7] | not for light (lit per pixel) [7] | the cascades | game runs at 30 Hz on PS4 [7] |
| Teardown, first renderer | a 1-bit shadow volume of the world, updated on the CPU and uploaded in parts [8] | no: shadows are traced per pixel [8] | the voxels that changed | 292 MB texture for 100×100×25 m [8] |
| Teardown, newer engine | ray traced, no shadow volume [9] | no | none to update | not given |
| Bedrock, Vibrant Visuals | real-time shadows, blocky or soft [10]; the technique is not named | not said | not said | not given |
| Plain shadow maps (general) | every frame the casters are drawn again from the sun, per cascade [11] | no | the shadow distance | see (c) |

**Not confirmed** (no primary source read, so no claim about them):

- **7 Days to Die**, **No Man's Sky**, **Dreams**: nothing on light after an edit was found. The
  Dreams slides were too large to open.
- **Astroneer**: only a developer's "Much of the lighting is our own design" [14].
- **Deep Rock Galactic**: a search summary quotes its co-founder that procedural levels rule out
  baked lighting; the page refused (HTTP 403), so this is *unconfirmed* [15].
- No shipped game was found that keeps per-vertex light in a buffer apart from its mesh. (a) is
  our own construction from ordinary parts.

## The four ways for atlas

A level-0 chunk owns 60 units. The plan's edit reach is 120 units toward the sun
([lighting](../plans/graphics/lighting.md)), so a handful of chunks down-sun (*estimated*).

| | what an edit redoes next door | costs | gives up |
|---|---|---|---|
| **(a) light buffer per chunk**, read by vertex index | shade bytes only | 2 bytes a vertex, about 10 MB for 5 M vertices (*estimated*); relight under 0.5 ms a chunk (*estimated*) | some plumbing; CPU must keep vertex positions |
| (b) light volume round the camera | only the changed texels | 256×128×256 at 1 byte is 8 MiB (*calculated*); a sweep toward the sun on each edit and as the camera moves; a sample per vertex or pixel | ends at the volume's edge; light leaks at thin walls unless care; close to the texture the plan rules out |
| (c) shadow map for near sun shadows | nothing | 2.8 to 3.4 ms GPU for cascades to 450 units (*reported*, RTX 3050 laptop, [vertex-lighting](vertex-lighting.md)) | see below |
| (d) remesh (today's plan) | the whole chunk | about 2 ms CPU a dug chunk plus upload (*estimated* from [chunk-speed](chunk-speed.md): a whole new build less its generating) | the thing the user dislikes |

**(c), honestly.** A shadow map sees only what is drawn. A mountain whose chunk is out of sight
has no mesh and casts nothing, and nothing is cast past the shadow distance. It works only beside
a baked land test from the generator for the far mountains. In that pair no edit rebakes a
neighbour, but digging a crest beyond the shadow distance leaves its old far shadow. It also
goes against "no shadow maps" so far.

**(b)** also serves trees, grass and placed lights from one place. It is the choice if light
ever has to move; with a fixed sun it pays every frame for something that rarely changes.

## What fits: (a)

- The plan's two tests stay. Only where their result lives changes: not `normal.w` and
  `weights2.w` in the vertex, but a slice of one shared storage buffer per chunk.
- In Bevy 0.20 `vertex_index` includes the mesh's place in the shared vertex buffer; subtract
  `mesh[instance_index].first_vertex_index`, as Bevy's morph code does [16]. The slice's offset
  can travel in the mesh tag (`get_tag`) [17]. One buffer for all chunks should keep draws
  batched (*not tried*).
- Atlas uploads terrain meshes for the GPU only (`src/render/terrain/material.rs:34`), so a
  relight needs positions kept on the CPU: about 6 bytes a vertex, under 100 KB a chunk
  (*estimated*). It also needs the chunk's solid bits, kept or made again (*not measured*).
- Order: chunks the edit touches are remeshed, as their ground changed. Down-sun chunks wait for
  the brush to rest, are relit, and upload only if a byte differs.
- Ambient occlusion (radius 1) and today's sky light stay inside the chunks an edit already
  remeshes. Seam caps and walls need their light in the same way (*not designed*).
- **Placed lights later:** a short list of lights read by the shader rebuilds nothing
  ([vertex-lighting](vertex-lighting.md)) but shines through walls. Blocked, spreading light
  would be a flood fill into the same buffer: relight, no remesh.
- **Far levels:** an edit already marks coarse nodes stale and rebuilds them; (a) changes nothing.

## Uncertain

- Whether a relight is really far cheaper than a remesh here: no number is measured. Trial it.
- The Minecraft rebuild step rests on Starlight's marking code [2] and a call chain an AI wrote
  into a bug report [4]; Mojang's own client code was not read.
- Source pages were read through a summarising fetch tool; exact wording may be off.

## Sources

1. [Starlight, technical details](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md) (marked obsolete for 1.20+)
2. [Starlight, `StarLightEngine.java`: `setLightLevel`, `postLightUpdate`, `updateVisible`](https://github.com/PaperMC/Starlight/blob/fabric/src/main/java/ca/spottedleaf/starlight/common/light/StarLightEngine.java)
3. [Sodium, `CompactChunkVertex.java`](https://github.com/CaffeineMC/sodium/blob/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/vertex/format/impl/CompactChunkVertex.java)
4. [Bug report with the chain `onLightUpdate` to `scheduleRebuild`](https://github.com/jfglzs/Antideath-survival-assistant/issues/36) (weak source)
5. [Sodium, `RenderSectionManager.java`](https://github.com/CaffeineMC/sodium/blob/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/RenderSectionManager.java)
6. [Unity blog: Vespertales flood-fill light](https://unity.com/blog/vespertales-flood-fill-light)
7. [McLaren and Yang, The Tomorrow Children (SIGGRAPH 2015 talk)](https://history.siggraph.org/wp-content/uploads/2022/10/2015-Talks-McLaren_The-Tomorrow-Children-Lighting-and-Mining-with-Voxels.pdf)
8. [Gustafsson, From screen space to voxel space](https://blog.voxagon.se/2018/10/17/from-screen-space-to-voxel-space.html)
9. [Gustafsson, 2024 year summary](https://blog.voxagon.se/2024/12/29/year-summary.html)
10. [Microsoft: Vibrant Visuals shadows](https://learn.microsoft.com/en-us/minecraft/creator/documents/vibrantvisuals/shadowscustomization)
11. [Microsoft: cascaded shadow maps](https://learn.microsoft.com/en-us/windows/win32/dxtecharts/cascaded-shadow-maps)
12. [Seed of Andromeda's flood fill, an archived retelling](https://notverymoe.github.io/md-gamedev-gems/voxel/lighting/soa/index.html)
13. [Vintage Story API: `IBlockAccessor`](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.IBlockAccessor.html)
14. [Polycount thread with the Astroneer developers](https://forums.polycount.com/discussion/158527/astroneer)
15. [Unreal interview, Deep Rock Galactic](https://www.unrealengine.com/developer-interviews/guns-gold-and-glory-in-the-caverns-of-deep-rock-galactic) (not read)
16. `bevy_pbr-0.20.1/src/render/mesh.wesl:15-16`
17. `bevy_pbr-0.20.1/src/render/mesh_functions.wesl:155`
