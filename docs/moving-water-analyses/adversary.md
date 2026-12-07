# Adversarial review: water as an extruded film on MC faces (data model, rendering)

Script: `adv/t.py` (parses `TRIANGLE_TABLE`, midpoint vertices). Facts it computed:
- 820 triangles over 256 cases. **0 triangles touch more than one empty component** (every
  triangle's three cut edges have their empty ends in one edge-connected group of empty corners).
- Cases by number of empty components: 0:1, 1:167, 2:78, 3:8, 4:2.
- 346 of 820 triangles face down (n.y < -0.3 at midpoint vertices), in 175 cases; 128 are steep
  (|n.y| <= 0.3). With real `crossing_t` positions those counts shift: orientation is value-dependent.
- Case 129 (corners 0 and 7 empty, the user's "g"): triangles `[0,8,3]` (around corner 0, faces
  down-ish, toward 0) and `[5,10,6]` (around corner 7, faces up-ish). Two components {0}, {7}.
- Case 126 (inverse: 0 and 7 solid): `[0,3,8]` (tip of corner 0, faces up) and `[5,6,10]` (tip of
  corner 7, faces down); one empty component {1..6}.
- `crossing_t` with `CROSSING = 127.5` and u8 densities is strictly inside (0,1):
  t >= 0.5/128 ~ 0.004 from either end. A vertex is never exactly on a sample.

## 0. The rule that makes most edge cases go away (certain)

Every terrain vertex lies on a cut grid edge with exactly one **empty** end sample `e(v)`.
Define the film at vertex level, not corner-of-cell level:

    offset(v)   = thickness(w[e(v)], class(v)) along the vertex's smooth (gradient) normal
    class(v)    = FLOOR   if the edge is vertical and e is the upper end   (solid below e)
                  WALL    if the edge is horizontal
                  CEILING if the edge is vertical and e is the lower end   (solid above e)
    triangle drawn iff at least one vertex is wet and not every vertex is CEILING

Consequences:
- **No double films.** A triangle belongs to one empty component (verified, 0/820), and each
  vertex to one sample. Two corners' water never stacks on one triangle; at most it is
  interpolated across it.
- **No film through thin walls.** Water at an empty sample only wets vertices whose empty end is
  that sample, i.e. its own side of the wall. The other side's vertices have a different `e`.
- **Seams are free.** offset(v) reads `w` at one of the edge's two samples and the normal the
  terrain already uses (gradient, +-1). Footprint = terrain's footprint. `APRON = 2` holds as long
  as any smoothing of `w` (for thickness or flow) reaches at most +-1 sample past the edge's ends.
  Anything wider (e.g. blurring w over 2 samples for a smoother edge) needs `APRON = 3`, which
  moves every chunk layout: forbid it.
- **The user's case g (129).** Water at 7 sits on `[5,10,6]` (FLOOR-ish). Corner 0's pocket is a
  different component: nothing joins them inside the cell, by the table's own rule. Water reaches
  0 only by a lattice path through neighbour cells. See decision Q1: making water appear at 0
  "because the cell is open" means water passes through rock as drawn (the current branch's
  cell sim does exactly this: a cell is open unless all eight corners are solid).
- **The inverse (126).** Water at corners 1..6 wets the tip `[0,3,8]` round solid corner 0 (faces
  up: film). The tip round 7 (`[5,6,10]`) is all CEILING vertices: never filmed. Water at 3, 5 or 6
  with solid 7 above and nothing solid below falls (section 1, "ceiling").
- **Flow lattice must be 6-connected on samples.** Empty samples joined by a grid edge are exactly
  the table's "empty corners connected by cube edges". Any diagonal flow step (Minecraft-style
  8-neighbour, or the cell sim's open-cell rule) leaks through diagonal solid seals the mesh draws
  closed.

## 1. Ways to break it (severity H/M/L, fix)

| # | Configuration | What goes wrong | Sev | Fix |
|---|---|---|---|---|
| 1 | Film edge: wet vertex next to a dry one; naive thickness 0 at dry | Triangle meets terrain at the dry vertex: z-fighting wedge along every wet boundary | H | Dry vertices of a drawn triangle keep `MIN_OFFSET` (~0.04 cell) and alpha 0; alpha fades across the triangle |
| 2 | Tiny amounts (w=1) everywhere on a slope | offset ~0 => shimmer at distance even with reverse-Z f32 depth (grazing angles) | M | Clamp offset >= MIN_OFFSET; plus a view-space bias in the vertex shader (move toward camera by ~1e-4 x distance). Never depth-bias alone: Bevy's depth bias is per-pipeline and slope-dependent, hard to tune for both curtains and films |
| 3 | Stream in a V or U channel, w at the bottom row samples | Banks' WALL vertices of wet samples get film: water "climbs" the bank by up to a cell; surface follows the V instead of being flat across | H (looks) | WALL thickness/alpha scaled by w (full only near full w); or, for w above a threshold, draw a flat level surface instead (the current branch's `mesh.rs` clips a level surface to the MC triangles). Q2 |
| 4 | Vertical cliff with water on the lip | Water must run down the face as a film (WALL vertices) or detach. Pure film rule: a 1-cell-wide stripe on the face, ends where the wet samples end | M | Wet samples flowing down a wall stay wet (sim: a sample beside a wall whose down neighbour is empty is "clinging" if the wall continues); else curtain. Q3 |
| 5 | Overhang underside (CEILING vertices), water arriving from the side | Film on a ceiling: water upside down | H | Never film CEILING vertices (class is topological: sign of 2 samples, no thresholds). Water at a sample with no solid below and no wet sample below is FALLING: curtain |
| 6 | Classify by triangle normal instead (n.y < k) | Triangle orientation moves with `crossing_t`; an edit nudging one density flips a triangle across k: film blinks on/off | M | Use vertex class (edge axis + which end is empty), as above. Signs only change on real edits |
| 7 | Falling water in open air | Wet sample with no cut incident edge: no terrain triangles to extrude. Film can't represent it at all | H (missing feature) | Store `w` at air samples too (falling state); each chunk draws a curtain segment per falling sample over its own cell span, so a long fall crosses chunk seams with local footprint only (never ray-cast down to the landing in the mesher) |
| 8 | Curtain placement | Which plane? A sample column has no face; a cross of two quads looks like a 2004 tree | M | Curtain hangs from the film's outer boundary: the edge between the last FLOOR/WALL wet vertex and the lip; extruded straight down per falling sample below it. Width = the lip segment. Q3 |
| 9 | Amount changes each tick (20 Hz) | offset steps every 50 ms: visible pumping, edges popping triangle by triangle | M | Upload w_prev and w_cur per vertex, lerp by tick phase in the vertex shader; alpha fade per vertex for appearing triangles. Quantize thickness to few levels (e.g. 4) so most ticks change nothing |
| 10 | Sharp flat-shaded stone (knife ridge, concave crease) | Offset is along the smooth gradient normal; a facet whose face normal is >90 deg from the vertex normal gets film pushed *into* rock: holes/z-fight on that facet | M | Cap offset at ~0.3 cell; for flat-shaded triangles test dot(face n, vertex n) per vertex on CPU and push along face n when < 0.3 (breaks welding only on those facets, film there gets its own copies, like stone). Low priority |
| 11 | Gradient ~0 (thin features, saddles) | Normal undefined: film coincides with terrain | L | Fall back to the sum of incident face normals; check the mesher's own fallback and copy it |
| 12 | Narrow slot (gap < 2 x offset), both walls wet, same component | Two films cross; parts end up inside the opposite rock (hidden) and double-blend in the gap | L | Cap offset at 0.3 cell; accept |
| 13 | Concave corner, offset films of two walls | Overlap strip blends twice (darker line) | L | Accept; or opaque-ish water (alpha >= 0.8) |
| 14 | Saddle faces / cases with 2-4 components (88 cases) | Can water "jump" between connections when one sample changes? | none | Table rule is fixed by signs (no asymptotic decider): topology changes only when a sample crosses ISO, i.e. an edit. Water amounts never change terrain topology. Certain |
| 15 | Case 129 pocket at corner 0 reached from below | Water at sample 0 sees `[0,8,3]` facing toward 0 = CEILING-ish vertices (edge 3 is vertical: 0 empty below 2 solid => CEILING; edges 0, 8 horizontal => WALL) | L | Mixed triangle: drawn only through its WALL vertices; fine |
| 16 | LOD: film built from level-0 triangles, terrain drawn at a coarse level | Film floats above or sinks into the coarse surface (coarse surface can be off by a full coarse cell) | H if water drawn on coarse nodes | Draw water on level-0 nodes only (window + ring), Q5 |
| 17 | Window edge | Water sim lives in the window; ring chunks are level 0 but outside the sim | M | Water mesh only for window chunks, or sim with a 1-chunk dry margin; water stops at the window edge (it already does on the branch) |
| 18 | Water under a building edit (sample becomes solid with w > 0) | Water inside rock; its vertices vanish, film gone, but `w` survives and reappears on dig | M | Invariant `w > 0 => density <= ISO`; edits clear w (or push it to empty neighbours if conserved). Q4 |
| 19 | Culling | Water entity per chunk not on the culling scheme: drawn through caves; or put on `CULLED_LAYER` wrongly | L | Water only in window chunks: draw unculled (depth test hides it). If culled, give it its own parts per space; never touch terrain parts' `RenderLayers`/`Visibility` |
| 20 | Shadows | Film casts shadow on the terrain 0.05 below it: acne / dark film | M | `NotShadowCaster`; receive shadows yes |
| 21 | Transparency sorting | Bevy sorts Blend entities by entity centre, not triangles; a curtain in front of a film in the same mesh sorts wrong | M | Separate entities for films and curtains per chunk; depth test on, depth write off; accept within-mesh order errors (films rarely overlap themselves). Alpha high (0.7-0.85) hides the rest |
| 22 | Under-water view, camera inside a curtain | Single-sided quads vanish from behind | L | `cull_mode: None` on water |

