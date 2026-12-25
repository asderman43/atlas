---
status: current
updated: 2026-12-25
---

# Why LOD levels load slowly, and how to order and hide the wait

**Question.** Why do chunks pop in late while flying, and how do others order the work? A blurry hill is fine for a moment, a hole never, and the frame never waits.

## Answer

- **Order:** a sharper child of a drawn coarse chunk always gets the last rank, behind asked-for chunks behind the camera.
- **Holes:** the code has two ways to show nothing: splitting a *hidden* parent, and a stand-in come back into sight.
- **Upload:** nothing limits it, and Bevy's limit would not help meshes. Leave it off.
- **Others** load what blocks refinement or leaves a gap first, keep the coarse parent, and drop requests no longer wanted. Atlas does the last two in part.

Read from the code, not observed in the game.

## What atlas does, and where it waits

- **Threads.** Async compute has 4 of 6: 6 × 0.6 = 3.6, rounded up; IO takes 1, compute gets 2 ([Bevy 0.16.1 pool code](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_app/src/task_pool_plugin.rs), `main.rs`; *estimated* by hand).
- **Slots.** 6 builds, so about 2 wait inside the pool. A finished one keeps its slot until installed, within 3 ms a frame. That is unlikely to bind: `stream_terrain` stayed under 1 ms ([frame-pacing](frame-pacing.md), *reported*, another machine, older code).
- **Order** (`queue_builds`, `Sight::rank`): 0 drawn or asked, in view; 1 the same out of view; 2 everything else. Then `urgent`, then distance.
- **Why children rank 2.** While the old parent is drawn, `looked_through` gives the fan the parent, not its unknown children. No line can meet or ask for them.
- **Stale builds are dropped.** `pending.retain` drops those the selection no longer wants. A new build that only went out of sight carries on (`out_of_sight` skips pending ones). A dropped task is not polled again ([async-task](https://docs.rs/async-task/latest/async_task/struct.Task.html)). `build_mesh` never awaits, so a *running* one finishes and is thrown away (inferred). Its slot is freed, but its thread is not.
- **Upload.** `RenderAssetBytesPerFrame` exists in 0.16.1 and counts mesh bytes; atlas doesn't set it. But the mesh allocator copies every new mesh to the GPU regardless ([allocator](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_render/src/mesh/allocator.rs), `allocate_meshes`). The limit only delays `prepare_assets` ([render_asset](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_render/src/render_asset.rs)), so the mesh is not drawn meanwhile (inferred). Past 3 overlap frames that is a hole.

### Holes

| Case | On screen until built |
|---|---|
| A drawn, unhidden parent splits, or children merge | The old chunks (blur, no hole): `swap` waits for all |
| A parent *hidden by culling* splits | **Nothing.** It is left out of `old`, so unmet children become stand-ins at once, which `swap` counts as built. The parent goes the same frame |
| A stand-in comes into sight (`risen`) | **Nothing.** No ancestor is kept. This includes chunks built once and aged out |
| A chunk new to the selection | **Nothing**, though at the far edge it is in fog |

The second and third rows matter only if something comes into sight there. Hidden was true when decided; flying changes it. The wait is then a sight pass, the queue and a build. `urgent` only breaks ties, so a risen chunk that is merely "near" (rank 2) waits behind ranks 0 and 1.

## What others do

- **CesiumJS terrain** has three load queues: high for tiles "preventing refinement", medium for rendered tiles, low for refined-past or unseen ones. It preloads ancestors by default. If too many descendants are loading, it loads their ancestor instead ([QuadtreePrimitive.js](https://github.com/CesiumGS/cesium/blob/main/packages/engine/Source/Scene/QuadtreePrimitive.js)).
- **CesiumJS 3D Tiles** orders requests by closeness to the screen centre before screen error or distance, among other flags. It cancels requests for tiles out of view and can skip requests while moving ([Tileset](https://github.com/CesiumGS/cesium/blob/main/packages/engine/Source/Scene/Cesium3DTileset.js), [Tile](https://github.com/CesiumGS/cesium/blob/main/packages/engine/Source/Scene/Cesium3DTile.js)).
- **Cesium for Unreal** saw holes when hidden tiles were not loaded. The fix: stop *refining* a hidden tile, don't skip it ([blog](https://cesium.com/blog/2022/08/18/occlusion-culling-cesium-for-unreal/)).
- **godot_voxel** re-sorts waiting tasks periodically and drops cancelled ones ([task runner](https://github.com/Zylann/godot_voxel/blob/master/util/tasks/threaded_task_runner.cpp)), including those beyond a drop distance ([mesh task](https://github.com/Zylann/godot_voxel/blob/master/meshers/mesh_block_task.cpp)). Priority puts finer LOD above nearer distance ([priority](https://github.com/Zylann/godot_voxel/blob/master/engine/priority_dependency.cpp), [bands](https://github.com/Zylann/godot_voxel/blob/master/util/tasks/task_priority.h)).

## Coarse first: time to first cover

*Estimated* from single-thread build times *measured* in atlas with nothing cached (L0 64, L1 63, L2 46, L3 35 ms; `object-visibility.md` on the unmerged `experiment/object-visibility`; without the seam patches and mesh packing, so real builds take longer). Assumes 4 free threads.

| Volume | Parent alone | All 8 children | 4 children with surface |
|---|---|---|---|
| one L1 node | 63 ms | 129 ms | 64 ms |
| one L2 node | 46 ms | 126 ms | 63 ms |
| one L3 node | 35 ms | 91 ms | 46 ms |

So parent-first covers 2 to 3 times sooner than all 8 children, but only 1 to 1.4 times sooner if 4 need building. It also adds one build. It helps only where nothing is drawn.

## Options

L = found late, Q = queued long, S = built slowly.

| Option | Helps | Cost | Risk |
|---|---|---|---|
| Rank gaps, then visible refinement by screen error, then the rest | Q | small | chunks behind are later on a turn |
| Predict the eye (`eye + velocity·t`) in rank and distance | Q | small | overshoot on turns. The fan already sends lines ahead |
| Don't let a hidden parent's split leave nothing | L (hole becomes blur or nothing to do) | builds or memory for hidden chunks | more queue |
| Stop running orphans: check a flag between build phases | Q | small | little; gain at most the rest of one build a thread |
| More slots | Q, barely | trivial | order is fixed at spawn, so more slots means staler order |
| Parent first for a hole; intermediate level when many levels behind | Q, S (first cover) | extra builds, `swap` changes | overlaps with drawn siblings |
| Longer hold before a built chunk is dropped | L | mesh memory | no help for never-built chunks |
| Always-kept coarse backdrop | L | build, memory, a shader mask per child | pokes through fine terrain |
| Crossfade or geomorph | none: hides the pop only | shaders | shadow noise; geomorphing fits isosurfaces badly ([lod-seams](lod-seams.md)) |
| `RenderAssetBytesPerFrame` | none | — | holes |

## Measure first

1. Frames where a chunk in view and wanted by sight has **nothing** over it, apart from those only blurry.
2. At each spawn, how many waiting chunks are in each rank, and how many are refinements in view.
3. Time per chunk: asked, spawned, finished, shown (the other agent's question).

## To try

1. **Rank by what the screen lacks.** Order: nothing there and in view; blurry and in view (largest drawn step ÷ distance first); the rest. *Gain:* visible refinement stops waiting for unseen work; size unknown until measure 2. *Could break:* turning finds more unbuilt behind. *Cheapest test:* in `rank`, put a missing chunk that overlaps a drawn old node and is in view just after rank 0; compare time-to-sharp on one flight.
2. **Keep hidden splits from making holes.** *Gain:* removes the second row above. *Could break:* more builds, longer queue. *Cheapest test:* drop `&& !culling.hides(**k)` from `old` in `out_of_sight`; count builds and measure-1 frames. If too costly, keep the parent and build its children only once a line meets it.
3. **Stop orphaned builds.** *Gain:* at most one build (≤ 64 ms, *estimated*) per thread after fast movement changes the selection. *Could break:* a half-done build must never be installed (nobody holds its task, so it can't be). *Cheapest test:* first count orphans that were running; add the flag only if common.

## Not found or not opened

- Distant Horizons' queue code: only search summaries, so nothing rests on it.
- The No Man's Sky GDC talk: only listings.
- Voxel Farm and Nanite: not used.
- Whether Bevy's pool runs waiting tasks strictly in spawn order.
- The Cesium and godot_voxel links follow their main branches and may move.
