---
status: current
updated: 2027-01-01
code: [crates/voxel]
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
- **Sizes** (`crates/voxel/src/lib.rs`): `CHUNK = 34` samples a side of a chunk's buffer, `APRON = 2` of them on each side, so 30 cells are owned. `VOXEL = 2` world units between level-0 samples; at level `L` the step is `VOXEL << L`.
- **Coordinates:** two spaces. Places in a buffer or in `Terrain`'s grid are *samples* (window-local in `Terrain`). `NodeKey`, `EditStore`, everything drawn, and what `Terrain`'s `density_at`, `raycast`, `brush` and `brush_fits` take are *world units*. Convert at the boundary (`window-edits.md`, "Coordinates").
