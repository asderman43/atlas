# Dual contouring terrain, column water and textures

*Written 2026-12-03 for branch `dc-terrain`. This replaces the flying-edges and
marching-cubes extractors, and every earlier water model (slab, fill,
diagonal bridge).*

## Goals, from the user

- Enshrouded-inspired voxel terrain, but deliberately low resolution: the
  Ocarina of Time 3D/DS look ([art-direction.md](art-direction.md)).
- Grass and similar materials smooth; stone and mountains sharp.
- Vertices snapped to a 3D grid.
- u16 samples allowed.
- Water fully dynamic, with textured terrain.
- Later: water stylisable like the terrain (first meshed, not raymarched), no
  visible texture repetition, a better grass/dirt blend, meshing on the GPU.
- Then: the water must match the terrain (no rock poking through, no shore
  mismatch), drawn the way Enshrouded draws it (sphere-traced), with good
  waterfalls; finished, not a prototype.

## What Enshrouded actually does (research, 2026-12-03)

The terrain's meshing algorithm is still undisclosed (0.5 m voxels,
polygonised; the 1.0 release added a "brick renderer" for distance). The
water is now documented: Keen Games' GPC 2025 talk on "Wake of the Water"
(Mantler, Stempfle, Koenen) describes it in detail.

- **Simulation: columns, on the CPU.** The world is split into columns, and
  each column into stacked *sections*: blockers (terrain) and fluid. Water
  flows between neighbouring columns' sections through openings, driven by
  height differences, with **velocity** (momentum) and **overpressure** (a
  section under a full one pushes up). Falling water is a *waterfall
  section* recorded in the column that receives it. It runs on the server
  with a priority queue of active chunks (16×16 columns), and is replicated.
- **Rendering: voxelise, then draw.** Columns are voxelised into a sparse
  8-bit SDF brick tree (6³ bricks with a border) and sphere-traced. Bricks
  ease toward their target SDF, with dithering, so changes don't pop.
- **Shading from the field.** The SDF gradient picks the look: waves on
  flat water, slow flow on gentle slopes, white water on steep ones,
  waterfalls. Then a coast-distance page table for shore foam, FBM waves,
  ripples, SSR and caustics.

We follow the simulation and the pipeline (columns → voxelised cells → a
field that eases → shaded by slope). We **mesh** the field instead of
sphere-tracing it: the user found the raymarched look "so fluidy it's almost
impossible to stylize", and wants polygons that match the terrain's.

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

## Water: Enshrouded's columns, sphere-traced and stylised

The first version here was a per-cell cellular automaton drawn by a raymarch.
It worked, but pools crept, U-tubes needed a compression hack, waterfalls
came out as scattered parcels, and the look couldn't be stylised. It is
replaced by the following.

- **Sim (`water/sim.rs`).** Per column, a list of *rooms*: the open spans
  between terrain, read through the mesher's `crossing_t`, so the sim and the
  mesh agree on the ground. Each room holds integer water (`FULL = 1024` per
  cell).
  - **Head.** A room's head is its surface, plus `STIFFNESS` × any excess
    over its capacity: overpressure, which is what lets a U-tube equalise.
  - **Pipes with momentum.** Each room keeps a flux per side.
    `flux = DAMPING · flux + GAIN · Δhead` (only above `MIN_HEAD`), capped
    by half the difference and by the water above the sill. The total is
    scaled so a room can't give more than it has. A dam break crosses the
    tank in under 60 ticks.
  - **Waterfalls.** Water leaving a sill more than half a cell above the
    neighbour's surface is recorded as a waterfall section in the receiving
    column (top, bottom, smoothed rate). It's drawn, not simulated: the water
    lands at once.
  - **Activity.** Only columns that changed, and their neighbours, step. A
    pool goes quiet. Sources top up to their own cell and no higher; edges
    drain; stuck films evaporate.
  - **Edits.** `update_terrain` re-reads a column's rooms and moves each
    room's water to the room that now covers it, pushing any excess up.
- **Voxelise (`water/cells.rs`).** Changed columns are rewritten cell by
  cell: open or not, the level within the cell, the waterfall rate through
  it.
