---
status: built
updated: 2026-12-22
now: docs/memory/structure.md
---

# Project structure

> **Status (2026-12-09): built** as below, with the user's choices: a
> workspace of crates, and no `sim` crate (water's simulation goes in
> `atlas-world`, see "Water"). All steps are done: config read once
> (`dev/config.rs`), `AppState`, the `Step` sets, shaders in folders
> (`terrain/`, `foliage/`; `sky/` went with the sky on 2026-12-12). The
> unused `storage_buffer.wgsl` is gone. Each step was checked against a
> screenshot of the old build. The last one was pixel-identical. The layout
> below is the one built (updated 2026-12-12); "Where we are" is the
> crate as it was before.

## Where we are

Everything sits in one crate under `src/voxel_terrain/`:

- `isosurface/`: the mesher. It is pure, but imports `bevy` for `Vec3` and `HashMap`.
- `world/`: generator, LOD, culling, edits, saves, foliage, light. Also pure, also imports `bevy`.
- `render/`: a mix of materials, atmosphere (day, weather, fireflies), lights (cave, torches) and the climate map.
- `stream.rs` (1 056 lines): LOD streaming, mesh builds, culling application, felling.
- `demo.rs` (1 673 lines): plugin wiring, loading, editing tools, cursor, saves, the moving window, HUD, menus, debug page, scripted runs. There are about 20 `std::env::var` reads scattered through it.
- `utils/util.rs`: `XYZ`, an iterator nothing uses.

Two names say nothing: `voxel_terrain` is the whole game, and `demo` is the game itself.

## What the books say

- **Gregory, *Game Engine Architecture*, ch. 1.6 (runtime architecture):** layers, with dependencies pointing down only. From the bottom: core and platform, resources, low-level rendering, scene and culling, visual effects, front end (HUD), gameplay foundations (world, streaming), game-specific code. Tools and debug sit beside the stack.
- **Nystrom, *Game Programming Patterns*:**
  - *Double Buffer* and *Update Method* for simulations: a water tick reads last tick's state and writes the next.
  - *Event Queue* and *Observer* to decouple systems: an edit announces "terrain changed here", and both the mesher and the water listen.
  - *Spatial Partition* is what the LOD tree and chunk regions already are.
