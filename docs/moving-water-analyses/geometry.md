# Geometry inside one cell and across cell seams: water as a film on MC faces

The numbers come from the real `TRIANGLE_TABLE`, parsed by `hive/geom.py` (and `hive/g2.py`).
Corner and case notation is the table's: corner i = x bit0, y bit1, z bit2, and case bit i is set when corner i is EMPTY.
Cell = 1 unit. "Certain" means proven or computed. "Judgement" means a design call or a question for the user.

## 0. Facts computed from the table (certain)

- There are 820 triangles over the 256 cases. Winding is correct for all of them: a trilinear check found 0 normals pointing at the solid side.
- **Each triangle maps to exactly one empty component.** The empty component is the set of empty corners joined by cube edges. Exceptions over all 256 cases: 0.
- **Each terrain vertex has exactly one empty end and one solid end.** A vertex sits on a cut grid edge, which has one sample on each side. This holds globally, not just per cell: the 4 cells round a grid edge all see the same pair of samples. So "the sample that owns the vertex" is unique and shared by every cell and chunk.
- How many distinct empty samples feed one triangle: 1 for 128 triangles, 2 for 384, 3 for 308. So 85% of triangles blend water from 2 or 3 samples. A film defined per vertex is a smooth interpolation, not per-sample blocks.
- Ownership by the solid end instead: 336 of 820 triangles touch more than one solid component, counting solid connected by cube edges only. The table joins solid diagonally, so solid "components" are only well defined with face and body diagonals counted.
- Topology, from 300 random binary 5^3 grids meshed with the table:
  - 0 mesh edges are used by more than 2 triangles.
  - 0 interior vertices have more than one triangle fan.
  - So the mesh is topologically manifold. The "two sheets touching" in CLAUDE.md is only geometric (see 4).
- **MC with an arbitrary t per edge never self-intersects inside a cell.** Tested over 20 000 random cases with random t in (0.01, 0.99) on each edge: 0 intersecting triangle pairs. This is the basis of the recommended offset (2.3).
- Face-normal n.y at t = 0.5 takes these values: ±1 (14 each), ±0.905 (4), ±0.894 (8), ±0.707 (56), ±0.577 (248), ±0.447 (8), ±0.302 (8), 0 (128).
- **128 triangles are exactly vertical at t = 0.5.** Any floor/ceiling threshold placed at n.y = 0 will flicker under density noise.

## 1. Which triangles belong to a wet corner

### 1.1 Rule A: water only at EMPTY samples (recommended, certain to be well posed)

- Vertex v on edge (e, s) with e empty and s solid: `w(v) = w[e]`.
- A triangle is wet if any of its 3 vertices has w > 0.
- Its thickness is interpolated from the 3 vertex values.
- The triangle's empty component holds every e involved, because the three e's are in one component. So a triangle never mixes water from samples that rock separates.
- What one empty sample e covers: every triangle with a vertex on one of e's up to 6 cut grid edges. That is the "cup" of rock round the air sample:
  - floor vertex: edge down to solid;
  - wall vertices: horizontal edges;
  - ceiling vertex: edge up to solid.
- Water lives where it physically is (in air). The sim and the mesh agree on one lattice. A solid sample never carries water.
- **The sim must use 6-connectivity between empty samples.** The table keeps empties apart, so two empty samples diagonal across a face are separated by a rock sheet. Water moved diagonally by an 18- or 26-neighbour sim would appear on the far side of a rock wall. Certain.
- The user's case g: case 129, empties at 0 = (0,0,0) and 7 = (1,1,1).
  - The two corners are separate components. Triangle (5,10,6) round corner 7 has n = (+.577, +.577, +.577): a 55-degree up-facing facet, so it holds film. Triangle (0,8,3) round corner 0 has n = −(.577, .577, .577), facing down.
  - Water at 7 does not appear at 0 inside this cell: rock is in between. It reaches 0 only if the sim routes it there through other cells.
  - If it does reach 0, 0's vertices (edges 0, 3, 8) face down. So water at 0 is a curtain, not a film (section 3).
  - So the user's "it should also pour from (0,0,0)" holds only through the sim, never by geometry alone. Judgement / question: does the user agree?

### 1.2 Rule B: water at SOLID samples, meaning a film over that rock sample's surface

- Vertex v on edge (e, s): `w(v) = w[s]`. Per vertex this is still unique and seam-safe.
- This is the user's inverse example: case 126, solid only at 0 and 7, water at solid 7.
  - Triangle (5,6,10) round solid 7 has n = (−.577, −.577, −.577): the underside of a rock tip. Film can't hold, so it sheds as the user's 90-degree fall.
  - In the cell above, where sample 7 is that cell's corner 5, the facets round it face up, so they hold film: "film on top, fall off the underside".
