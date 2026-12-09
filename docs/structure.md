# Project structure (proposal, 2026-12-09, not agreed yet)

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

## Proposal: a Cargo workspace, pure crates under a Bevy game

```
atlas/
  Cargo.toml                 workspace + the game binary
  crates/
    voxel/      (no Bevy)    Sample, Material, VoxelBuffer, ISO/S_MAX/RAMP, density ramps,
                             chunk and node coordinates (CHUNK, STRIDE, APRON, NodeKey), EditStore
    mesh/       (no Bevy)    flying edges, tables, skirts, Surface, test maps
                             [later: water sheet mesher, fall ribbons]
    world/      (no Bevy)    gen/ (noise, shape, climate, biomes, formations), foliage placement,
                             lod selection and swaps, occlusion, sky light, the Window,
                             persist/ (regions, save format)
    sim/        (no Bevy)    [later: water: columns and virtual pipes (docs/water-plan.md),
                             double-buffered, stepped per tick; reads terrain through a small trait]
  src/                       the game (Bevy)
    main.rs, app.rs          plugins assembled, AppState (Loading, Playing), system sets
    loading.rs               build_world, loading screen
    terrain/                 split out of stream.rs: streaming, build tasks, culling, remeshing,
                             window follow, the edit -> TerrainChanged event
    render/
      terrain/               material, textures, climate map
      foliage/               trees, grass, impostor cards
      sky/                   sky dome, daylight, weather, precipitation, fireflies
      light/                 lantern, cave fog, torches
      [water/]
    play/                    tools (brush, dig/build, torches, felling), cursor, animals, camera
    ui/                      HUD, menus, debug page
    persist.rs               save and load systems (ECS side of world::persist)
    dev/                     one DevConfig read once from ATLAS_*: screenshot, view, press, fly,
                             dig, frames; profile layer
  assets/shaders/            terrain/, foliage/, sky/, weather/ (+ water/)
  examples/                  benches and tools as they are; they use the pure crates
```

The rule from Gregory: `voxel` ← `mesh` ← `world` ← `sim` ← game. Nothing points up. The pure crates use `glam` directly (it is Bevy's own math type, so nothing converts) and `hashbrown`.

### Why a workspace rather than folders

- `cargo test -p atlas-mesh` or `-p atlas-world` builds without Bevy, so the mesher's and generator's tests run in seconds instead of waiting on a Bevy link.
- The compiler enforces the layering. Today nothing stops `world/` from reaching into `stream.rs`.
- Water slots in at each layer without touching the others:
  - simulation in `sim/water`;
  - its mesher in `mesh/water`;
  - a `FixedUpdate` plugin listening for `TerrainChanged`;
  - `render/water`;
  - its state saved through `persist`.

### Smaller fixes along the way

- `DevConfig`: all `ATLAS_*` variables parsed once into one resource. Systems read the resource, not the environment.
- `AppState::Loading` / `Playing` replaces `WorldReady` + `run_if(world_ready)` on every system.
- Named system sets (Input → Edit → Stream → Cull → Render prep) replace the long `.after(...)` chains in `VoxelWorldPlugin::build`.
- `utils/` deleted, since `XYZ` is unused.
- Docs: `README.md` keeps the overview, `docs/` is grouped the same way (`docs/terrain/`, `docs/render/`...), and `docs/architecture.md` is rewritten from this plan (it still describes the crate as it was in October).

## How it would be done

Moves only, no behaviour change, one commit per step. Each step must pass `cargo test`, and a screenshot from a fixed `ATLAS_VIEW` must stay pixel-identical (`image_diff`) to one taken before:

1. Workspace skeleton; `voxel` + `mesh` crates moved out (glam/hashbrown instead of bevy imports).
2. `world` crate.
3. `demo.rs` and `stream.rs` split into the game modules; `DevConfig`, `AppState`, system sets.
4. Shaders regrouped; docs and `CLAUDE.md` updated.

## Questions

1. Workspace of crates (recommended), or the same layout as plain folders in one crate (simpler, but no Bevy-free tests and no enforced layering)?
2. Crate names: `atlas-voxel`, `atlas-mesh`, `atlas-world`, `atlas-sim`, and `atlas` for the game?
3. Should `sim/` exist now, empty, or only once water is designed?
