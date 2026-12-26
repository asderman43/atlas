---
status: proposed
updated: 2026-12-26
---

# Graphics: the game's own renderer

Part of the [graphics plan](../graphics.md). Facts and file references:
[bevy-render](../../research/bevy-render.md). Built on `feature/far-chunks` (Bevy 0.20). No code yet.

## What it is, in plain words

A **renderer** is the part that turns the world into the picture. Today atlas hands Bevy its shapes and a
slightly changed copy of Bevy's all-purpose paint recipe, made for lamps, shine and realistic surfaces.
The new renderer brings its own recipes, written for this game only: an *Ocarina of Time 3D* look,
colourful, lit at the corners of triangles, under a plain blue sky.

In Bevy 0.20 the "render graph" is made of ordinary schedules, one per camera: a list of small steps,
each a system, run in order. We write a slim schedule of our own for the game's camera, with our own
passes, and reuse Bevy's steps for the work that is not about the look.

Atlas already uses Bevy's advanced features without asking: the graphics card picks what is on screen and
draws many shapes with one order. **Speed will not change much.** What we gain is control: light and
per-tree data where we want them, a fog that ends exactly in the sky's colour, and small shaders.

## Words

| word | means |
|---|---|
| shader | a small program on the graphics card: where a corner lands, what colour a pixel gets |
| pipeline | a shader together with its settings |
| pass | one sweep that draws into the picture or the depth |
| depth | how far away each pixel is, kept so nothing behind is painted |
| draw | one order to the card |
| instance | the same shape drawn again somewhere else, stored once |

## The design

- **Own camera schedule.** The camera names it (`CameraRenderGraph`) in place of Bevy's `Core3d`. It
  holds only the passes below. Bevy's preparation steps (the card's culling and draw orders), UI and
  final copy to the screen are public systems, added to it. Feasibility was read in the 0.20.1
  source ([bevy-render](../../research/bevy-render.md)), not yet run.
- **Own pipelines and passes, Bevy's lists.** Terrain, trees and grass, and far cards each get a
  pipeline of ours with its own vertex and pixel shader. Our passes draw Bevy's existing opaque and
  cut-out lists, so the graphics card still culls and batches them. No own render phase.
- **Own bindings**: camera, fog, time, textures. No lights, shadow maps or material physics.
- **Light arrives in the vertex.** Sun and shade are numbers worked out when a chunk is built (vertex
  lighting and soft, readable vertex shadows). The renderer only reads them. How they are worked out
  belongs to the [light plan](lighting.md); its shadow-height map is dropped, on the user's word.
  After an edit, a compute pass of ours rewrites the light byte in Bevy's vertex buffer (its slabs get
  `STORAGE` usage); the own passes draw it as before.
- **One sky colour** for the clear colour and the fog's end, with no tone mapping. No day or night.
- **A switch.** `--experiment atlasdraw` turns the new path on; the old one stays until the last stage.

## Pass list

Our schedule, in order, each frame.

| # | pass | does | whose |
|---|---|---|---|
| 1 | prepare | the card drops what is outside the view and writes the draw orders | Bevy's systems, added by us |
| 2 | sky clear | the picture starts as the sky's blue, the depth empty | ours |
| 3 | depth | terrain, then leaves and cards with their holes cut out | ours |
| 4 | occlusion (optional) | find what hills hide, draw the rest's depth | Bevy's systems; on only if measured worth it |
| 5 | terrain | land and trunks in colour | ours |
| 6 | plants | leaves, bushes, grass, mushrooms, far cards, cut out; then debug lines | ours |
| 7 | present | the HUD, then to the screen | Bevy's `ui_pass` and `upscaling` |

## What is replaced, and what stays

| replaced | stays |
|---|---|
| `StandardMaterial` and its extensions for terrain, trees, cards | the meshes and how they are built |
| the three `.wesl` shaders' use of Bevy's lighting functions | streaming, the game's culling, saves |
| tone mapping, Bevy's distance fog | Bevy's mesh buffers, GPU culling, multi-draw, UI |
| merged tree meshes near the camera (stage 6) | merged far cards |
| the old `--experiment lit` light and lantern (stage 8, if agreed) | debug draw modes (F7), ported |

Grass keeps today's shape: changes to it are postponed. No character; the camera stays noclip.

## Stages

Each stage is one branch, runs, and is compared with the one before. Fixed views: meadow, forest, vista of
[graphics-baseline](../../research/graphics-baseline.md), one far view from a peak, one cave mouth.

"Same picture" means `image_diff` reports no differing pixels, HUD rows left out. "No slower" means GPU
time within 0.1 ms and median frame within 2 %, three runs by turns, `--gpu-times`.