- Problems:
  - A buried solid sample (no empty neighbour) can hold water that has no surface, so the water is invisible. The sim would need "water only on surface solid samples", and that set changes under every edit.
  - Falling water is in air, so the sim would have to move water between solid samples (films) and empty samples (falls). That gives two kinds of storage.
  - Per triangle the owner is ambiguous: see the 336 triangles in section 0.
  - The user's "water above a drawn triangle" picture is what Rule A gives anyway. Water at the empty sample above the rock's top owns the floor vertex.

### 1.3 Both A and B

- A vertex could then get water from both ends. It would need max() or a sum, which double-counts and breaks conservation.
- No gain: anything B can draw, A draws from the air sample beside the rock.

**Recommendation: Rule A (certain it works), and translate the user's B examples into it** (B example → A equivalent):
- "water at solid 7 of case 126" → "water at the empty sample(s) on top of rock 7, with 7's underside shedding".

## 2. Extrusion / offset

Terms: v is the terrain vertex on edge (s → e), from the solid end to the empty end. a = unit vector from s to e. t_e = 1 − t is the room left between v and e. n = the vertex's smooth gradient normal, which the mesher already computes per grid edge even for flat-shaded stone. h = wanted film thickness.

### 2.1 Per-triangle face-normal offset (copy each triangle, push it along its face normal)

- Each triangle moves rigidly. There are no flips and nothing goes behind its base: tested, 0 / 19 393.
- **It cracks between every pair of neighbouring triangles with different normals.** The gap or overlap is about h·|n1 − n2|.
  - Convex crease (ridge): gap. Concave crease (valley): overlap, and the copies cross.
- To close it, you would need side walls along every crease, or a re-weld, which brings back the per-vertex offset.
- Stone is flat-shaded, so its emitted normals are face normals. **Never offset along emitted stone normals.** Certain: rejected.

### 2.2 Per-vertex offset along the shared gradient normal: v' = v + h·n

- No cracks: n and h are per grid edge, and shared by all cells and chunks. Certain.
- Measured with random densities in one cell and trilinear gradients:
  - h = 0.1: 1 flipped triangle of 19 393.
  - h = 0.4: 471 flipped triangles (2.4%) in 102 cases, folding in concave corners where h > local radius.
  - 13% of triangles have a vertex behind their own base plane (172 cases), because the MC face normal and the gradient disagree.
  - 75% of vertices leave their cell. That is harmless for seams, since the vertices are shared, but:
- Failure modes:
  - Thin empty gaps: films from opposite walls of a one-sample slot cross once h > gap/2.
  - Thin rock: n can tip into the neighbour cell's rock near ridges, so the film enters solid on the other side.
  - Concave corners: the inner corner folds into a self-intersecting fan.
  - All of these grow with h. They are bounded only if h ≤ ~0.15 and clamped by a terrain query.

### 2.3 Slide each vertex along its OWN grid edge toward the empty end (recommended)

```
v' = v + a · min(h / max(n·a, c), t_e − ε)   // "projected": uniform normal thickness on planes
     (simple variant: v + a · min(h, t_e − ε))
```

