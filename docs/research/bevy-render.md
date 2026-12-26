---
status: current
updated: 2026-12-26
---

# Bevy 0.20 drawing: what atlas has, and what more it could use

For [the renderer plan](../plans/graphics/renderer.md). Read in the sources of `bevy_render`,
`bevy_core_pipeline`, `bevy_pbr` and `bevy_camera` 0.20.1 (paths below start at the crate), and in
atlas's code on `feature/far-chunks`. Nothing was run or measured. Web:
[0.18 to 0.19 guide](https://bevy.org/learn/migration-guides/0-18-to-0-19/), which names the change
"Render Graph as Systems" (that section's text did not load; the sources show the result).

## Answer

- **There is no render graph object any more.** `RenderGraph` is the label of an ordinary Bevy
  schedule (`bevy_render/src/renderer/mod.rs:47-64`). `camera_driver` runs one schedule per camera
  (`bevy_core_pipeline/src/schedule.rs:133-276`); a 3D camera runs `Core3d`
  (`schedule.rs:52-91`: sets `Prepass`, `MainPass`, `EarlyPostProcess`, `PostProcess`). A pass is a
  system added to it (`core_3d/mod.rs:144-168`), for example `main_opaque_pass_3d`
  (`core_3d/main_opaque_pass_3d_node.rs`). A camera can name another schedule
  (`CameraRenderGraph`, `bevy_render/src/camera.rs:181-193`).
- **atlas already uses most of the advanced machinery**, without having asked for it (next table).
- What it does not have is shaders, bindings and data of its own: it draws through `StandardMaterial`
  extended (`src/render/terrain/material.rs`, `foliage/{trees,impostors}.rs`).

## What atlas gets today

| feature | where | note |
|---|---|---|
| GPU-driven drawing: frustum culling on the GPU, indirect draws | mode `Culling`, `bevy_render/src/batching/gpu_preprocessing.rs:1545-1604`; `bevy_pbr/src/render/mesh_preprocess.wesl:199-207` | needs compute, `INDIRECT_FIRST_INSTANCE`, immediates |
| Multi-draw indirect | `bevy_render/src/render_phase/mod.rs:979-1000`, `:2305`; draw-count `:1202-1207` (off on DX12) | one call per pipeline, bind group and buffer pair |
| Shared vertex and index buffers (arena) | `bevy_render/src/mesh/allocator.rs:55-82`, `slab_allocator.rs:150-199` | slabs 1 MiB to 512 MiB, growth 1.5 |
| Automatic instancing of same mesh and material | binning, `render_phase/mod.rs` | atlas has few shared meshes, so little use |
| Only changed entities copied to the render world | `bevy_pbr/src/render/mesh.rs:1953-1980` | a still chunk costs nothing here |
| Only changed entities re-specialised and re-queued | `bevy_pbr/src/material.rs:911-960` | |
| Pipeline specialisation | `Material::specialize`, `material.rs:282` | atlas uses it (vertex layout, draw modes) |
| Depth prepass | atlas asks for it, `src/loading.rs:302` | 0.22 to 0.36 ms ([baseline](graphics-baseline.md), 0.16) |
| Drawing on its own thread | `bevy_internal/src/default_plugins.rs:57` | |
| CPU frustum culling, in parallel | `bevy_camera/src/visibility/mod.rs:748-830` | walks every entity every frame |

The [baseline](graphics-baseline.md) saw "GPU preprocessing is fully supported" on the GTX 1060 with
Vulkan under 0.16. Not checked again on 0.20. **Draw calls were never counted.**

## An own camera schedule: feasible

Read in 0.20.1, not run. `Camera3d` only supplies `CameraRenderGraph(Core3d)` as a default
(`core_3d/mod.rs:105-106`), so a camera can name another schedule. The steps to re-add are public
systems: the preprocessing chain (`gpu_preprocess.rs:589-1196`, re-exported by `bevy_pbr`),
`early_prepass` and `late_prepass` (`prepass/node.rs`), `early_downsample_depth` and
`late_downsample_depth` (`mip_generation/experimental/depth.rs`), `ui_pass`, `upscaling`.

Edge smoothing: the prepass pipeline sets `alpha_to_coverage_enabled: false`
(`bevy_pbr/src/prepass/mod.rs:696`), while the main pass can enable it.

## What could be added

Gains and costs are judgements, not measurements. "1060" is the GTX 1060 6 GB on Vulkan.

| feature | gain for this game | cost | risk | 1060 |
|---|---|---|---|---|
| Own pipelines queued into Bevy's phases | shaders do only what atlas needs; no PBR bindings; a place for vertex light and per-tree data; keeps all of the table above | about 450 lines for one mesh kind (`examples/shader_advanced/specialized_mesh_pipeline.rs`), plus the prepass | medium: internal interfaces change each Bevy release | yes |
| Own render phase | own order and own pass | about 700 lines (`custom_render_phase.rs`), and our own prepass and occlusion wiring | high, for little over the row above | yes |
| Own camera schedule instead of `Core3d` | only our passes run, in our order; planned, as the user asked for a specialised renderer | must re-add preprocessing (`bevy_pbr/src/render/gpu_preprocess.rs:541-586`), prepass, depth pyramid if occlusion, UI (`bevy_ui_render/src/lib.rs:301`), upscaling | medium: a step left out fails silently | yes |
| Plain `Material` instead of extending `StandardMaterial` | most of the shader gain, little code | small | low; still carries Bevy's view bindings with lights | yes |
| Instanced trees and bushes | a shape stored once; 12 shapes a kind become affordable | per-tree data of our own; an entity per tree | entity cost on the processor unmeasured (6,000+) | yes |
| GPU occlusion culling (two-phase, needs the prepass) | skips chunks behind hills, above all far ones | already a switch, `--gpu-culling` | "slower here" on 0.16 (`docs/guides/commands.md`); not re-measured | yes |
| `NoCpuCulling` on entities | saves the CPU walk; the GPU culls anyway | one component | it ignores `RenderLayers`, which atlas uses to hide chunks (`src/visibility/mod.rs`): they would be drawn | yes |
| Bigger or own mesh arena | fewer buffer growths | settings only for bigger | tried against upload stalls, no help (the Bevy 0.20 decision note on `feature/far-chunks`) | yes |
| Bindless | none: a few materials, textures already in arrays | every material and extension must opt in (`bevy_render/src/combined_bind_group.rs:18-26`), so atlas's are not bindless now | complexity | yes |
| Low-resolution target | cheaper pixels, older look (`MainPassResolutionOverride`) | small | the user had a render scale removed ([frame-pacing](frame-pacing.md)) | yes |
| Hard or smooth texels | a sampler choice (`src/render/terrain/array.rs:253-259`) | tiny | shimmer | yes |
| MSAA and alpha-to-coverage | smooth edges, also leaf edges (`bevy_pbr/src/render/mesh.rs:3528-3566`) | fill and memory | GPU time with many leaves | yes |

## The game's culling and the GPU's

- atlas's `crates/visibility` decides which chunks **exist**: what no line from the eye reaches is never
  built. The GPU decides only which existing meshes are **drawn**. Neither replaces the other.
- Far chunks (level 4 up) skip the lines: all are built and drawn. That is the one place where GPU
  occlusion could matter. A far chunk is large, so it is seldom wholly hidden.
- Occlusion works per entity. Merged tree groups can only go as a whole.

## Extraction cost

Copying to the render world and queueing follow changes (rows above), so a still world costs little. The
per-entity cost that stays is the CPU visibility walk. Instanced trees multiply entities: measure first.

## Where an own renderer would really pay

Honestly: not yet in milliseconds. The depth and solid passes took about 1 ms on 0.16
([baseline](graphics-baseline.md)) and about 4 to 5 ms with far chunks to 5 km
(the far-chunks decision note on `feature/far-chunks`), inside a 12.5 ms frame. The reasons
are control: vertex light, per-tree data, one fog and sky colour that match (today land in full fog does
not match the sky, because tone mapping touches only the land: `docs/memory/rendering.md` there), and
shaders small enough to read.

## Not found

The text of the 0.19 guide's "Render Graph as Systems" section. Any atlas timing of occlusion culling,
entity cost or draw calls on 0.20.
