---
status: current
updated: 2026-12-25
code: [crates/voxel]
verified: 54c28c28d43d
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
- **Coordinates:** `Terrain` is window-local; `NodeKey`, `EditStore` and everything drawn are world. Convert at the boundary (cursor ray, brush box, dirty keys).