- **Field (`water/render.rs`).** A signed vertical distance to the surface
  per sample, written as terrain-style `Sample`s. The material marks still
  (`Grass`) or falling (`Dirt`) water. Like Enshrouded's bricks, samples
  ease toward their target, by at most `WATER_EASE` density per update, so a
  change ripples in instead of popping.
- **Matching the terrain: a CSG overlap.** The water mesh used to stop
  about a cell into the bank and curl down; wherever the terrain mesh sat
  further out (QEF vertices and the ¼ snap move it up to a quarter cell, the
  water's snap didn't line up with it), rock poked through or the water
  curled visibly. Now water = (below its level) ∩ (open space grown into
  the rock):
  - a dry cell beside standing water takes its value, and so does solid
    rock one cell further in (`SHORE_REACH` = 2), but only through solid
    cells, so it can't leak through a thin wall into a cave;
  - the ground under a pool follows standing water only;
  - rock beside a stream takes its value (the sheet lies against the cliff
    instead of hanging in front), and a cell between streams is closed,
    wet or dry: a thin film on a lip or ledge pool the fall runs over has
    its surface low in its cell, which showed as small holes in the sheet;
  - water touching a stream is marked falling, so a cascade's ledge pools
    and its splash are white water.
  The surface always ends inside rock, the traced hit writes its depth, and
  the shoreline is exactly where the terrain's depth cuts it, whatever the
  terrain mesher did.
- **Volume (`water/volume.rs`).** The field as an `Rg8Unorm` 3D texture,
  one texel per cell, texel centres at cell centres, so the shader samples
  world position `p` at `(p − origin) / dims` (`origin`: the window's, which moves) with hardware trilinear filtering.
  Changed samples are written directly into the GPU texture in the render
  world, one box per 64³ region; going through the asset would re-upload
  all 7 MB. Bricks of 8³ cells are active when the samples their box reads
  (one more each side, clamped like the sampler) are both wet and dry;
  `WaterBricks` keeps the flags and rechecks only bricks near a change. A
  region's mesh (its active bricks' boxes) is rebuilt only when a flag
  flips.
- **Trace (`water.wgsl`), after Enshrouded's brick AABB pass.**
  - Each box draws its back faces, so the camera can be inside one.
  - A fragment marches its own brick only: from where the ray enters it (or
    the camera) to where it leaves, or to the terrain in the depth prepass.
    Entry and exit come from the same slab arithmetic, so neighbouring
    bricks agree to the bit; the brick is a flat vertex attribute, since
    working it out from the position picks a neighbour along an edge.
  - Steps are `|s| / 2`: trilinear values in [-1, 1] change by at most 2
    per cell along an axis, so no step passes through a surface. A minimum
    step (growing with distance) bounds grazing rays; 8 bisections refine.
  - Only an air-to-water crossing counts; a brick that starts in water
    discards. So bricks never draw one surface twice, and a waterfall in
    front of a pool shows both.
  - The hit writes `frag_depth`. Early depth testing is off for the boxes,
    which is why the prepass check comes first.
  - Falling water within `SKIN` (0.6 cells along the ray) behind the
    terrain is drawn on it. A cliff's mesh bulges up to about half a cell
    out of the cells the sim calls open (QEF corners, the snap), so a sheet
    lying against it showed the bumps as holes; now the water runs over
    them. Standing water never is: a shore stays where the terrain cuts it.
  - Under water, after Enshrouded's screen-space pass from the near
    plane: each pixel checks the field where its ray leaves the near plane.
    In water, the march looks for water-to-air crossings: the surface from
    below, shaded with Snell's window (sky inside about 49° of the normal,
    an opaque flat reflection outside), fogged by the water between. An
    overlay, one screen-covering triangle, an opaque instance of the same
    material reading the view's transmission texture, runs in Bevy's
    transmissive pass (after the terrain, before the blended boxes). It
    redraws the terrain those pixels see, fogged by the ray's length
    through water, at the terrain's depth.
  - Because the overlay is transmissive, Bevy copies the opaque scene every
    frame, and the boxes sample that copy: refraction on still water (the
    ground shifted by the ripples, only onto ground that is itself under
    water) and screen-space reflections of the terrain (the reflected ray
    marched against the depth prepass; the sky's gradient where it finds
    nothing). Falling water still blends, so a pool seen through a fall
    shows. A global fog swap was tried
    first; it is wrong at the waterline and for terrain seen up through the
    surface.
  - The camera is kept off a surface by `waterline_margin`: the near
    plane's reach from the camera (its corners, from the projection) plus
    `WATERLINE_CLEARANCE` (0.03 cells, a few 8-bit steps), so no part of
    the near plane comes near the surface at any pitch. Resting in it, rays
    from just below graze the surface, which is level only to 1/127.5 of a
    cell (8-bit samples), and the steps show as blocks.
    It passes through instead, as in most games.
