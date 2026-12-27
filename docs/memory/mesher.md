---
status: current
updated: 2026-12-27
code: [crates/mesh]
---

# The mesher: flying edges

**Check a change with:** `cargo test -p atlas-mesh`; speed, and the same meshes as before on 140 real chunks, with `cargo run --release -p atlas-mesh --example mesh_speed`.

Reasoning: `docs/design/flying-edges.md`, `docs/design/transvoxel-face-ambiguity.md`. Conventions: `voxel.md`. Seams between LOD levels: `lod-streaming.md`. How fast, and why not faster: `docs/research/mesh-speed.md`; the ways to close seams, timed: `docs/research/seam-alternative.md` (`--example seams`).

## Two ways, one mesh

- **The game builds with `chunk::mesh(buffer, masks, sky, sun)`** (`crates/mesh/src/chunk/`): a `Packed`, the graphics card's format. `terrain_mesh` in `render/terrain/material.rs` only moves it into Bevy's `Mesh`. Buffers of 64³ only.
- **`flying_edges` is the plain way**, to read and to test against: `Packed::of_surface(&mesh_chunk(buffer), light, sun)` is the same mesh, every corner of every triangle to the bit, in the same order; only vertices are numbered otherwise. Change one, change both: `chunk/tests.rs` compares them.
- **How the fast one goes:** `count` (sizes, from the solid bits), `walk` (numbers for cut edges, triangles of cut cells, a layer at a time, from bits alone), `vertices`, `shading` (which are flat; a rock vertex beside other material may be there twice: with its own normal and flat), `light` (sky light, occlusion, sun). The `eight.rs` files need AVX2, BMI and popcnt (`able`); without them their plain twins run, and the tests run both.
- **`Masks`** hold two bits a sample: solid, and solid of a flat-shaded material.
- **`Sky`** (`sky.rs`): sky light within the chunk, spread 64 samples at once, a level a sample or two (`losing`). `atlas_world::light` is its plain twin. What comes in over borders the graphics card adds (`rendering.md`, "Light over the borders"): it repeats `open_mean`, the occlusion below and the caps' corner rule, so change them together.
- **Ambient occlusion** (`occlusion.rs`) takes from a vertex's sky light (normal w) the share of rock in the samples next to it that lies above the plane across its smooth normal: none on flat ground, tilted or not; at most 0.65, and no light stays none. One function of position, normal and solid bits, within the aprons, so chunks of one level agree on a face, and the plain way, the fast one and the caps get the same bytes. The strength goes in with the `Sky` (`Sky::occluding`, 0 unless asked); the game's is by level in `make.rs` `occlusion_of`, gone from level 2.
- **`Sun`** (`sun.rs`): `s`, how much sun reaches a vertex: the land's share (a closure the caller gives, points in the buffer; the game's is `LandCache`, through `BoundsCache`) times that of the chunk's own rock, swept a row at a time. In the low four bits of the second weights' last byte, torch light in the high ones (0 from a build; the card writes it); moss, the channel that was there, is what the other seven leave of 1. Rays leaving the buffer count as lit, so chunks may differ at a border (not yet measured); edited rock outside is the exception, handed in as dark bits (`Sun::shaded`, `window-edits.md`). **A shader does the same after an edit** (`rendering.md`, "Relight"): change the rule here and there together.
- **Caps** (`caps.rs`, `caps/lines.rs`): a chunk's rock closed off on a face, from its own samples alone. `Outline::of` is what a build keeps of a face (bits, and four bytes a vertex: ends, material and `s` in one, sky light; at a crossing both lights are the chunk vertex's), `Outline::cap` the mesh, `wall` that of a chunk all rock. A chunk's mesh and its six caps are a closed body, corner for corner (`a_chunk_and_its_caps_are_closed`); so a cap must cut its cells and place its crossings exactly as the mesher does. Lines run along x where they can, unlike a `Sheet`'s.
- **Patches** (`transition/`): out of use since caps; code and tests kept until the user decides. `packed_patch` is `add_patch` packed; `Packed::light` lights it after.
- `cargo test` builds without optimisation don't show speed; `mesh_speed -- steps` and `-- floor` time the steps and the least possible.

