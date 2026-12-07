# Dual contouring terrain and textures

*Written 2026-12-03 for branch `dc-terrain`. This replaces the flying-edges and
marching-cubes extractors.*

## Goals, from the user

- Enshrouded-inspired voxel terrain, but deliberately low resolution: the
  Ocarina of Time 3D/DS look ([art-direction.md](art-direction.md)).
- Grass and similar materials smooth; stone and mountains sharp.
- Vertices snapped to a 3D grid.
- u16 samples allowed.
- Textured terrain.
- Later: no visible texture repetition, a better grass/dirt blend, meshing
  on the GPU.

## Terrain: why dual marching cubes

| Candidate | Why not, or why |
|---|---|
| Plain dual contouring (Ju 2002) | One vertex per cell: non-manifold in ambiguous cells, and needs extra care |
| Manifold DC (Schaefer 2007) | Its octree clustering is overkill for 64³ chunks; we take its per-component vertex idea |
| Cubical marching squares | Fiddly, and no gain here |
| Surface nets | Right for smooth materials, but no sharp features |
| **Dual MC (Nielson 2004) + QEF** | **One vertex per MC patch.** It reuses our existing table and its ambiguity rule, is manifold except for rare pinches, and seams are easy |

Choices made while building, with the measurement that drove each:

- **Normals from the empty sample's central-difference gradient.**
  - The cell's own trilinear gradient needs no apron, but it can't see a box
    corner whose cell holds one solid sample: the QEF put that corner 0.49
    cells off.
  - Lerping both samples' central differences gave 0.34.
  - The empty sample's gradient alone gives 0.12. The cost is an apron of 2.
- **Stone bias 0.002.** At 0.02 the regulariser pulled corners 0.15 off.
- **Snapping lattice offset by ⅛.** Vertices never sit on a cell face and never
  coincide across cells. The price is at most half a slot diagonal (≈ 0.22) of
  corner error.
- **Keep collinear slivers.** Dropping zero-area triangles after snapping
  opened holes. Only triangles with coincident corners are dropped, and their
  other two edges cancel.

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
  - Four variants per material: the array has `MATERIALS × VARIANTS` = 16
    layers (`render/textures.rs`).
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

## Meshing on the GPU (`isosurface/gpu.rs`, `dual.wgsl`)

The mesher ported to a compute shader, line for line where it matters.

- **Passes.**
  - **`place`** runs one thread per cell. It writes the cell's patch
    vertices at a slot from an atomic counter.
  - **`quads`** runs one thread per owned edge per axis. Smooth corners index
    patch vertices. Sharp corners are copied once per triangle with the face
    normal.
- **Readback.** Read the counters first, then only the used ranges. The CPU
  keeps the vertices the triangles use.
- **Fallback.** The output buffers are fixed in size. A chunk that overflows
  them (the worst-case noise) is meshed on the CPU.
- **Parity.** WGSL division and `sqrt` aren't correctly rounded. That moved
  crossings that sit exactly on a snap boundary into the next slot (4% of
  triangles). One FMA correction step (`div`, `sqrt_cr`) fixes it.
  - Snapped, the GPU and CPU agree: the test allows 0.5% for the odd
    near-tie, and sees fewer.
  - Unsnapped stone can differ more, where the QEF's eigenvalue truncation
    is near its threshold: the compiler may fuse multiply-adds.
- **Where it pays.** RTX 3050, release, per world chunk: 2.5 ms against
  5.0 ms on the CPU, and 1.1 against 2.5. About half the GPU's time is the
  submit-and-wait round trip, not compute.
  - For a few chunks after an edit that is a win; the demo still meshes
    on the CPU, since the readback blocked the frame.
  - The whole world (16 chunks) is still faster on the CPU's threads:
    13 ms against 24 ms one chunk at a time. Startup and snap changes go to
    the CPU.
  - Batching or pipelining chunks would close that gap.
- **Caveat.** A chunk that falls back to the CPU sits next to chunks meshed
  on the GPU. Where the two disagree in the last bit, a boundary vertex can
  differ. Only pathological fields overflow.

## Open

- GPU meshing in batches (one submit for many chunks).
- Manifold DMC, if the pinches ever matter.