## 2. Data model

- **Where w lives.** Separate from `Sample` (the u16 density+material stays): the memory note
  `world-plan.md` already records the user's decision "s and w in separate buffers", with
  `W_MAX`/`W_ISO` as constants. Packing w into Sample would grow every LOD buffer (all nodes, all
  levels) for water that only exists in the window.
  - Sim: dense `u8` per sample over the window (4x2x4 chunks: ~244x124x244 = 7.4 MB). Random
    access, cache-friendly, no apron copies (chunk meshers read it directly: seams trivially agree).
  - Per-chunk 64^3 copies (if meshing from chunk buffers off-thread): 262 KB each, 8.4 MB for 32.
    Prefer a snapshot of only the wet bricks.
  - Persistence/outside the window: sparse 16^3 bricks keyed like `EditStore` (4 KB each, most
    absent).
- **One byte:** state in high bits (source / flowing / falling), level in low bits. Moving water
  only needs ~8 levels (the branch's `water_spread` = 7).
- **Empty vs solid.** Water is stored only at empty samples (d <= ISO). Water does not change
  density; terrain mesh and colliders ignore it. A sample with d = 126 is empty, its surface
  vertices sit ~at it: film fine.
- **Edits.** Dig: densities fall, more samples empty, sim gets `ground_changed` over the brush
  box, water flows in next ticks. Build: samples turning solid lose their w (Minecraft: water is a
  function of sources, so nothing is "lost"). A source inside the build box is removed (or kept,
  Q4). Ramps (`density_from_distance`) move vertices without changing signs: film follows, no sim
  change needed unless a sign changed, so trigger the sim on sign changes only.
- **Saves.** If water stays non-conserved (Minecraft, as on the branch): save only sources
  (a list of world samples, like torches) and re-settle on load. Saving full w per chunk as a
  third plane in regions bumps `VERSION` and buys nothing for moving water. Q6.
- **Seams/apron.** Mesher needs w at the edge's empty end (+-0) and, for flow direction or
  smoothed thickness, at its 6 neighbours (+-1). Within `APRON = 2`. Curtain segments: the falling
  sample and the one below (landing splash): +-1. Hard limit: +-1 beyond edge ends.
- **LOD.** Water on level-0 window chunks only. Coarse nodes: nothing, or later a baked flat
  "river ribbon" from the generator (rivers that are generated, not simulated). Q5.

## 3. Rendering (2004 style)

- **Film UVs.** A globally integrable flow coordinate exists on slopes: `v = -y * k` (height), so
  scrolling `v` moves texture downhill everywhere with no seams. `u` = world x or z picked by the
  dominant horizontal normal axis (blend the two projections over 45 deg to hide the switch).
  On near-flat film (|n.y| > 0.9) height gives no direction: use world (x,z) rotated to the sim's
  flow vector. Per-vertex rotated UVs + time scrolling distort without bound where flow varies
  (stretching grows with time); the cheap fix is the two-phase flowmap (two fetches, offsets
  reset every period, crossfaded): one extra texture fetch, still "2004/2010". Recommend: height-v
  on slopes, two-phase flowmap on flats, both from one vertex attribute (flow dir in tangent plane).
- **Curtain UVs.** `u` along the lip (world horizontal distance), `v = y + speed*t`: integrable,
  seamless across chunks and segments. Speed faster than films.
- **What the branch already has** (`water/render.rs`): world-space UVs with `v` along flow, one
  UV transform scrolled on the material. One global transform cannot scroll different directions
  per stream: needs per-vertex direction, so a custom shader (small `ExtendedMaterial` or
  `Material` with a vertex stage) is unavoidable for films.
- **Normals.** Film: terrain smooth normal + a scrolling normal/bump from the same texture.
  Curtains: horizontal outward normal. Fake specular; no reflections/refraction.
- **Offset vs depth bias.** Offset geometry (MIN_OFFSET) for correctness at film edges; tiny
  view-space push in the shader for distance. Depth bias alone is not enough (1 above).
- **Transparency.** `AlphaMode::Blend`, depth write off, two-sided, no shadow casting, fog on
  (standard material path handles it). Not in the depth prepass (else SSAO/fog treat it as ground).

## 4. Performance

- Terrain meshes are GPU-only (`RENDER_WORLD`): the CPU no longer has terrain vertices to reuse.
  The water mesher recomputes the cells it needs from samples (`case_index`, `crossing_t`,
  `sample_gradient`), as the branch's `mesh.rs` already does. Cost scales with wet cells, not the
  chunk: walk wet samples, collect their 8 incident cells (dedupe), emit only triangles with a vertex
  whose `e` is wet. Terrain chunk meshing is 0.7-1.4 ms for 64^3 (README); a stream of a few
  thousand wet samples is ~10-20 k cells: well under 1 ms per tick on a pool thread.
- GPU alternative (draw each window chunk's terrain mesh a second time with a water shader that
  reads a 3D w texture and offsets/discards): no CPU remesh, but needs the empty end per vertex
  (1 bit + axis from position; fragile at large coordinates since t can be 0.004) and redraws all
  window terrain triangles (~1-2 M) every frame for water that covers ~1% of them. Reject.
- Remesh per tick: only chunks whose wet set changed (sim returns changed samples: map to the
  chunks whose edges read them, +-1). Upload per chunk mesh (new handle via `replace_mesh`,
  Aabb!). With w_prev/w_cur in vertex attributes the shader interpolates, so 20 Hz remeshing looks
  continuous. Triangles that start/stop being wet at a tick appear with alpha 0 at w_prev = 0.
- Never block the frame: mesh on the compute pool, install a batch per tick (like
  `finish_remeshes`).

## 5. Decisions for the user

Q1. **Lattice of water.** Water on samples, flowing only along grid edges between empty samples
    (exactly the mesh's connectivity: case 129's corner 0 gets water only via a real path)
    / on cells (as the branch's sim: a cell is open unless all 8 corners solid, so water crosses
    diagonal seals the mesh draws closed, the user's "pour from (0,0,0)")?
    Recommend: samples, 6-connected. The cell rule is what makes 7-to-0 possible, and it is the
    leak.

Q2. **Deep water.** Film everywhere (water follows the ground, never flat across a stream)
    / film below a level, flat level surface above (the branch's clipped surface for pools and
    deep streams) / film only, cap thickness at 0.3 cell and accept?
    Recommend: film for thin moving water, flat surface once w is high; "moving water for now"
    means film only in this iteration, with WALL vertices faded by w so banks don't climb.

Q3. **Water at a drop.** Detach at the lip into a vertical curtain (the user's 90 deg waterfall)
    / cling to vertical walls as a film and detach only under overhangs (CEILING vertices)
    / both: cling on walls steeper than vertical never, detach at any wall?
    Recommend: cling down walls (WALL vertices continue the film), detach only where the next
    sample down is empty with nothing solid beside it to cling to and at CEILING vertices.

Q4. **Building into water.** Delete it (sources too; Minecraft) / push it to empty neighbours
    (conserving) / refuse the build?
    Recommend: delete flowing water, keep sources only if still empty, else delete.

Q5. **Far water.** Level-0 window chunks only (water ends ~90-120 units out) / also a baked
    coarse ribbon on LOD nodes / nothing ever?
    Recommend: window only now.

Q6. **Saving.** Sources only, re-settle on load / full w per chunk in region files / not saved
    (branch today)?
    Recommend: sources only (save v15), since moving water is a function of sources.

Q7. **Look.** Translucent blend (sorting artifacts, depth-write off) / near-opaque (alpha 0.85,
    few artifacts) / alpha-tested dithered like trees (no sorting, works with prepass)?
    Recommend: blend, alpha ~0.8; dither is an option if sorting bites.