## The plain walk

- **`mesh/`: the mesher.** It is pure, with no ECS: flying-edges marching cubes (`flying_edges.rs`; `docs/design/flying-edges.md`). `flying_edges::mesh(buffer, options)` / `mesh_chunk(buffer)` return a `Surface`: positions, normals, material weights (written into the colour attribute) and indices. Nothing wraps it in ECS.
  - **Masks.** `Masks::of_buffer` (`mesh/masks.rs`): a buffer's solid samples, one `u64` row along x per (y, z) (buffers ≤ `MAX_SIZE` = 64 a side), made once per node build; every set of cells is four rows ANDed: `rock` (eight solid corners), `empty`, `cut`, `open`. The mesher (`mesh_masked`, `mesh_chunk_masked`; `mesh` makes them itself) and the culling (regions, roofs) read the same masks: nothing else binarizes a buffer (`docs/visibility.md`).
  - **Cells.** Cut cells are found per x-row from the masks: a cell is cut unless its eight corner bits agree, walked with `trailing_zeros`. Each emits `TRIANGLE_TABLE`'s triangles for its case, so the table's ambiguity rule is the mesher's.
  - **Vertices.** One welded vertex per cut grid edge (ids kept per slab), at `crossing_t` (linear to `CROSSING`); normal = central-difference gradient (`sample_gradient`) at both ends, interpolated by `t`; one-hot material of the solid end. No snapping: a vertex moves only along its edge, so it is a function of the edge's two samples.
  - **Shading.** `Material::flat_shaded` (stone, deep stone): a triangle whose three corners are all flat-shaded gets its own copies with the face normal; everything else is shared and smooth. `Surface::gradients` keeps the smooth normal beside `normals` for flat corners too: the same at a position whichever triangle asks. `Packed` has it in every vertex, a flat one with its light negative; a cap's is its plane's. The textures' projections are blended by it (`rendering.md`).
  - **Bands.** `flying_edges::mesh_parallel(buffer, masks, options, bands, run)` meshes one buffer in slabs along z at once, on whatever threads `run` (a parallel for, called twice) uses; the result equals `mesh`'s exactly (`bands_mesh_exactly_as_one`). Cut cells are counted per slab by popcount of the masks' rows, bands cut at equal shares of them, at least `BAND_CELLS` (1500) each, so light chunks stay one band. Bands share only the x/y-edge vertices of the plane between them; the join drops a band's lower-plane vertex the band below emitted (as the sequential walk reuses it), works out every band's offset from those planes, then copies each band in parallel. The game doesn't use it (`isosurface_bench` does): `chunk::mesh` on one thread is quicker.
  - **Ownership.** `MeshOptions { owned }` = range of cell bases per axis (`None`: all); `MeshOptions::chunk(size)` owns `APRON..size-APRON`; `chunk_stride(size)` = `size − 2·APRON`. `APRON`, `chunk_stride`, `crossing_t`, `sample_gradient` live in `atlas-voxel`; `case_index` in `flying_edges.rs`. Meshes end exactly on chunk faces. CPU only (no GPU mesher).

## What must stay true

  - A vertex reads only its edge's two samples and their direct neighbours (the gradient). That is what makes chunk seams match: anything that widens that footprint must widen `APRON`.
- **Ambiguous faces:** the triangle table keeps empty corners apart, so solid joins diagonally (see `docs/design/transvoxel-face-ambiguity.md`). Anything that walks face contours has to use the same rule. Where solid joins diagonally two sheets can touch along an edge (non-manifold, still closed and consistently wound); the tests allow that only for noise and the diagonal pair.
  - Flat shading is by material (`Material::flat_shaded`: stone, deep stone): a triangle whose three corners are all flat-shaded gets its own copies with the face normal.
