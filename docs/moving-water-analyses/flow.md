# Flow, detachment and waterfalls, topology

Angle: flow routing, detachment and waterfalls, topology. Numbers come from
`hive/flow_tables.py`, which parses `tables.rs` (TRIANGLE_TABLE, EDGE_VERTEX_INDICES). Run it with
`python3 flow_tables.py`. "Cases" are the table's empty-bit index.

## 0. Facts computed from the table (certain)

- **Empty components per case**, joined by cube edges (6-connectivity of empty samples). Case histogram:
  0 comps: 1 (case 0), 1: 167, 2: 78, 3: 8 (22, 41, 73, 97, 104, 134, 146, 148),
  4: 2 (105, 150). So **88 cases have two or more disjoint empty regions in one cell**.
- **Isolated single-corner pockets** (an empty corner whose 3 edge-neighbours in the cell are all solid):
  they occur in 90 cases, 128 pockets in all. In 8 of those cases the pocket is the cell's only empty corner
  (the 8 one-bit cases). In the other 82 it shares the cell with another empty region.
- **No triangle spans two empty components** (0 of 820 triangles). Every sheet belongs to exactly one empty
  component, and every cut edge has exactly one empty end. So **each terrain vertex has a well-defined "own"
  empty sample**: the empty end of its edge.
- **One component can carry more than one sheet**: cases 126, 189, 219 and 231 (the complements of the
  body-diagonal pairs 129, 66, 36, 24). Case 126 (the user's "inverse g") is one empty ring {1,2,3,4,5,6}
  with two caps, triangles (0,3,8) round solid corner 0 and (5,6,10) round solid corner 7.
- Winding: on every triangle the normal points toward its own edges' empty ends (0 wrong of 820, checked at
  t=0.5). Note that a check against the cell's empty *centroid* gives 56 false "wrong" hits in the
  multi-component cases. Don't use centroids for anything.
- **Face-diagonal pinches** (two diagonal empty corners on a face, the other two solid): 120 cases have at
  least one. The table keeps the two apart, so the face is watertight between them.
- **Down-facing triangles**: 175 cases have a triangle with n_y < −0.3 (t=0.5). In 110 of those the same
  cell also has a triangle with n_y > +0.3, so **lips can lie inside a cell**, not only on cell faces.
- **Edge-offset extrusion is safe**: I moved every vertex halfway from its crossing toward its empty end,
  for all 254 non-trivial cases with 40 random sets of t each. **0 of 32 800 triangles flipped.**

Main consequence: with empties-apart, the topology of the MC empty space is exactly the 6-connected graph
of empty samples. A grid edge with both ends empty is never crossed by the surface, and an edge with one
solid end is crossed exactly once. **Water that lives on empty samples and moves only along uncut grid
edges has the same topology as the drawn terrain by construction.** That one fact settles most of the
edge cases below.

## 1. Case g: case 129 (corners 0 and 7 empty, rest solid), water at 7

Configuration: two pockets, {0} and {7}. Triangles: (0,8,3) round corner 0 and (5,10,6) round corner 7.

- Pocket 7's openings are only on its own side. Faces +x, +y, +z each hold a small triangle of empty around
  corner 7. The three cube edges at corner 7 are 5 (5-7), 6 (7-6) and 10 (3-7): each is cut, and its empty
  end segment runs into the cell's 3 edge-neighbours across those edges. Corner 7 is shared with the
  (+1,+1,+1) corner-neighbour. Pocket 7 never touches faces −x, −y or −z.
- Pocket 0 mirrors it: faces −x, −y, −z, edges 0, 3, 8, and the (−1,−1,−1) corner-neighbour.
- **Water at 7 cannot get to 0 through this cell.** No grid edge of the cell joins them: the empty sample
  graph inside the cell is two isolated nodes. Water at 7 reaches 0 only if a path of empty samples runs
  outside the cell (6-connected, through neighbour cells), and then it gets there by flowing along that path.
- **What makes water "pour from 0" today.** The existing sim (`water/sim.rs`) counts a cell as one
  container: `open` means "any corner empty", and moves go cell to cell across faces. Water entering cell 129
  from above (pocket 7, through +y) goes Falling, and the cell below counts as open (pocket 0 opens into it
  through −y), so the water falls on. **It drains out of pocket 0: water crosses rock through a body
  diagonal.** The same thing happens through every face-diagonal pinch. A wall of solid samples joined only
  diagonally (a 45°, 1-sample wall) is watertight in the terrain mesh, but the cell sim leaks through it. 88
  cases conflate disjoint regions this way.