- **The film's outer surface is the same MC case with a different t on each cut edge.** By the 20 000-case test, that is never self-intersecting inside a cell, and it never flips: 0 / 19 393 for both variants.
- Each v' stays on its grid edge, inside the half-edge [v, e). So:
  - the outer triangle stays inside its cell (a convex hull of points on the cell's edges);
  - it never enters rock and never passes the empty sample: 0 vertices in solid, 0 out of cell, measured;
  - in a one-sample slot the two walls' films approach e from opposite sides and never cross;
  - two cells sharing a face share these vertices exactly. Watertight across cells, chunks and window moves, because v' depends only on the edge's two samples, w[e] and n.
- Shared per-vertex quantities needed for watertightness: t (already shared), w[e] (one sample), n (already shared, footprint ±1), h = f(w[e], n.y). Nothing per triangle.
  - Footprint = the terrain's own, so the existing APRON = 2 suffices, if the water buffer carries the same apron.
  - Blurring w over neighbours would widen the footprint (still ≤ 2 for a one-sample blur).
- Where it fails:
  - (a) **Room cap.** Thickness along the edge is at most t_e: the distance from the surface to the next empty sample. A floor at y = k + 0.95 gets at most 0.05 of film, one at k + 0.1 gets up to 0.85. So the same water amount shows as visibly uneven depth that follows the sub-cell terrain height. h ≈ 0.1 to 0.2 fits about 80% of floors, and the rest are capped. Judgement: accept for thin moving films, or see 2.4.
  - (b) **Saddle cases.** In 48 cases (random t; 24 at t = 0.5) some vertex's edge direction a points against the normal of one of its triangles.
    - Example: case 27 (empties 0,1,3,4), triangle (2,9,7). Edge 2's empty end is 3, a = +x, n = (−.577, −.577, −.577), so n·a < 0.
    - Sliding that vertex moves it behind that one triangle's plane: 5.9% of triangles have a vertex behind their own base, worst −0.2 at h = 0.3.
    - Result: a sliver where the film dips under the terrain, showing as a small hole in the water. Not a crack, not a flip, and the vertex is still in air.
    - Cases: 27 29 39 46 53 58 61 62 71 78 83 91 92 94 103 110 114 116 118 122 124 139 141 155 157 163 167 172 173 177 181 184 185 188 197 199 202 203 209 211 216 217 218 226 227 228 229 230.
    - Mitigation, judgement: draw the film with a small depth bias, or fade film alpha by thickness so slivers vanish. Or clamp the slide of a vertex whose edge points against any of its triangles to ≤ 0.5·h.
  - (c) The projected variant needs n·a clamped (c ≈ 0.3). At grazing edges the slide saturates at t_e − ε.

### 2.4 A generalisation, noted for completeness

- 2.3 is exactly the isosurface of a modified field: raise each wet empty sample's density, but keep it ≤ ISO.
- If you let a sample go past ISO, the outer surface moves on to the next edges. That gives arbitrary thickness, still watertight and still intersection-free (it is just MC). But topology changes: slots fill, and films merge into pools.
- **This is close to the fill model the user previously rejected** (memory: branch water-fill-model). Don't propose it as the plan. Mention it only as the escape from cap (a) if the user wants thicker moving water.

## 3. Film boundary, and film meeting a curtain

### 3.1 Wet/dry boundary (certain, falls out of 2.3)

- A dry vertex has h = 0, so v' = v.
- A triangle with wet and dry vertices is a taper: the film lands on the terrain at the dry vertex. Cells with mixed corners and cells meeting across a face behave the same, because h is per vertex.
- No side walls are needed and the film is closed against the terrain. Emit only triangles with ≥ 1 wet vertex.
- Rendering: near the dry end the film is within ε of the terrain, so it z-fights. Fade alpha (or foam) by interpolated thickness in the shader, or lift every emitted vertex by ε = 0.005 along its slide. Judgement.
- Taper width is one triangle, about one cell. A streak one sample wide is a ridge of film one cell wide that peaks at its wet vertices.
- Single-sample trickles read as a narrow raised band. Fine for streams. Judgement: the art direction may want a minimum width, which would mean a w-blur and footprint 2.

### 3.2 Hold factor: no film on undersides, kept per vertex so it stays crack-free

- Use h(v) = f(w[e]) · k(n.y(v)), with n the shared smooth vertex normal.
- k = smoothstep(n_d, n_d + 0.15, n.y) with n_d ≈ −0.2 (judgement).
- **Never put the threshold at n.y = 0.** 128 table triangles, and every flat cliff, sit exactly there, so density noise would flip them.
- A per-triangle "is ceiling" test would crack at the class boundary. The per-vertex k is shared, so the film thins smoothly to zero toward overhangs.

### 3.3 Curtain (detached fall)

- Lip line: the contour n.y(v) = n_d, marched over the wet triangles.
  - A triangle whose vertices straddle n_d gets one segment, whose endpoints sit on its edges by linear interpolation of n.y.
  - Those endpoints are on mesh edges shared with the neighbouring triangles, so the polyline is continuous across cells and chunks. Certain: same argument as for vertices.
- Drop each lip point straight down. The bottom is that point's own ground hit, from a deterministic column query on the window's samples. Neighbouring quads then share top and bottom vertices, so the curtain is watertight. The bottom may step, but it ends inside the landing film or splash.
- Meeting the film: the film thickness is 0 on the lip (k = 0), so film and curtain meet at terrain points with no gap.
- The curtain is a double-sided sheet, or offset by a fixed small thickness. Judgement: give it a visible width that grows with w.
- **Spurious lips (important edge case).**
  - At t = 0.5, 36 cases have up-facing and down-facing triangles in one empty component. With random t, 48 cases have true floor (n.y > 0.64) and true ceiling (n.y < −0.64) together. At t = 0.5 there are none.
  - Lists:
    - t = 0.5, up and down: 29 46 61 62 71 103 110 111 116 118 124 125 126 139 155 157 159 184 185 188 189 190 199 203 209 211 215 217 219 226 227 230 231 235 246 249.
    - Random t adds, among others: 42 75 86 87 91 122 167 174 186 208 218.
  - These are low tunnels and pockets, where one wet air sample owns floor, wall and ceiling vertices. With k alone, every wet tunnel gets a lip on its wall-to-ceiling line and a one-cell curtain onto its own floor.
  - Fix, judgement / question for the user: k depends on the sample's sim state.
    - Flowing (resting on ground): k = smoothstep(0.3, 0.6, n.y). Floors and slopes only; walls get the taper.
    - Falling (empty below): k as in 3.2. Walls hold, lips shed.
    - Still per vertex and per shared sample, so still crack-free.
    - Curtains are emitted only from lips of falling samples.
- **A falling sample with no cut edges** (mid-air, all 6 neighbours empty) owns no vertices, so it draws nothing by itself. A source placed in mid-air would be invisible.
  - Curtains drawn from lips cover falls that leave a ledge. A free fall without a lip needs a fallback: a vertical sheet or column per falling sample run. Certain that it is needed. The form is judgement.

## 4. Non-manifold spots (diagonal solid joins)

- Topologically there are none (section 0). Vertices are per grid edge, each has one empty end, and two empty components never share a grid edge.
- Geometric touching: on a face with empties at diagonal corners a and c (solid at b and d), sheet a cuts off corner a and sheet c cuts off corner c.
  - When t → 1 on all four face edges (crossings close to the solid corners, so the solid bridge is almost no density), both segments approach the diagonal bd. The two sheets touch along it: the case CLAUDE.md mentions.
- The film under 2.3:
  - each sheet's film slides toward its own empty corner, away from bd, so the two films lie back to back on opposite sides of a vanishing rock neck. They never touch or cross. Certain.
  - the neck has zero room for water to pass (6-connectivity), and the sim agrees. A user may see water "not leaking" through a hairline. That is consistent and acceptable.
- Under 2.2 (normal offset) the two films move apart too, but the gradient at a pinch is unreliable: |∇| ≈ 0 and n is noisy. Another reason for 2.3.

## 5. Orientation classes over the 256 cases (corner-only geometry, t = 0.5)

Thresholds: floor if n.y > cos 50° = 0.643 (the player's walkable limit); ceiling if n.y < −0.643; walls between.

| class | triangles |
|---|---|
| floor | 82 |
| wall, up-facing (0 < n.y ≤ 0.643) | 264 |
| exactly vertical | 128 |
| wall, down-facing | 264 |
| ceiling | 82 |

- Same component with floor and ceiling: 0 cases at t = 0.5, 48 cases with random t.
- Same component with up and down facing: 36 cases (list in 3.3).
- The table is symmetric up/down: case c and its y-mirror swap classes.
- Vertex edge type vs face class (random t, 65 296 vertical-edge vertices):
  - a "ceiling" vertex (solid above) in a floor triangle: 111;
  - a "floor" vertex in a ceiling triangle: 119.
  - About 0.35%. So grid-edge type is a decent but imperfect proxy. Use the vertex normal's n.y (3.2), not the edge direction.

## 6. Recommended rule set

1. **Storage:** water w only at EMPTY samples, on the terrain lattice. The sim moves it between 6-connected empty samples only. Certain.
2. **Ownership:** a terrain vertex takes w from its edge's empty end. A triangle is drawn as film if any of its vertices has w > 0. Certain, and unique everywhere.
3. **Thickness:** per vertex, `h = f(w[e]) · k(state(e), n.y)`, with n the mesher's smooth per-edge gradient normal. Never the emitted stone face normal.
   - k as in 3.2 / 3.3: flowing water holds on floors, falling water on walls. Never a hard threshold at n.y = 0.
4. **Offset:** slide along the vertex's own grid edge toward the empty end.
   - Use `min(h / max(n·a, 0.3), t_e − ε)`.
   - Result: the same MC case with a new t, the same topology and triangles, and indices reused from the terrain pass.
   - Watertight across cells and chunks, no self-intersection, never into rock, never out of the cell.
5. **Boundary:** dry vertices have h = 0, so the film tapers onto the terrain. No side walls. Shader fades the thin film. Emit only triangles with a wet vertex.
6. **Curtains:** from the contour n.y = n_d on wet triangles of falling samples only. Drop vertically per lip point to its own ground hit, and share endpoints between neighbouring quads. Add a fallback sheet for falling samples that have no lip.
7. **Known limits:**
   - (a) depth capped by room t_e: uneven on floors whose surface sits high in the cell;
   - (b) slivers in the 48 saddle cases: depth bias or alpha fade;
   - (c) thicker water needs the 2.4 escape, close to the rejected fill model, so ask the user first.
8. **Seams:** the water buffer needs the terrain's apron (2). Water draws in window chunks (level 0) only. At the window's border faces the film simply ends: no skirt, since the outer border is exactly the terrain's border.

Questions for the user:
- Q1: Rule A instead of the user's B picture?
- Q2: Is pouring from (0,0,0) in case 129 the sim's job and never the geometry's?
- Q3: Is the sim-state-dependent hold factor (3.3) acceptable?
- Q4: Is the room cap (7a) acceptable for moving water?
