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

1. every triangle's raw cross product, and a vertex-to-corner table built from
   the index buffer (counted, prefix-summed, filled), with each corner's next
   and previous vertex stored per slot;
2. per vertex, its triangles grouped by union-find over its soft edges. The
   mesh is consistently wound, so the triangle across the edge to a corner's
   next vertex is the one whose previous vertex it is, found as a bitmask over
   the ring;
3. copies written after the welded vertices; corners in a group other than
   the first are pointed at their group's copy.

Counts come first, so the output grows once. The scratch is pooled in
`ExtractionScratch`.

**Departure from the plan.** The plan walked each vertex's ring through the
grid (`FAN` / `CORNER_FAN` tables, quadrant cells, the normal-slot stash),
with no scratch. This builds the same face-pair grouping from the index buffer
instead: far less code, the same semantics, at the cost of pooled scratch of
about 33 bytes per triangle corner. The ring walk remains the way to go if
the scratch or the cost ever matters.

## Cost (`isosurface_bench`, release)

| field | flying edges | + creases | added vertices |
|---|---|---|---|
| sphere 64^3 | 2.61 ms | 3.76 ms (+44%) | 472 of 10584 |
| sphere 32^3 | 0.36 ms | 0.63 ms | 88 |
| box 32^3 | 0.34 ms | 0.52 ms (+52%) | 288 |
| flat slab 32^3 | 0.20 ms | 0.28 ms | 0 |
| noise 32^3 (worst case) | 1.63 ms | 13.0 ms | 90297 |

The plan estimated the crease pass at 1–2× flying edges' emission; it comes
out around 0.45× on the sphere. Two codegen lessons from profiling: an
`extend` over a mapping closure was 6× slower than a plain loop inside this
function, and the inner ring search is branch-free because which candidate
matches is unpredictable.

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
