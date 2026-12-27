---
status: current
updated: 2026-12-27
code: [crates/voxel, assets/world/chunks.yaml]
---

# Voxels: samples, signs, corners

**Check a change with:** `cargo test -p atlas-voxel -p atlas-mesh`.

Everything here is a convention other crates rely on. Getting one wrong usually compiles and draws nothing, or draws inside out.

- **Sign convention:** density `> ISO` is solid, `<= ISO` empty; a case bit is set for an *empty* corner. Faces are wound toward the empty side. Get it backwards and the mesh renders inside-out, which under back-face culling looks like nothing rendering at all.
- **Samples:**
  - A `Sample` is a `u16`: density low byte, `Material` high byte.
  - `S_MAX = 255`, `ISO = 127`, `CROSSING`, `RAMP` are constants in `crates/voxel/src/lib.rs`, not per-job or config values; keep it that way.
  - Writers should produce ramps (`density_from_distance`), not hard steps.
- **Corner index:** `i` = x bit 0, y bit 1, z bit 2 (`VERTEX_POSITIONS`, in `crates/mesh/src/tables.rs`, as is the edge table). Trust `EDGE_VERTEX_INDICES` for edge numbering. Vertical edges are 1, 3, 5, 7, and edges 8–11 run along z. Tables written for Bourke's layout can't be reused unremapped.
- **Sizes** (`crates/voxel/src/size.rs`): `CHUNK` (samples a side, 32 or 64), `VOXEL` (world units from sample to sample) and `LEVELS` come from `assets/world/chunks.yaml` **when the crate is compiled** (`build.rs`), so they are constants and cost nothing. Another file for one build: `ATLAS_CHUNKS=/full/path.yaml`.
  - **Whole numbers count samples, `f32` places are world units.** `units(samples)` and `PER_UNIT` go between; the same number by default, so a mix-up shows only at another voxel size. Run the tests with `voxel_size: 0.5` after touching both.
  - Two exceptions, both in samples with `f32`: a `Terrain`'s local places (`local`, `place` and `hit` convert) and the culling's lines (`culling.md`).
  - What is bound to a distance and not to a level number (shadows, cards, far chunks, grass) goes by `level_as_wide(level)`.
  - Tests that name single samples or places run only at the default sizes (`AS_EVER`).
- **Coordinates:** `Terrain` is window-local; `NodeKey`, `EditStore` and everything drawn are world. Convert at the boundary (cursor ray, brush box, dirty keys).
