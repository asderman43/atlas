---
status: built
updated: 2026-12-12
now: docs/memory/mesher.md
---

# Flying-edges terrain and textures

*The terrain mesher since 2026-12-07 (`crates/mesh/src/flying_edges.rs`).
It replaced dual marching cubes, which this file described from 2026-12-03
(as `dual-contouring.md`); see "History" at the end.*

## Goals, from the user

- Enshrouded-inspired voxel terrain, but deliberately low resolution: the
  Ocarina of Time 3D/DS look ([art-direction.md](art-direction.md)).
- Grass and similar materials smooth; stone reads as facets.
- u16 samples allowed.
- Textured terrain.
- No visible texture repetition, a clean grass/dirt blend.

## Terrain: marching cubes, walked the flying-edges way

After Schroeder, Maynard & Geveci, *Flying Edges* (2015): the field is read
one x-row at a time, and only cells a surface can be in are visited.

- **Rows as bitmasks.** A row of solid bits is one `u64` (a buffer is at most
  `MAX_SIZE` = 64 samples a side). A row of cells reads four sample rows; a
  cell is cut unless its eight corner bits agree, so a row's cut cells are
  the set bits of one mask, walked with `trailing_zeros`. That is the paper's
  trim (skip to the first and past the last crossing) taken to every gap.
- **Triangles.** Each cut cell emits `TRIANGLE_TABLE`'s triangles for its
  case (bit `i` set when corner `i` is empty). The table keeps empty corners
  apart, so solid joins diagonally
  ([transvoxel-face-ambiguity.md](transvoxel-face-ambiguity.md)). The mesh is
  closed and wound toward the empty side; where solid joins diagonally two
  sheets may touch along an edge (the tests allow that for noise and the
  diagonal pair only).
- **Vertices.** One per cut grid edge, shared by the cells around it (a
  welded mesh; ids kept per slab of cells). It sits where the density crosses
  `CROSSING` (ISO + 0.5) on the edge, linearly (`crossing_t`). Its normal is
  the density gradient: central differences at the edge's two samples
  (`sample_gradient`), interpolated by the same `t`. Its material is the
  solid end's, as a one-hot blend weight.
- **Shading.** `Material::flat_shaded` materials (stone, deep stone) are
  emitted once per triangle with the face normal where all three corners are
  flat-shaded, so rock reads as facets and grass stays smooth.
- **No snapping.** A vertex only ever moves along its edge, so where it lies
  is a pure function of the edge's two samples.
- **Chunks.** `MeshOptions { owned }` is the range of cell bases meshed;
  `MeshOptions::chunk(size)` owns `APRON..size-APRON` (`APRON` = 2: one sample
  for the far corner of the last cell, one more for the central differences
  there), and `mesh_chunk(buffer)` meshes with it. Buffers laid out at
  `chunk_stride(size)` = `size − 2·APRON` tile space exactly, and a vertex two
  chunks share is computed from the same samples in both; meshes end exactly
  on their chunk faces. `chunks_mesh_seamlessly` checks a 2×2×2 grid against
  the whole field to 1/1024 of a cell.
- **Cost.** About 4× faster than dual marching cubes was on the CPU at the
  same triangle count. It runs on the CPU only.

## Terrain textures

The complaints were that grass repeated visibly, and that grass and dirt
blended into mud.

- **Height maps.** Every layer's alpha is a height: blade tips and pebbles
  high, stone joints low.
- **Height blending.** Per material `h = height + weight`. Every material
  within `BLEND_DEPTH` of the tallest is mixed, in proportion. Where grass
  meets dirt the taller texel wins, so tufts stand over earth with no brown
  smear.
- **Grass on slopes.** Grass gives way to dirt on steep ground, at a
  threshold made ragged with noise, and through the same height blend. This
  replaces the old "grass-fringed dirt" side layer.
- **Anti-tiling (patches).** Offsets alone (Quilez's technique 3, the first
  attempt) still repeated: the same 32×32 picture, only shifted. Now:
  - Four variants per material: the array has `MATERIALS × VARIANTS`
    layers (`render/terrain/textures.rs`).
  - The ground is cut into patches `PATCH` = 0.8 repeats across (1.3 left a correlation peak at one repeat in mid-range views). Their
    borders are warped by a slow noise and jagged per texel, so no straight
    seam lines up.
  - Each patch hashes (integer PCG; `fract(sin)` breaks down at large
    coordinates) to a variant, one of 8 orientations (4 quarter turns ×
    mirror) and a whole-texel offset. Everything stays on the texel grid,
    so pixel art keeps its squares across patch borders.
  - The gradients are oriented along with the coordinates, so mip
    selection matches and there's no seam at a border.
- **Macro variation.** Two rotated octaves of noise give broad patches
  lighter and darker, and drift grass toward dry yellow.

## History

- Before 2026-12-03 the terrain was meshed by marching cubes and an earlier
  flying-edges extractor (`isosurface-extractor.md` and `chunks.md`
  described them; removed, in git history).
- 2026-12-03 to 2026-12-07: dual marching cubes (Nielson 2004), one vertex
  per marching-cubes patch placed by a QEF for sharp materials, snapped to a
  lattice, with a compute-shader port. It was dropped on 2026-12-07 for
  this mesher; the code is in git history before commit "Drop dual
  contouring".
