# Hard edges: crease splitting by face pairs

*Implemented on branch `terrain-creases` (2026-10-19). Option C of the hard/soft
edges discussion. The original design is `docs/hard-edges-plan.md` in git
history; this is how it was actually built.*

## What it does

Flying edges' welded mesh gets hard edges where it should have them. A mesh
edge is **hard** when the two triangles sharing it face more than
`CREASE_ANGLE` (40°, a constant in `isosurface/mod.rs`) apart. Around each
vertex, its triangles fall into groups joined across soft edges. A vertex with
more than one group gets one copy per group, and each copy's normal is the
area-weighted average of its group's faces. Every other vertex stays welded,
with its gradient normal.

Each edge is decided once and the same way from both ends: the test reads
only the two triangles' raw cross products and is symmetric in them
(`is_hard`, no square root). A zero-area triangle is never part of a hard edge.

`extract_with` runs it for `Method::FlyingEdges`. `flying_edges::extract_into`
is still the welded mesh. Marching cubes is already all hard.

## How (`isosurface/crease.rs`)

On the finished welded mesh, three passes:

1. a vertex-to-corner table built from the index buffer (counted,
   prefix-summed, filled). Per ring slot it stores the corner, that
   triangle's next and previous vertex, and its raw cross product, copied in
   once while walking the triangles in order;
2. per vertex, its triangles grouped across soft edges. The mesh is
   consistently wound, so the triangle across the edge to a corner's next
   vertex is the one whose previous vertex it is: found with one lookup by
   vertex number (a vertex-indexed slot table, stamped with the ring's vertex
   so it never needs clearing). A ring with no hard edge is one group at once
   (almost every vertex on real terrain). Otherwise the ring is walked
   triangle to triangle and cut at its hard edges: closed, starting just after
   a hard edge; open (the buffer's boundary), from its one end. A ring that
   isn't one cycle or one chain falls back to union-find;
3. per split vertex: copies written after the welded vertices, normals summed
   straight into them, and the vertex's corners pointed at its copies.

Counts come first, so the output grows once. The scratch is pooled in
`ExtractionScratch`.

**Departure from the plan.** The plan walked each vertex's ring through the
grid (`FAN` / `CORNER_FAN` tables, quadrant cells, the normal-slot stash),
with no scratch. This builds the same face-pair grouping from the index buffer
instead: far less code, the same semantics, at the cost of pooled scratch of
about 40 bytes per triangle corner. The ring walk remains the way to go if
the scratch or the cost ever matters.

## Cost (`isosurface_bench`, release)

| field | flying edges | + creases | added vertices |
|---|---|---|---|
| sphere 64^3 | 2.58 ms | 3.26 ms (+26%) | 472 of 10584 |
| sphere 32^3 | 0.36 ms | 0.51 ms | 88 |
| box 32^3 | 0.35 ms | 0.45 ms (+29%) | 288 |
| flat slab 32^3 | 0.19 ms | 0.24 ms | 0 |
| noise 32^3 (worst case) | 1.64 ms | 9.6 ms | 90297 |

The plan estimated the crease pass at 1–2× flying edges' emission; it comes
out around 0.26× on the sphere.

**What the profiling found** (no `perf` here; `Instant` instrumentation):
- an `extend` over a mapping closure was 6× slower than a plain indexed loop
  inside this function;
- finding the triangle across an edge by vertex number, instead of searching
  the ring, made the search O(1) (noise 13.0 → 11.8 ms);
- the real cost was **memory**: a vertex's triangles come from cells rows
  apart, so reading their faces jumped around the mesh. Copying each face into
  its ring slots once, while walking triangles in order, turned those reads
  sequential (noise → 10.4 ms, sphere's crease share 1.14 → 0.88 ms);
- grouping by walking each ring and cutting it at hard edges, with the
  no-hard-edge fast path, instead of union-find (noise → 9.6 ms, sphere's
  crease share → 0.68 ms);
- what's left on noise is inherent to it: half of all edges are hard at
  random, and the output triples, 45k → 135k vertices, all of which has to be
  written. Real terrain splits a few percent of its vertices. Left on the
  table: threading over vertex ranges; deciding creases during flying edges'
  own emission, where neighbours sit at fixed grid offsets in row order (the
  original plan's ring walk through the grid), for locality.

All of it bit-identical to the first version (every position, normal and
index of nine fields compared).

## How it looks (`cargo run --example creases`)

Box, sphere and a cliff, each welded / creased / marching cubes.
`CREASES_SHOTS=<dir>` saves views and exits.

- **Box:** crisp edges on the bevels; welded is rounded.
- **Cliff:** the plateau's rim and the cliff's corners turn hard; welded is a
  soft blob.
- **Limit (the plan's R1):** marching cubes can't place a vertex on a crease,
  so a 90° edge comes out as a 45° bevel, and curved surfaces show
  face-to-face angles up to about 55° from the staircase. A few false creases
  appear on the sphere and at the cliff's foot. No single angle creases boxes
  and keeps every curve smooth; 40° is the compromise.

## Tests (`crease.rs`)

- `split_matches_the_reference`: against a brute-force splitter sharing no
  code but the hard test, on four fields at 20–89°.
- `box_creases`: below 35° the box's edge vertices split in two and its
  corners in four, exactly as the original design predicted; above 60° nothing
  splits.
- `splitting_moves_nothing_and_leaves_nothing_unused`, `flat_box_faces_have_exact_normals`.
- The existing cross-validation runs through `extract`, so it covers creased
  output too.

## Open

- Threading: the passes are serial; the per-vertex work in pass 2 is
  independent and would split by vertex ranges.
- Chunk borders: rings are open there, so creases can differ across a seam
  until chunks have an apron (as the gradient normals already do).
