---
status: current
updated: 2026-12-25
---

# Drawing thousands of objects in Bevy 0.16

For [the plan](../plans/object-visibility.md): would objects as instances be simpler and cheaper than merged
meshes? The game was not run; Bevy 0.16.1 and wgpu 24 were read in their source, and the prototype's counts taken again.

## Answer

**No. Keep merged meshes. Drop the second copy:** an object crossing a chunk's side goes only into the
mesh of its list, never also into the chunk's own. That holds on Vulkan, which atlas gets on Windows; on DX12 each
group is a draw call of its own.

| way | what it costs |
|---|---|
| one mesh a chunk (today) | nothing hidden singly; a change remakes the mesh |
| chunk mesh plus group copies (proposed) | 618 meshes, 364,398 of 1,927,162 triangles twice ([measured here](object-visibility.md)) |
| **groups only, no copy** | 2,430 meshes, nothing twice (same ten scenes, summed; [measured here](object-visibility.md)); 3,404 if chunks a line passes through count too |
| an entity an object, instanced | 46,749 entities instead (same sum); CPU work for each, new shaders |
| own instancing shader | few entities, but culling and hiding are ours to write |

## What Bevy 0.16 does

- **Merged meshes are already multi-drawn.** Where culling on the GPU is supported, every batchable
  mesh is queued as multi-drawable, custom material or not
  ([material.rs](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_pbr/src/material.rs),
  [render_phase](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_render/src/render_phase/mod.rs)).
  One call covers meshes with the same pipeline, material bind group and vertex and index buffers. The
  [release notes](https://bevy.org/news/bevy-0-16/) say custom shaders stay "CPU-driven" unless
  `#[bindless]`. The source has no such test: main pass, prepass and shadows ask only whether the mesh may
  be batched and whether the machine can. Without bindless each *material* has its own bind group, so
  its own call; atlas's trees share one material, its cards another. So they are multi-drawn (*read, not captured*).
- **Instancing is automatic** for entities sharing a mesh and a material: they fall in one bin
  (same source). A different mesh, material, pipeline or buffer splits the draw.
- **On Windows: Vulkan yes, DX12 no.** It needs multi-draw indirect, first-instance, push constants, and
  indirect draws whose first index the shader sees
  ([source](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_render/src/batching/gpu_preprocessing.rs)).
  wgpu 24's DX12 has the first three and takes the last away
  (`wgpu-hal` `dx12/adapter.rs`, [wgpu 2471](https://github.com/gfx-rs/wgpu/issues/2471)). Then each distinct mesh is
  a draw call. The release notes' table says the same.
- **atlas gets Vulkan** where there is a driver: `src/main.rs` sets no backend, Bevy asks for all, and wgpu lists
  Vulkan before DX12 and sorts by kind of card only, keeping that order (`wgpu-core` `instance.rs`).
  `WGPU_BACKEND` overrides it. The machine used here (GTX 1060) has the Vulkan loader and no override.
- **Each entity still costs CPU every frame.** The visibility check walks all of them
  ([source](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_render/src/view/visibility/mod.rs)),
  and queueing walks every visible one per view, cached or not
  ([material.rs](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_pbr/src/material.rs)).
  Keeping bins between frames cut queueing on the Caldera scene from over 5 ms to 0.2-0.3 ms
  ([PR 17698](https://github.com/bevyengine/bevy/pull/17698), reported).
- **Occlusion culling** is per entity, two-phase, experimental, and can hide what is in sight
  ([source](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_render/src/experimental/occlusion_culling/mod.rs)).
  It saves no per-mesh CPU work ([PR 17413](https://github.com/bevyengine/bevy/pull/17413)). Atlas
  found it [slower](../guides/commands.md). On merged meshes it could only drop whole groups.
- **Own instancing**, as in
  [Bevy's example](https://github.com/bevyengine/bevy/blob/v0.16.1/examples/shader/custom_shader_instancing.rs),
  turns built-in culling off and draws one call per entity.

## Others

- Unreal's plain instancing culls each instance on the GPU; its hierarchical kind uses a static tree
  for culling and detail, for thousands of things that don't move
  ([docs](https://dev.epicgames.com/documentation/en-us/unreal-engine/instanced-static-mesh-component-in-unreal-engine)).
- [Nanite Foliage](https://dev.epicgames.com/documentation/en-us/unreal-engine/nanite-foliage)
  (experimental) instances parts inside a plant and turns far clusters into voxels. It rests on
  Nanite, which Bevy's standard meshes are not.
- Horizon Zero Dawn places objects on the GPU as the player moves: over 100,000 in a scene, about
  250 us of GPU time
  ([Guerrilla's slides](https://www.slideshare.net/slideshow/gpubased-procedural-placement-in-horizon-zero-dawn/72897079),
  reported). That is placement; the slides I read don't say how they are drawn or culled. Atlas
  places on the CPU, and felling and saving depend on it.

## For the proposal

**Keep:** lists by chunks touched; one mesh a group.

**Change:** no second copy (point 4 of the plan). The chunk's mesh holds what stays inside it, each
group holds the rest, and a group shows while any chunk of its list is shown. No "only while my own
chunk is hidden" rule. It is 3.9 times the meshes, 2,430 against 618 over ten scenes. The mean, 243 against
62, says little: four of the ten are made for one case and hold 1 to 24 objects. By scene (*measured here*):

| meshes | hills | hillside | mountain | high up | in a cave |
|---|---|---|---|---|---|
| chunk mesh plus copies, strict rule | 107 | 165 | 130 | 115 | 16 |
| groups only, strict rule | 215 | 348 | 571 | 1,000 | 33 |
| groups only, chunks passed through too | 611 | 713 | 768 | 1,000 | 33 |

These are all round the eye, before the camera's own culling. With multi-draw they add indirect records and
an entity each, not calls; on DX12 they are calls. What it saves is small:
about 0.6 MB a scene, at [17 B a triangle](../design/foliage.md) (estimated). The gain is mostly
simplicity.

**Don't do now:** an entity per tree. The mesh would be shared by kind and detail, but:

- lean is a shear, and tint, dryness and autumn differ per tree
  ([trees.rs](../../src/render/foliage/trees.rs)); the one free number per instance, `MeshTag`, is
  taken by the crossfade;
- each instance carries a 96-byte input, a box and its output record
  ([source](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_pbr/src/render/mesh.rs)),
  a few hundred bytes (estimated). A full broadleaf tree is about 1.2 KB of mesh and a middle one
  about 0.25 KB (estimated from `trees.rs`), so far trees would save little.

**Later:** a building or a large hanging thing, repeated and detailed, is best as one entity on a
shared mesh: instanced by Bevy with no code, never stored twice. Grass stays merged.

**How sure:** fairly (about 75%) for merged over instanced trees; less (65%) for dropping the copy,
which hangs on multi-draw, and on what up to 1,000 entities cost the CPU.

## Measure before choosing

1. That the log says "GPU preprocessing is fully supported", and the backend; then draw calls in a
   capture.
2. CPU and GPU frame time with 100, 600 and 1,000 group meshes, and on DX12 (`WGPU_BACKEND=dx12`) if it matters.
3. The same with 5,000 and 25,000 instanced trees (25,439 objects were asked for in the "high up"
   scene, measured here): the number that would overturn the answer.
4. Time to remake a chunk's groups after felling.

## Not found

A Bevy 0.16 figure for CPU time per entity. Any atlas measure of draw calls.
