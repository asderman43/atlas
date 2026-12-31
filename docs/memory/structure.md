---
status: current
updated: 2026-12-27
code: [Cargo.toml, src/app.rs, src/loading.rs, src/main.rs]
---

# Structure: crates, layers, wiring

**Check a change with:** `cargo test --workspace`; the layering is enforced by the crates.

Reasoning: `docs/design/structure.md`.

## Crates

A Cargo workspace (`docs/design/structure.md`). Dependencies point down only:

- `crates/voxel` (`atlas-voxel`): `Sample`, `VoxelBuffer`, `Material`, `ISO`/`S_MAX`/`CROSSING`/`RAMP`, `density_from_distance`, `APRON`, `chunk_stride`, and `crossing_t` / `sample_gradient`. These are the rules for where the ground lies between samples: anything that must meet the drawn terrain exactly uses them.
- `crates/mesh` (`atlas-mesh`): flying edges, `Masks`, tables, caps (seams), transition patches (out of use), `Surface`, test maps.
- `crates/world` (`atlas-world`): generator, noise, the window (`terrain.rs`, with `brush`), edits, LOD, sky light, foliage placement, regions and saves. The `ecs` feature only adds `Resource` derives.
- `crates/visibility` (`atlas-visibility`, over world): what can be seen. `fan/` (lines from the eye), `words.rs` (what each chunk keeps of its samples for them), `grid.rs`, `crests.rs`, `objects/` (trees and what else stands or hangs: which chunks it touches, and which of it is drawn). The game side is `src/visibility/` (`docs/memory/culling.md`).
- `crates/files` (`atlas-files`, over voxel and world): the YAML files a world is made by, read and written: `generation.rs`, `materials.rs`, `nested.rs`.
- `crates/lab` (`atlas-lab`, a program; `docs/plans/world-lab.md`): the world lab, an egui window over world and files. Nothing uses it, and it isn't in `default-members`: `-p atlas-lab` or `--workspace` builds it. eframe stays at a version that takes the game's winit and image (`Cargo.toml` there), for the lock file is shared.
- `crates/perf` (`atlas-perf`, only `libc`): the counting allocator (`--features perf`), OS counters (`os`: getrusage, `/proc` memory, a per-thread schedstat sampler), the GPU sidecar (`gpu`: `nvidia-smi`), the replay format (`replay`: a recording's frames.csv as a camera path and keys) (`docs/guides/perf-tooling.md`).

Beside them `tools/`: Python tools for making assets, one uv project, a folder for each (`tools/README.md`: `texture_maker`). `scripts/` holds the checks and measurements, plain Python. Tracy's programs go into `tools/bin`, which git leaves out.

`third_party/gpu-allocator` is a crate of others with one change of ours, used by `[patch.crates-io]`: uploads are staged in RAM (`third_party/gpu-allocator/ATLAS.md`). Look at it whenever Bevy is updated: cargo only warns if the patch is no longer used, and the slow frames come back.

The pure crates never use `bevy` or a GUI crate (voxel, mesh, world, files and visibility use `bevy_math`, all but voxel `bevy_platform` too; perf only `libc`). Keep engine types (`Entity`, `Transform`, `Mesh`) out of them.

## The game

- `src/` (`atlas`, the game):
  - `app.rs`: `AtlasPlugin`, all wiring. `AppState` (`Loading`, `Playing`) gates the world's systems. `Update` runs in `Step` sets, chained: `Load`, `Window`, `Act`, `Terrain`, `Show`. A new system goes in the step it belongs to, rather than getting its own `.after()`;
  - `loading.rs`, `persist.rs` (save/load systems; `persist/`: the world folder, old saves, the start), `ui.rs` (HUD, menus, debug page), `dev/` (scripted runs; `console.rs`: the ` dev console, commands as rows of `COMMANDS` run on the `World`, game keys cleared while it is open; `config.rs`: this run's settings, use `dev::config::config()`, never `std::env`; `profile.rs`);
  - `settings/` (where the settings come from: launch options, old variables, `data/config/*.yaml`, key bindings; `docs/memory/play-dev.md`);
  - `terrain/` (`stream.rs`: LOD streaming; `standing.rs`: trees of chunks that aren't there; `window.rs`: the moving window and remeshing);
  - `visibility/` (`Culling`, a resource of its own: each node's cull data, the cull pass `cull_terrain`, the stand-ins seen into; the stream tells it when a node is built or gone and asks it which buried nodes to build; `objects.rs`: which groups of trees the camera sees; `world_tests.rs` and `world_tests/trees.rs` run streaming and culling headless on a world dug into and loaded over);
  - `play/` (`camera`, `cursor`, `tools`);
  - `render/` (`terrain/`, `foliage/`, `light/`; `draw.rs`: the F7 debug draw modes, the terrain/tree/card materials' pipeline key: faces and wire are shader defs and `PolygonMode::Line` in their own pipelines, normal mode leaves the pipelines untouched).

## Wiring and loading

- **Wiring.** `app.rs` registers everything. Edits (`play/tools.rs`) are remeshed by `TerrainLod::remesh`: sources copied, meshes built on the compute pool, a batch installed together by `finish_remeshes` once all are done, one batch in flight. Never block the frame on a mesh.
- **Loading.** `loading.rs` `setup` only starts `build_world` (save, window, textures) on the async pool and shows a progress line; `finish_loading` puts it in place, then `TerrainLod::start_all` streams the terrain in. Systems touching the world run in `AppState::Playing` (`Window`/`Act`/`Show` sets gate on it; `stream_terrain` runs from `TerrainLod` existing, so it streams during loading too). `WorldReady { at }` says since when: scripted timings (screenshot delay, `PRESS`) count from it.

- **Threads.** `main.rs` runs each of the frame's schedules on one thread (`one_thread_a_schedule`): their systems are hundreds of a few microseconds, and handing them out costs more than running them. So a heavy system isn't run beside its neighbours: share its work out itself (`par_iter`, a task on a pool). Drawing still runs beside the game. A schedule added to the frame goes in that list. The pools are sized there too (`task_pools`), and video memory's blocks (`small_blocks`). Why, with numbers: `docs/decisions/2026-12-26-bevy-0-20.md`.

## Where the tests are

- **Tests:** `mesh/tests.rs` checks flying edges: closure (manifold for clean shapes), winding and normals, vertices on grid edges and all used, flat stone and smooth grass, one-hot weights, uniform fields empty, chunk seams (2×2×2 chunks vs the whole field, to 1/1024 of a cell) and sphere accuracy; `world/generator.rs`, `world/lod.rs`, `world/edits.rs`, `world/save.rs`, `world/regions/tests.rs`, `visibility/fan/tests.rs`, `visibility/words.rs`, `visibility/objects/tests.rs`, `src/visibility/world_tests.rs`, `render/foliage/groups.rs`, `world/foliage/tests.rs` and `mesh/transition.rs` test the generator, LOD selection and swaps, window following and moved-window chunk parity, edits, saves, culling, trees and seams. Extend them whenever extraction logic changes.