- **Shading (`water.wgsl`).**
  - The normal is the field's gradient: smooth inside a cell, kinked at its
    faces, a slight facet in the terrain's style.
  - Light is three toon bands; still water and the sea sheet carry slow
    smooth swells (2026-12-06). A bobbing triangle lattice (one flat normal
    per triangle) was tried first and dropped the same day: shading on a
    flat surface, it read as tiles and trapezoids.
  - Slope picks the material, after Enshrouded: waves on flat water, flow
    dashes on gentle slopes, white water on steep ones. Falling water gets
    streaks: noise stretched along y, posterised, projected across x and z
    by the sheet's facing (an across direction from the normal tangled into
    a maze; one fixed direction smeared where the sheet faced along it).
  - A wobbling foam band sits where the depth prepass says the ground is just
    under the surface.
  - The sun glints, hard-edged, on swell slopes turned just so.
- **Costs.** Building the field for the whole world takes 21 ms (only cells
  near water are sampled) and the brick flags 4 ms, at startup. An update
  (voxelise, field, uploads, boxes) takes 1–3 ms every 0.1 s while water
  moves. The trace runs at the display rate (120 Hz) on an RTX 3050 laptop.
- **Before this:** the field was meshed by `dual::mesh` at twice the terrain
  snap. It was faceted and stylisable, but could never match the terrain
  exactly: two meshes, two lattices.

**The sim on the GPU (`water/gpu.rs`, `sim.wgsl`).** It is built, behind
**V**, and off by default.
- **Passes.** Three passes over every room: sources, flow, apply. Whole
  units move through atomic deltas, so water is conserved exactly.
- **Waterfalls.** One per receiving room.
- **Authority.** `WaterSim` stays the authority. The GPU tick uploads it
  after any edit (a revision counter), and reads rooms and falls back every
  tick.
- **Tests.** Conservation and settling, agreement with the CPU tick on a
  ledge waterfall, and edits between ticks.
- **Cost.** On this world it is slower: 1.3 ms per tick against 0.1 ms
  mean and 0.9 ms worst on the CPU, which only steps the 700–900 active
  columns. Nearly all of that is the readback round trip, and editing, the
  HUD and the renderer need the water on the CPU every tick. Enshrouded
  keeps its sim on the CPU too.
- **Where it would pay.** A much larger world, where the active set is no
  longer small, or keeping the water on the GPU end to end (voxelise and build the field
  there too), so nothing comes back.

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
  - For a few chunks after an edit that is a win, so edits use the GPU
    (M toggles it).
  - The whole world (16 chunks) is still faster on the CPU's threads:
    13 ms against 24 ms one chunk at a time. Startup and snap changes go to
    the CPU.
  - Batching or pipelining chunks would close that gap.
- **Caveat.** A chunk that falls back to the CPU sits next to chunks meshed
  on the GPU. Where the two disagree in the last bit, a boundary vertex can
  differ. Only pathological fields overflow.

## Open

- Streaming, LOD and persistence.
- GPU meshing in batches (one submit for many chunks).
- The water's voxelise and field steps still run in the frame (1–3 ms
  every 0.1 s, sampling spread over the compute threads).
- Reflections of what is off screen (they fall back to the sky), and of
  water in water: the scene copy holds only opaque things.
- GPU water end to end (no readback), if the world grows.
- Waterfalls can be 3–4 cells wide where a sheet spills along an edge.
- Manifold DMC, if the pinches ever matter.