- **Fiedler, "Fix Your Timestep!":** simulations step on a fixed clock, apart from rendering (Bevy's `FixedUpdate`). Water needs this.
- **Fabian, *Data-Oriented Design*; Acton's talks:** keep the hot data and algorithms in plain arrays and functions, away from the framework. This code already does that (the mesher, generator, LOD and culling are pure and tested). The structure should make that boundary physical.
- **Bevy's own convention:** one plugin per feature, `SystemSet`s for ordering, `States` for loading and playing.

## Proposal (as built): a Cargo workspace, pure crates under a Bevy game

```
atlas/
  Cargo.toml                 workspace + the game binary
  crates/
    voxel/      (no Bevy)    Sample, Material, VoxelBuffer, ISO/S_MAX/CROSSING/RAMP, density ramps,
                             APRON, chunk_stride, crossing_t, sample_gradient
    mesh/       (no Bevy)    flying edges, tables, transition patches, Surface, test maps
                             [later: water sheet mesher, fall ribbons]
    world/      (no Bevy)    flat files: generator, noise, foliage placement, lod (NodeKey,
                             selection and swaps), light (sky light), terrain (the
                             window, CHUNK, STRIDE, brush), edits (EditStore), regions, save
    visibility/ (no Bevy)    atlas-visibility: occlusion (spaces, walk), graph, sight (the sight walk)
    perf/       (no deps)    atlas-perf: counting allocator, OS counters, GPU sidecar, replay format
  src/                       the game (Bevy)
    main.rs, app.rs          plugins assembled, AppState (Loading, Playing), Step sets
    loading.rs               build_world, loading screen, WorldReady
    terrain/                 split out of stream.rs: stream.rs (streaming, build tasks,
                             remeshing), window.rs (window follow)
    visibility/              Culling: cull data per node, the cull pass, hidden parts
    render/
      terrain/               material, textures, climate map
      foliage/               trees, grass, impostor cards
      light/                 lantern, cave fog, torches
      [water/]
    play/                    camera, cursor, tools (brush, dig/build, torches, felling)
    ui.rs                    HUD, menus, debug page
    persist.rs               save and load systems (ECS side of world's regions and save)
    dev/                     config.rs (one Config read once from ATLAS_*: screenshot, view,
                             press, fly, dig, frames), profile.rs, record.rs, replay.rs
  assets/shaders/            terrain/, foliage/ (+ water/)
  examples/                  benches and tools as they are; they use the pure crates
```
The rule from Gregory: `voxel` ← `mesh` ← `world` ← `visibility` ← game. Nothing points up. The `sim` crate planned here was never made (water's simulation goes in `atlas-world`, see "Water"). The pure crates use `bevy_math` (glam, Bevy's own math type, so nothing converts) and `bevy_platform` (its `HashMap`), never `bevy`; `atlas-perf` uses only `libc`.

### Why a workspace rather than folders

- `cargo test -p atlas-mesh` or `-p atlas-world` builds without Bevy, so the mesher's and generator's tests run in seconds instead of waiting on a Bevy link.
- The compiler enforces the layering. Today nothing stops `world/` from reaching into `stream.rs`.
- Water slots in at each layer without touching the others (the plan; see "Water" for where it goes now):
  - simulation in `world/water`;
  - its mesher in `mesh/water`;
  - a `FixedUpdate` plugin listening for terrain changes (a `TerrainChanged` event, not made yet);
  - `render/water`;
  - its state saved through `persist.rs` and the world's save format.

### Smaller fixes along the way

- `Config` (`dev/config.rs`): all `ATLAS_*` variables parsed once, read through `dev::config::config()`. Systems never read the environment.
- `AppState::Loading` / `Playing` replaces `run_if(world_ready)` on every system. `WorldReady { at }` stays, as the time scripted runs count from.
- Named system sets replace the long `.after(...)` chains in `VoxelWorldPlugin::build`: `Step` (`Load`, `Window`, `Act`, `Terrain`, `Show`), chained, in `app.rs`.
- `utils/` deleted, since `XYZ` is unused.
- Docs: `README.md` keeps the overview. `docs/` stayed flat, and the old `architecture.md` was deleted (it described the crate as it was in October; it is in git history).

## How it would be done

Moves only, no behaviour change, one commit per step. Each step must pass `cargo test`, and a screenshot from a fixed `ATLAS_VIEW` must stay pixel-identical (`image_diff`) to one taken before:

1. Workspace skeleton; `voxel` + `mesh` crates moved out (`bevy_math`/`bevy_platform` instead of `bevy` imports).
2. `world` crate.
3. `demo.rs` and `stream.rs` split into the game modules; `Config`, `AppState`, system sets.
4. Shaders regrouped; docs and `CLAUDE.md` updated.

## Water

Water depends on the terrain, and the terrain never on water:

| Layer | Water's part |
|---|---|
| `atlas-voxel` | Nothing of water itself. It holds the one rule both need: where the ground lies between samples (`crossing_t`, `ISO`, `APRON`). The terrain mesher puts its vertices there; water's floors and ceilings must be found with the same function, so they meet the drawn ground to the float. |
| `atlas-world` | `water/`: columns and their layers (open spans, floor to ceiling, found from the window's samples), the depths, the pipe simulation (double-buffered, one step per tick), springs. Pure and tested like the generator. It reads terrain through the window's samples, never writes them. |
| `atlas-mesh` | `water/`: the sheet mesher (a grid per chunk layer) and fall ribbons, from columns and flows. |
| game | `water/` plugin: steps the sim in `FixedUpdate`; listens for terrain changes; uploads height textures. `render/water/` holds the material and `water.wgsl`. Saving goes through `persist`. |

### Keeping water joined to the solid terrain

That is the hard part, and it is four rules:

1. **One definition of ground.** Floors come from `crossing_t` on the vertical edges of the same samples the mesher reads. A test checks that floors match the terrain mesh's vertices to 1/1024 of a unit.
2. **One way for terrain to change.** Every change already goes through `Terrain::set` + `EditStore::record` (brush, loads, window moves). Those calls would also report the changed box (a `TerrainChanged` event in the game; not made yet). Water re-finds the layers of those columns at once, from the samples. Water in what became rock moves up into the layer above, or is lost if there is none. A new opening simply gets flow next tick.
3. **Samples, not meshes.** Water reads the window's samples the moment they change. Terrain meshes are rebuilt a few frames later, on the pool. Water must never wait for, or read, a terrain mesh.
4. **No shared voxel decision.** Water is not stored in the terrain's `Sample` and isn't meshed by the terrain's marching cubes. The shoreline is where the water's sheet goes under the ground, decided by the depth buffer. That is what removed the bumps and bulges of the four earlier attempts (`docs/plans/water.md` §1).

Outside the window water is frozen, kept in world coordinates like the edits, and drawn as it was.
