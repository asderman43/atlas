---
status: current
updated: 2026-12-26
code: [crates/mesh]
---

# The mesher: flying edges

**Check a change with:** `cargo test -p atlas-mesh`; speed with `isosurface_bench` (`docs/guides/commands.md`).

Reasoning: `docs/design/flying-edges.md`, `docs/design/transvoxel-face-ambiguity.md`. Conventions: `voxel.md`. Seams between LOD levels: `lod-streaming.md`.

## The walk

- **`mesh/`: the mesher.** It is pure, with no ECS: flying-edges marching cubes (`flying_edges.rs`, the only mesher since 2026-12-07; `docs/design/flying-edges.md`). `flying_edges::mesh(buffer, options)` / `mesh_chunk(buffer)` return a `Surface`: positions, normals, material weights (written into the colour attribute) and indices. Nothing wraps it in ECS: the game calls it from build tasks.
  - **Masks.** `Masks::of_buffer` (`mesh/masks.rs`): a buffer's solid samples, one `u64` row along x per (y, z) (buffers ≤ `MAX_SIZE` = 64 a side), made once per node build; every set of cells is four rows ANDed: `rock` (eight solid corners), `empty`, `cut`, `open`. The mesher (`mesh_masked`, `mesh_chunk_masked`; `mesh` makes them itself) and the culling (regions, roofs) read the same masks: nothing else binarizes a buffer (`docs/visibility.md`).
  - **Cells.** Cut cells are found per x-row from the masks: a cell is cut unless its eight corner bits agree, walked with `trailing_zeros`. Each emits `TRIANGLE_TABLE`'s triangles for its case, so the table's ambiguity rule is the mesher's.
  - **Vertices.** One welded vertex per cut grid edge (ids kept per slab), at `crossing_t` (linear to `CROSSING`); normal = central-difference gradient (`sample_gradient`) at both ends, interpolated by `t`; one-hot material of the solid end. No snapping: a vertex moves only along its edge, so it is a function of the edge's two samples.
  - **Shading.** `Material::flat_shaded` (stone, deep stone): a triangle whose three corners are all flat-shaded gets its own copies with the face normal; everything else is shared and smooth. `Surface::gradients` keeps the smooth normal beside `normals` for flat corners too: the same at a position whichever triangle asks. The textures' projections are blended by it (`rendering.md`).
  - **Bands.** `flying_edges::mesh_parallel(buffer, masks, options, bands, run)` meshes one buffer in slabs along z at once, on whatever threads `run` (a parallel for, called twice) uses; the result equals `mesh`'s exactly (`bands_mesh_exactly_as_one`). Cut cells are counted per slab by popcount of the masks' rows, bands cut at equal shares of them, at least `BAND_CELLS` (1500) each, so light chunks stay one band. Bands share only the x/y-edge vertices of the plane between them; the join drops a band's lower-plane vertex the band below emitted (as the sequential walk reuses it), works out every band's offset from those planes, then copies each band in parallel. The game uses it only for edit remeshes (`stream::mesh_chunk_on_pool`, compute pool): streaming builds stay one node per task, leaving the compute pool to the frame's systems.
  - **Ownership.** `MeshOptions { owned }` = range of cell bases per axis (`None`: all); `MeshOptions::chunk(size)` owns `APRON..size-APRON`; `chunk_stride(size)` = `size − 2·APRON`. `APRON`, `chunk_stride`, `crossing_t`, `sample_gradient` live in `atlas-voxel`; `case_index` in `flying_edges.rs`. Meshes end exactly on chunk faces. CPU only (no GPU mesher).

## What must stay true

  - A vertex reads only its edge's two samples and their direct neighbours (the gradient). That is what makes chunk seams match: anything that widens that footprint must widen `APRON`.
- **Ambiguous faces:** the triangle table keeps empty corners apart, so solid joins diagonally (see `docs/design/transvoxel-face-ambiguity.md`). Anything that walks face contours has to use the same rule. Where solid joins diagonally two sheets can touch along an edge (non-manifold, still closed and consistently wound); the tests allow that only for noise and the diagonal pair.
  - Flat shading is by material (`Material::flat_shaded`: stone, deep stone): a triangle whose three corners are all flat-shaded gets its own copies with the face normal.