- **Ruling (judgement, high confidence, question for the user):** "pour from (0,0,0)" is the cell-sim
  artefact, not physics. Recommend: no. Water at corner 7 wets pocket 7's sheet only, the vertices on edges
  5, 6 and 10. Pocket 0 gets water only when flow reaches sample 0 along empty grid edges. If the user wants
  seepage through thin rock as a feature, it should be an explicit, slow rule ("seep through one solid
  sample"), not a side effect of the cell partition.
- **Generalisation (certain):** per-vertex wetness = water at its edge's empty end. That answers "which
  triangles belong to the wet corner" for all 256 cases, including the 4 multi-sheet cases and the 88
  multi-component ones, with no component bookkeeping at all.

## 2. Inverse g: case 126 (only 0 and 7 solid), water "at 7"

Corner 7 is solid, so the water can't be *at* 7. It is on the empty samples above it, in the cell above. In
that cell, the lower cell's corner 7 is corner 5, and the case there is "all empty except 5": a small
up-facing cap. Solid sample 7 is a free-standing nub, an octahedron-like blob across its 8 cells. Its top 4
facets face up and its bottom 4 face down. In cell 126 the cap (5,6,10) has n_y = −0.577 at t=0.5.

What happens on the grid, with a sample sim (§3):

1. The source sits at sample 7+Y. The sample below it is solid, so it spreads to its 4 horizontal
   neighbours.
2. Each of those has an empty sample below (for example corner 6 = (0,1,1)), so it falls.
3. Falling sample 6 has solid 7 as a horizontal neighbour (edge 6 is cut), so the film coats the nub's side
   there.
4. Below that, sample 4 = (0,0,1) has no solid neighbour, so the water is free-falling.

### Detachment

- **Definition.** A film triangle *adheres* while its normal has n_y ≥ −K. Suggested K ≈ 0.2 to 0.3, a
  judgement call: slight overhangs still hold water. A **lip** is a triangle edge (u,v) between a wet
  adhering triangle A and a triangle B with n_y < −K. B can be in the same cell (110 cases make that
  possible) or across a cell face. For a face edge, B is in the neighbour cell, computed from that cell's 8
  samples: deterministic, needs no stored state, and APRON 2 covers it at chunk edges. Water leaves the
  surface at the lip. On the nub, the lip is the equator loop: the vertices on the horizontal cut edges
  through sample 7's plane, between the n_y > 0 and n_y < 0 facets.
- **Lip polyline.** Chain the lip edges by their shared vertices. Vertices are welded terrain vertices,
  global and seam-consistent, so a lip is a polyline (open, or closed round a nub). Use the *water*
  positions (offset vertices) as the top of the curtain, so the curtain meets the film exactly.
- **Down** is straight −y, from the user's "90 degrees".
- **Momentum (question for the user).** At a convex floor-to-wall edge (n_y 1 → 0), physics would throw a
  strong flow off the edge. The film model instead runs down the wall, and the wall film already looks like
  a curtain hugging the rock. Recommend: walls keep the film and only overhangs detach. Optionally, detach
  also at convex turns when the level is high (≥ full − 1), with the curtain pushed off by the film
  thickness.

### Where the curtain ends

Cast one ray straight down from each lip vertex. Walk the column of cells containing the vertex's xz,
starting at the lip's cell. A lip vertex lies on a cell face, and possibly on a cell edge, so test every cell
whose xz closure contains it and keep the highest hit. In each cell, rebuild that cell's triangles from its 8
samples with the same `crossing_t` and intersect the ray. The first hit is the landing; raise it by the film
thickness interpolated at the hit, so the curtain meets the film below.

- **Local and robust.** It reads one cell at a time, gives the same answer from any chunk, and can't pass
  through rock: every solid region is bounded by triangles in the cells it occupies.
- **Uneven landings.** A curtain segment whose two ends land at different heights would leave a gap or
  pierce a ledge. Bisect the segment (max depth about 3) until neighbouring landings differ by ≤ 0.25 cell.
  The bottom edge of each sub-quad then follows its own landings.
- **Lands on a slope:** the curtain ends on the triangle, and the film there comes from the sim. The landing
  sample is "falling, solid below", which counts as full (as `Falling` does today) and spreads. Optional
  splash or foam at the landing line.
- **Lands on water:** there are no pools yet, so this means landing on a wet film. It is covered by the
  "+ film thickness" above.
- **Into a pocket or cave:** the ray only travels through empty space, so it lands on the cave floor. The
  sim reaches the same place along the empty column.
- **Never lands:** water exists only in the window, whose bottom is the band floor. When the column leaves
  the sim domain, or passes MAX_FALL (for example 64 cells, a judgement call), end the curtain there with a
  fade or mist. Never search LOD nodes.
- **Lands on another lip** (stacked overhangs): the film on the ledge's tip comes from the sim, and that
  ledge's own lip hangs a new curtain. The rule recurses with nothing extra.

### Mismatch between the curtain and the sim column

The sim falls along sample column b, the empty end of the lip vertex's edge. The curtain hangs at the lip's
fractional position, less than one cell away. A ray straight down column b's grid line would land exactly on
the first cut vertical edge (purely from the grid, no triangle test), but it leaves the lip. Keep the curtain
at the lip with the per-cell ray: it matches what the eye sees. The sim keeps deciding where water goes next.
Where they disagree (a ledge tip sticking out between columns a and b), the sim's falling sample beside the
ledge wets the ledge's side face, so it still reads right.

### Orphan falls

Some free-falling columns hang from no lip: a source placed in air, or a drip under a ceiling (the sample
above is solid, through a cut vertical edge). Draw these as a per-column fallback (a vertical ribbon or cross
quad at the sample's xz, width set by the level), from the ceiling vertex or the source down to the same
landing ray. A drip has **no film on the ceiling** (§4).

## 3. Flow routing on the grid

- **State:** water per *empty sample*: `Source | Falling | Flowing(level)`, exactly the existing enum. This
  makes |water grid| = |terrain grid|, as the user asked. Solid samples hold nothing: an edit that makes a
  wet sample solid deletes its water, sources included, as `ground_changed` does now.
- **Moves:** only along grid edges with both ends empty (uncut). This is the only rule consistent with the
  table (§0), and it removes all 88 leak cases.
  - **Down:** if s−Y is empty, s's water falls into it (`Falling`, full).
  - **Sideways:** otherwise (s−Y is solid, or a source) spread to the empty 4-neighbours at level −1. Seek
    the nearest drop within SEEK, as `drop_distance` does.
  - **Up:** never.
- **Port:** the existing sim carries over 1:1. Replace `open(cell)` (any corner empty) with
  `empty(sample)`, and the cell neighbours with sample neighbours. Jacobi ticks, `dirs` caching, `wake` and
  `ground_changed` are unchanged.
- **Slopes:** a slope becomes a staircase on the samples: spread, fall 1, spread. That moves water downhill
  with no gradient maths. The drawn film is smooth because it follows the MC triangles, not the stairs.
- **Conservation:** none, Minecraft-like, as the user already chose: sources are infinite and flowing water
  is a function of sources and ground, receding when a source goes. Two sources never make a third. Keep it.
  Conservation would need volumes per pocket and breaks with the "no settled pools" scope.
- **Amount to film thickness.** Per vertex, take the water at its edge's empty end:
  h = H_MIN + (H_MAX − H_MIN)·level/full, for example 0.06 to 0.3 cell, with full (source or falling) =
  H_MAX. Apply it **along the vertex's grid edge toward the empty end**, not along the normal:
  p_w = p + e·min(h / max(|n·e|, 0.25), 0.9·(1 − t_empty_side)).
  - The vertex never reaches its empty sample, so the water mesh keeps the cell's case: a valid surface with
    no flips (§0), and never inside rock.
  - It is a function of the edge's samples plus one water value, so chunk and cell seams are exact, just
    like the terrain's.
  - It moves welded vertices, so flat-shaded stone gets no cracks. Use the smooth gradient normal for water
    shading.
- **Shoreline:** in a wet triangle, a dry vertex (w = 0) is pushed slightly *into* the rock (offset −ε along
  its edge), so the film's edge dives under the terrain. The result is a clean intersection line with no
  z-fighting. Draw only triangles with at least one wet vertex.
- **Adhesion by vertex kind**, set by its edge. This is grid data, independent of t.
  - **Floor vertex** (vertical edge, empty end above): full h.
  - **Ceiling vertex** (vertical edge, empty end below: edges 1, 3, 5, 7 with the lower corner empty):
    always −ε, never a film.
  - **Wall vertex** (horizontal edge): full h if its sample is Falling (water running down a wall);
    otherwise a reduced h·0.5 (a meniscus on the stream's bank). This is a judgement call: without the
    reduction, flowing water coats walls a full sample high.
- **Flow direction** per water vertex (for texture scroll):
  f = normalize(a·(g − (g·n)n) + b·∇level). g is −Y and n is the smooth normal. ∇level is the
  sim level difference to the 4 horizontal neighbours (drops count −1, as `flow()` does now), projected onto
  the tangent plane. On flat ground the gravity term is 0 and the level gradient drives it (radial from the
  source, or toward the seek drop). On curtains, f = −Y.
- **Curtain amount:** width = lip length (where the film is wet), so it needs no separate width. Thickness,
  opacity and foam scale with the lip vertices' level. A curtain is one two-sided quad strip, shaded thicker
  at higher level. Orphan ribbons: width 0.3 to 0.8 cell by level.

## 4. Edge cases

For each case: what happens, what would go wrong, and the rule. **C** = certain, **J** = judgement call,
**Q** = question for the user.

1. **Peak or ridge (single-sample peak, ridge line).** The source above the peak has solid below, so it
   spreads 4 ways. `drop_distance` is equal on all sides, so all 4 directions get water: it splits. The film
   follows each facet and the flow vector follows gravity on each. **C.** A ridge splits into two sheets.
2. **V-groove.** Neighbouring streams meet. `rule` takes the max level, so they merge into one stream and
   the level runs on from the max. Optional (**J**): thicken by inflow count (+1 level per extra wet
   upstream neighbour, capped at full) so merged streams look fuller. It is non-conserving anyway.
3. **Flat plateau.** No drop within SEEK, so the water spreads in all directions up to `spread` samples. The
   level drops by 1 per sample, so the film tapers and ends at the −ε shoreline. Flow = ∇level, radial.
   **C.** If the plateau edge is more than SEEK away, the water stops short of it. That is Minecraft's
   behaviour; raise SEEK if it looks wrong (**J**).
4. **Against a wall.** A flowing sample next to solid has a horizontal cut edge, which gets a wall vertex
   with reduced h (meniscus). Falling samples next to a wall give a full film down the wall. Without the
   reduction, a stream would coat the bank a whole sample high (**J**, see §3).
5. **1-high tunnel (floor and ceiling at the same sample).** The naive per-vertex rule would film the
   ceiling too. The ceiling-vertex rule (−ε) keeps it on the floor only. **C** (needed).
6. **Cave ceiling drip.** A source just under rock, with the sample below empty, falls at once. The ceiling
   vertex gets no film and there is no lip, so it is an orphan ribbon from the ceiling vertex to the landing
   ray. The rock can't produce water on its own (no seepage) unless the user wants drip sources (**Q**).
7. **Overhang underside reached from a wall.** The film on the wall reaches triangles with n_y < −K, so it
   detaches there and becomes a curtain. Water never runs across the underside. **C.**
8. **Single nub (case 126 below, single solid sample).** The film runs on the upper facets. The lip is the
   closed equator loop, so a closed tube of curtain falls, small (about 1 cell across). Fine, or draw it as
   a drip ribbon when the lip loop is shorter than about 1.5 cells (**J**).
9. **Through a 1-sample hole (empty column through a floor).** The sim falls through it, since it is
   6-connected. The hole's walls are vertical, so the film hugs the shaft. At the shaft's bottom the
   triangles turn into a cave ceiling (n_y < −K), giving a lip ring and a curtain into the cave. **C.** A
   hole connected only diagonally is closed in the mesh and in the sample graph, so no flow. **C**
   (consistent).
10. **Diagonal 1-sample wall or pinch (120 face cases, 88 cell cases).** Watertight in the sample sim. The
    cell sim leaks (§1). **C.** This is the reason to move to the sample sim.
11. **Closed pocket (pocket 7 of case 129 with no outside path).** A source placed there stays put and the
    water spreads inside the pocket only. **C.**
12. **Narrow slot (two walls one empty sample apart).** Both walls' films come from the same sample, along
    opposite edges. Each is clamped inside its own edge segment (≤ 0.9 of its empty part), so they can't
    cross. **C.**
13. **Chunk borders.** The sim runs on the whole window (one grid, as now), and vertices are functions of
    edge samples plus the water at the empty end, so seams are exact. **C.** Lip tests read the neighbour
    cell (inside APRON 2), and landing rays walk the window grid. With one water mesh per window (as now),
    nothing is owned per chunk. If meshes later go per chunk, a curtain is owned by its lip's cell.
14. **Edits mid-flow.**
    - Water in a sample that turns solid is deleted (sources too). A dig wakes the area round it
      (`ground_changed`).
    - A curtain depends on every cell in its fall column, so an edit anywhere under a lip changes its
      landing. With one mesh per window, rebuild the water mesh on any water or ground change in the window.
    - If meshes go per chunk: dirty every lip whose stored landing span crosses the edit box. **C/J.**
15. **Window moves and LOD.** Water exists only in the window (level-0 samples). It stops at the window's
    sim boundary (outside counts as not empty), and it re-settles after a move, as now.
    - Curtains reaching the window bottom are cut with a fade.
    - Coarse nodes show no water. A future far-water pass would need a coarse sim; out of scope. **Q:**
      should rivers seen from afar exist?
    - Visible artefact: streams end in a wall at the window edge. Treat the window edge as a sink (drop the
      water silently), not a wall (**J**).
16. **Landing from a curtain.** The sim's landing sample is Falling with solid below. It counts as full
    (like `Falling` today) and spreads. The curtain's bottom meets the film there (+h). Splash or foam ring
    optional (**J**).
17. **Curtain that ends partly on a ledge.** Bisect the lip segment until its landings agree (§2). The part
    over the ledge lands on it, the rest falls on. Where the ledge tip pokes between columns a and b, the
    sim's water wets the ledge side. **J**, accept.
18. **Down-facing and up-facing triangles in the same cell (110 cases).** The lip lies inside the cell. Lip
    detection must look at triangle adjacency, not per cell face. **C.**
19. **Flat-shaded stone.** Offsetting the welded vertex leaves no cracks. Water normals come from
    `sample_gradient` (smooth), not from the stone's flat normals. **C.**
20. **Thin film z-fighting at the taper.** Dry vertices at −ε (into the rock) give a crisp line. Wet vertices
    are always ≥ H_MIN, about 0.06 cell, well above depth precision at play distances. **C.**
21. **Water sample next to solid on all 4 sides and below (a 1-sample cup).** It can't spread. A source
    there just sits as a film on the cup's walls and floor. **C.** There are no pools yet, so this is the
    closest thing to one.
22. **Source in mid-air** (cursor placed it in open space). It falls at once, as an orphan ribbon, to the
    first ground below. **C.**

## 5. Recommended rule set

1. **Water on empty samples.** One byte per sample in bricks (`Water` as now). Solid samples never hold
   water.
2. **Move only along uncut grid edges** (both ends empty). Fall if the sample below is empty, else spread
   to empty 4-neighbours at level −1 with Minecraft's SEEK toward drops. Sources are infinite and nothing is
   conserved. This is the existing sim's logic with cells swapped for samples: it is topologically exact
   against the MC mesh, which fixes the diagonal leaks (88 cell cases, 120 face pinches).
3. **Film = the terrain's own triangles**, emitted for every triangle with at least one wet vertex. Each
   vertex offset along its own grid edge toward its empty end by h(level)/|n·e|, clamped to 0.9 of the
   empty part of the edge (0 flips in 32 800 trials). Dry vertices at −ε. Per-vertex kind: floor full h,
   wall h if Falling else ½h, ceiling −ε.
4. **Lips** are edges between a wet adhering triangle (n_y ≥ −K, K ≈ 0.25) and a triangle with n_y < −K, in
   the same cell or across a face. Chain them into polylines along welded vertices.
5. **Curtains** hang straight down (−y) from the lip's water vertices to the first terrain hit. The hit is
   found by walking cells down the column and intersecting each cell's own MC triangles. Raise it by the
   film thickness there, bisect segments with uneven landings, and stop at the window bottom or MAX_FALL
   with a fade.
6. **Orphan falls** (free-falling sim columns with no lip above: drips, sources in air) get a vertical
   ribbon from the ceiling vertex or the source down to the same landing.
7. **Flow vector** = gravity projected onto the tangent plane + the sim's level gradient (curtains −Y),
   for texture scrolling.
8. **One water mesh per window**, rebuilt on water or ground change. The window is the sim domain, LOD
   nodes have no water, and the window edge is a sink.

### Questions for the user

- **Q1 (case g):** confirm that water must NOT pass from corner 7 to corner 0 through rock. The current
  cell sim does pass it, which is the "pours from (0,0,0)" behaviour. Recommend the sample sim, which
  doesn't.
- **Q2:** should fast flows detach at convex floor-to-wall edges (momentum), or only at overhangs? Recommend
  only at overhangs.
- **Q3:** wall film next to flowing water: a reduced meniscus (recommended), or none?
- **Q4:** drips or seepage from cave ceilings, and far water on LOD nodes: wanted later?