| # | stage | you see | pass mark |
|---|---|---|---|
| 0 | Count before changing: draw orders, entities, GPU time per pass, on 0.20; check the log says "GPU preprocessing is fully supported"; measure Bevy's occlusion culling (`--gpu-culling`, exists) on the peak and vista views with far chunks | a table | numbers written into the research note |
| 1 | Terrain through our pipeline, colour as today, both depth and colour | the same picture | same picture; no slower; debug modes work; a test holds that the shader compiles |
| 2 | Trees, grass, mushrooms and cards through ours | the same picture | same picture, wind and crossfade included; no slower |
| 3 | Own bindings and shaders: drop Bevy's material; own fog and sky, no tone mapping | colours a little brighter; no edge at the horizon | land in full fog equals the sky within 2 of 255; you accept the pictures; no slower |
| 3b | Own camera schedule: `CameraRenderGraph`, the pass list above. `--experiment lit` stays on Bevy's | the same picture | same picture as stage 3; no slower; HUD, debug lines, screenshots and resizing work; draw orders unchanged. **Fallback:** if it fails, the camera stays on `Core3d` and our passes run inside it |
| 4 | Vertex light and shadows read in the shaders, land and trees (merged and cards), with the light plan | lit world | a test value shows as expected; under 0.4 ms more; you accept it |
| 5 | The two [texture anti-aliasing settings](../graphics.md#one-shared-design): smooth texels, edge smoothing 4x on land and trunks; both off by default | your choice at start | each choice works; off equals stage 4; cost of 4x written down |
| 6 | Instanced trees and bushes: 12 shapes a kind, cut-out leaves, per-tree colour and light in our own list | varied forest | 6,000 trees: under 1 ms processor, under 200 draw orders, under 2.5 ms GPU; felling still works; leaf edges under 4x show no sky fringes, cost written down |
| 7 | GPU occlusion measured again, lit and with the new trees | a number | switched on only if the peak and vista views get faster and no holes show in a flight |
| 8 | Remove the old path and the switch | nothing new | same picture as stage 7; `cargo test --workspace`, clippy, `python scripts/check_docs.py` |

Stage 6 needs a trial first (on an `experiment/` branch): thousands of single tree entities, and their cost
on the processor. If it is too high, trees stay merged per chunk, or become our own instance lists.

**Leaf edges under 4x.** Bevy's depth pass does not thin a pixel's four points by the leaf's alpha, its
colour pass can: the depth then covers points the leaf never paints, and they show as sky-coloured
fringes. Our two passes must use the same sample mask, from one shared function. If that cannot be
made to hold, leaves are left out of the depth pass under 4x.

Stage 4 also carries the light plan's relight (its task 5b): a compute step ahead of the draw passes;
the mesher is not run for a chunk whose light alone changed.

Order with other parts: 1 to 3b need nothing else. 4 needs the light values. 6 needs the tree shapes from
the [plants plan](vegetation.md). Far chunks on disk are not touched: a stage that changes the vertex
format must raise their cache key (it hashes the sources, so check that it covers the changed files).

## Checks in every stage

- `cargo test --workspace` and `cargo clippy --workspace --all-targets`.
- The five views, `image_diff`; a flight with `pops` for flicker.
- The log searched for `failed to process shader`: a broken shader only logs, and draws nothing.
- Draw orders counted from the phases (a small debug line), so "still batched" is proven, not assumed.

## Risks

| risk | what we do |
|---|---|
| Bevy's inner interfaces change with each release | keep our code in one folder (`src/render/own/`), follow Bevy's own example `specialized_mesh_pipeline.rs` |
| A mistake loses multi-draw and nobody notices | the draw count in every stage |
| Chunks hidden by the game's culling are drawn after a change | they are hidden by render layer; keep it, do not add `NoCpuCulling` |
| A step missing from our schedule after a Bevy update (something silently not drawn) | stage 3b's checks; fall back to `Core3d` |
| Much code for no speed gain | stages 1 to 3 are the test: stop there if the control is not worth it |
| Own depth shaders disagree with colour shaders: holes | both share one position function; same picture check |
| Thousands of tree entities cost the processor | the trial before stage 6 |
| Cut-out leaves are costly over each other | depth pass first; measure stage 6 in the forest view |
| Hard texels and no smoothing shimmer | the stage 5 settings |
| Vertex light needs more bytes than the one free in terrain | the light plan decides; materials can be packed smaller |

## Left out

Own render phase; bindless; own compute culling; own mesh buffers; low-resolution
picture (you had it removed); shadow maps; the shadow-height map; day and night; water; grass changes.

## Questions for you

They are in the [graphics plan](../graphics.md#questions-for-you): whether control is worth it,
and whether the old lit mode goes at the end.
