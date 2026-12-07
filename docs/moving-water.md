# Moving water as a film on the terrain's faces

> **Superseded (2026-12-07)** by `docs/volume-water.md`: still water with
> levels and rivers from its springs, drawn as a marching-cubes volume. The
> film mesher (`water/film.rs`) is gone. `water/sim.rs` lives on as the
> rivers' rules.

> **Status (2026-12-07): agreed with the recommended answers to Q1–Q7 and built** on branch
> `water-in-world`: `water/sim.rs` (samples, 6-connected), `water/film.rs` (R1–R7),
> `water/world.rs` (F/G in the game, whole-window mesh each update). Not yet: saves (Q7, sources
> only), per-chunk meshing on the compute pool, a water shader, drips and far water (Q5).
> It comes from the user's idea
> (water pushed away from the marching-cubes faces, by amount, on the terrain's own grid),
> worked through by three independent analyses: geometry, flow, and an adversarial review.
> The three analyses are in `docs/moving-water-analyses/`. Every count below was computed
> from the real `TRIANGLE_TABLE` (`isosurface/tables.rs`).
> The decisions marked **Q** are the user's to make. Only moving (flowing) water: no
> settled pools in this iteration.

Notation is the table's: corner `i` has x = bit 0, y = bit 1 (up), z = bit 2. The case bit `i`
is set when corner `i` is **empty**. The table keeps empty corners apart, so solid joins
diagonally.

---

## 1. The idea

- Water lives on the **same lattice as the terrain**: one water amount per sample.
- Where water is, the water mesh is **the terrain's own MC triangles, pushed out of the
  rock** by a thickness that grows with the amount.
- Where the surface faces down (an overhang's underside), water can't cling. It
  **detaches and falls straight down** as a vertical curtain, the 2004 waterfall.
- Texture: streaks scrolled along the flow, straight down on curtains.

---

## 2. Facts from the table (certain)

| fact | value |
|---|---|
| triangles over the 256 cases | 820 |
| triangles that touch more than one empty component | **0**: each triangle bounds exactly one group of empty corners (joined by cube edges) |
| empty components per case | 0: 1 case, 1: 167, 2: 78, 3: 8, 4: 2 |
| cases with two or more separate empty pockets | 88 |
| faces with diagonal empty corners (kept apart) | in 120 cases |
| empty samples feeding one triangle | 1 for 128 triangles, 2 for 384, 3 for 308 (a per-vertex film blends smoothly) |
| topological non-manifold edges or vertices (300 random grids) | 0 ("two sheets touching" is only geometric, at a vanishing rock neck) |
| MC with *any* crossing point per edge self-intersects inside a cell | never (0 in 20 000 random trials) |
| triangle orientation at t = ½ (50° split) | 82 floor, 264 up-facing wall, **128 exactly vertical**, 264 down-facing wall, 82 ceiling |
| up- and down-facing triangles in one empty component | 36 cases at t = ½ (48 with floor and ceiling at random t) |
| `crossing_t` range | strictly inside the edge, ≥ ~0.004 from either end |

**The key consequence.** Every terrain vertex sits on a cut grid edge, and a cut grid edge has
exactly **one empty end and one solid end**. All 4 cells round the edge see the same pair. So
"the vertex takes the water of its edge's empty end" gives every vertex exactly one owner, and
every cell and chunk agrees on it.

The empty space the mesh encloses is connected exactly as the empty samples are when you step
only along grid edges (6-connectivity). An edge with both ends empty is never crossed by the
surface.

---

## 3. Recommended rules

### R1. Storage: water only at empty samples

- A water state per sample on the terrain lattice (`Water`: none / source / falling /
  flowing(level), one byte).
- During play it is dense over the window, about 7.4 MB. Stored, it goes in sparse 16³ bricks
  like `EditStore`.
- Invariant: `w > 0 ⇒ density ≤ ISO`. A solid sample never holds water.
- The user's "water at solid (1,1,1)" is the water in the empty sample *above* that rock (§4,
  E2).

### R2. Sim: Minecraft rules, on samples, 6-connected

- The rules are the existing `water/sim.rs`, with cells replaced by samples:
  - fall if the sample below is empty;
  - otherwise spread to empty 4-neighbours at one level lower, seeking the nearest drop
    within `SEEK`;
  - no infinite water, not conserved.
- **Water moves only along grid edges with both ends empty.** That is exactly how the mesh
  joins space, so water can never pass a seal the terrain draws closed.
- Today's sim stores water per cell, and counts a cell as open unless all 8 corners are solid.
  That **leaks through rock** in all 88 multi-pocket cases and at all 120 diagonal pinches
  (§4, E1).

### R3. Ownership: per vertex

- Terrain vertex `v` on edge (solid `s`, empty `e`) takes `w[e]`.
- A triangle is drawn as water if any of its vertices is wet.
- Since a triangle never spans two empty components (§2), water never shows through rock and
  is never doubled.

### R4. Offset: slide each vertex along its own grid edge, toward the empty end

```
v' = v + a · min(h / max(n·a, 0.3), (1 − t_toward_e) − ε)
```

Here `a` is the unit edge direction toward `e`, `n` the mesher's smooth gradient normal (the
same one it computes for grass), and `h` the wanted thickness.

- The film is **the same MC case with a different crossing point per cut edge**, so it has the
  same triangles and the same indices.
- Properties:
  - never self-intersecting (§2), 0 flips in 19 393 tests;
  - never into rock, never out of its cell;
  - watertight across cells, chunks and window moves, because `v'` depends only on the edge's
    two samples, `w[e]` and `n`;
  - needs no more than the terrain's own footprint, so `APRON = 2` holds. The water buffer
    needs the same apron.
- Rejected offsets:
  - **along the face normal** cracks at every crease, and stone's emitted normals *are* face
    normals;
  - **along the smooth normal** folds in concave corners (2.4% of triangles flip at 0.4),
    crosses in one-sample slots, and tips into thin rock.

### R5. Thickness and hold

- `h = f(level) · k(n.y, state)`, per vertex, with no thresholds per triangle.
- `k` is smooth in the vertex's `n.y`.
- **Never a cut at n.y = 0**: 128 table triangles and every flat cliff sit exactly there, and
  density noise would flicker them.
- The hold factor `k`:
  - **flowing** water (resting on ground): `k = smoothstep(0.3, 0.6, n.y)`. Floors and slopes
    hold the full film, walls get a thin meniscus, so the banks of a stream don't climb a
    whole cell;
  - **falling** water: `k = smoothstep(−0.2, −0.05, n.y)`. Walls hold (water runs down
    cliffs), undersides don't;
  - **ceiling vertices** (vertical edge with its empty end *below*) always get `k = 0`. This
    is topological: it changes only on edits.
- A vertex's `n` and class change only when a density changes, which only an edit does. So
  the film never blinks while water flows.

### R6. Film edge

- Dry vertices of a drawn triangle are slid ε *into* the rock, toward the solid end.
- Wet vertices are at least `H_MIN` (~0.05 cell) out.
- The film crosses the ground along a crisp line inside the edge triangle, so there is no
  z-fighting wedge.
- Also fade alpha by interpolated thickness, which hides slivers (§4, E15).

### R7. Lips and curtains

- **Lip:** the contour where a wet vertex's hold `k` falls to 0, marched over the wet
  triangles. Each triangle that straddles it gives one segment, with endpoints on mesh edges.
  So the polyline is shared across cells and chunks, and may lie inside a cell (110 cases have
  both up- and down-facing triangles).
- **Curtains come only from falling water.** A flowing film that reaches a wall gets the
  meniscus. Only water the sim marks falling detaches. Otherwise every wet low tunnel would
  grow a one-cell curtain on its own wall-to-ceiling line (§4, E9).
- **Shape:** a vertical sheet hung straight down (−y) from the lip polyline.
- **Height:** set by the sim. The curtain continues down while the column of samples under the
  lip's owner is falling, and is drawn as one segment per cell of that column. So it stays
  local to each chunk, and no ray is cast in the mesher.
- **Bottom:** the last segment is clipped against its landing cell's own triangles (as the
  current `mesh.rs` clips curtains). At most it stops at the window bottom, with a fade.
- **Orphan falls:** a falling column with no lip above has no terrain triangles to extrude, so
  it needs a fallback ribbon or cross of quads per falling sample run. Examples: a source
  poured into mid-air, a drip under a ceiling.

### R8. Scope

- Water exists in the window only (level-0 samples). Coarse LOD nodes draw none: a level-0
  film over a coarse surface floats or sinks by up to a coarse cell.
- The window edge is a sink: water stops there silently.
- One water mesh per window chunk, rebuilt on the compute pool when its water or ground
  changes. It is a separate entity per chunk, with films and curtains as separate entities for
  sorting.
- `NotShadowCaster`, `cull_mode: None`, alpha about 0.8, depth write off.

### R9. Texture (2004)

- **Slopes:** `v` from height (`v = −y·k`), so it runs downhill everywhere with no seams. `u`
  comes from the dominant horizontal axis, blended between the two.
- **Nearly flat floors:** UVs rotated to the sim's flow. Optionally a two-phase flowmap (two
  fetches crossfaded).
- **Curtains:** `u` along the lip, `v = y + speed·t`.
- Different streams scroll in different directions, so this needs a small water shader; one
  UV transform on a `StandardMaterial` isn't enough.
- Thickness changes each tick (20 Hz). Send the previous and current amounts per vertex and
  blend by tick phase in the vertex shader, so the film doesn't pump.

---

## 4. Edge cases

**C** = certain (computed or proven), **J** = judgement call, **Q** = needs the user.

### The user's two cases

**E1. Case 129 (case g): only corners 0 and 7 empty, water at 7.** **C / Q.**
- The two corners are separate pockets, with rock between them along every cube edge.
- Pocket 7 opens to the +x, +y, +z neighbours (through edges 5, 6, 10). Pocket 0 opens to the
  −x, −y, −z neighbours.
- Pocket 7's triangle (5, 10, 6) faces up at 55° and holds film. Pocket 0's triangle
  (0, 8, 3) faces down and only ever carries a curtain.
- **Water at 7 reaches 0 only by a path of empty samples outside the cell.** If such a path
  exists, the sim brings it there and it pours from 0, down out of the cell through its
  ceiling-like facet.
- Today's per-cell sim moves it 7 → 0 through the rock. That is the "should also pour from
  (0,0,0)" behaviour, but it is a leak the mesh shows as sealed. **Q1.**

**E2. Case 126 (inverse g): only corners 0 and 7 solid, "water at 7".** **C.**
- Corner 7 is a solid nub poking down into this cell from the one above.
- The cap round it faces down ((5, 6, 10), n = −(.577, .577, .577)), so it can hold no film.
- In the cell above, the same rock's facets face up. The water sits in the *empty samples
  above it* (R1) and films those facets.
- It runs to the nub's lip, its equator. That is a closed loop, so a small ring of curtain
  falls. If the loop is shorter than ~1.5 cells, draw it as a drip ribbon instead (**J**).
- Corner 0's tip in this cell faces up and gets film if water arrives there.

### Geometry

- **E3. Creases (ridge and valley).**
  - Per-triangle offset cracks or overlaps by ~h·|n1 − n2|.
  - The edge slide (R4) moves shared vertices, so there are no cracks. **C.**
- **E4. Concave corner, two walls.**
  - The smooth-normal offset folds there.
  - The edge slide doesn't, since it is still MC. **C.**
- **E5. Narrow slot (two walls one empty sample apart).** Both films come from the same sample
  along opposite edges. Each stays inside its own half-edge, so they never cross. **C.**
- **E6. Diagonal pinch (solid joined across a face diagonal).** The two sheets touch only when
  the rock neck is near zero. Each film slides toward its own empty corner, away from the neck.
  No water crosses it, matching the sim (R2). **C.**
- **E7. Room cap.**
  - The slide can't pass the empty sample, so thickness ≤ the room left on the edge.
  - A floor at y = k + 0.95 gets ≤ 0.05 of film; one at k + 0.1 gets up to 0.85. With
    h ≈ 0.1–0.2 about 80% of floors are uncapped.
  - The same amount shows thinner where the ground sits high in its cell.
  - To go thicker, let the film's crossing move on to the next edges, raising the water's
    "density" past ISO. That is close to the fill model the user rejected in October.
    **J / Q4.**
- **E8. Saddle cases.**
  - In 48 cases a slid vertex's edge points against one of its own triangles (example: case 27,
    triangle (2, 9, 7)). The film dips under the terrain there: a small hole, up to 0.2 cell,
    never a crack.
  - Cases: 27 29 39 46 53 58 61 62 71 78 83 91 92 94 103 110 114 116 118 122 124 139 141
    155 157 163 167 172 173 177 181 184 185 188 197 199 202 203 209 211 216 217 218 226 227
    228 229 230.
  - Fix: halve the slide of such vertices and fade thin film. **J.**
- **E9. Wet low tunnel.**
  - One air sample owns floor, wall and ceiling vertices (36 cases at t = ½).
  - With a hold by `n.y` alone it grows a curtain on its wall-to-ceiling line onto its own
    floor.
  - Fix: curtains only from falling water (R7), and ceiling vertices never film (R5). **C.**
- **E10. Flat-shaded stone.** Never offset along emitted stone normals (they're face normals).
  Use the smooth gradient normal the mesher computes anyway. **C.**
- **E11. Gradient ≈ 0 (thin features, saddles).** `n` is undefined. Fall back to the sum of
  incident face normals, as the mesher does. **C.**
- **E12. Exactly vertical walls (128 table triangles at t = ½).** No hold threshold at n.y = 0
  (R5). **C.**

### Flow

- **E13. Peak or ridge.** The water splits to all sides that seek a drop, and the film follows
  each facet. **C.**
- **E14. V-groove.** Streams merge and the max level runs on. Optional: +1 level per extra
  inflow, so merged streams look fuller. **J.**
- **E15. Stream in a V or U channel.**
  - The film follows the channel's shape rather than lying flat across it.
  - The wall meniscus (R5) keeps the banks from climbing. A flat surface across deep water
    belongs to settled water, which is out of scope. **J / Q2.**
- **E16. Flat plateau.** No drop within SEEK, so the water spreads all ways up to `spread` and
  tapers to the shoreline. Minecraft's behaviour; raise SEEK if it stops short of an edge.
  **J.**
- **E17. Against a wall.** Flowing water gives the wall vertex a thin meniscus; falling water
  coats it (runs down the cliff). **J / Q3.**
- **E18. Overhang reached from a wall.** The film reaches facets with `k = 0`, detaches at the
  lip and falls. Water never runs across an underside. **C.**
- **E19. 1-sample hole through a floor.**
  - The sim falls through it (6-connected), and the film hugs the shaft.
  - At the bottom the shaft opens into a cave ceiling: a lip ring, then a curtain into the
    cave. **C.**
  - A hole joined only diagonally is closed in the mesh and the sim alike. **C.**
- **E20. Closed pocket** (pocket 7 of case 129 with no way out). A source there stays put; its
  water spreads only inside. **C.**
- **E21. 1-sample cup.** It can't spread: the source is a film on the cup's floor and walls.
  This is the closest thing to a pool in this iteration. **C.**
- **E22. Cave ceiling drip.** A source just under rock falls at once. No lip, so it is an
  orphan ribbon (R7). Rock doesn't seep unless the user wants drip sources. **Q5.**
- **E23. Source poured into mid-air.** It falls at once as an orphan ribbon down to the first
  ground. **C.**
- **E24. Landing.**
  - The landing sample is falling with solid below, so it counts as full and spreads.
  - The curtain's bottom is clipped by the landing cell's triangles and meets the film there.
    Splash or foam ring optional. **J.**
- **E25. Curtain landing partly on a ledge.**
  - Segments of the lip whose columns land at different heights split.
  - The part over the ledge lands on it, the rest falls on. **J.**
- **E26. Lip and sim column disagree.**
  - The lip's xz lies within a cell of its owner sample's column, not on it.
  - The curtain hangs at the lip and takes its *height* from the sim column. Where the column
    runs out early, a fall onto a ledge the sim sees, the curtain stops with it. **J.**

### Data, edits, seams

- **E27. Building into water.** The sample turns solid, so its water is deleted (sources too).
  Digging wakes the water round it. **C / Q6.**
- **E28. Edits under a curtain.** The curtain depends on its whole column, so dirty every chunk
  the column crosses. **C.**
- **E29. Chunk seams.** Vertices depend on the edge's samples, `w[e]` and `n`, so the
  terrain's `APRON = 2` holds. Any smoothing of `w` wider than ±1 sample would force
  `APRON = 3` and change every chunk layout. **C.**
- **E30. Window moves.**
  - The sim re-lays on the new window from saved sources and re-settles, as the branch does.
  - Curtains reaching the window bottom are cut with a fade. **C.**
- **E31. LOD.** No water on coarse nodes (R8). Rivers seen from afar would need a coarse sim:
  later. **Q5.**
- **E32. Window edge.** Streams end at the window's border. Treat it as a sink, not a wall.
  **J.**

### Rendering

- **E33. Tiny amounts at grazing angles.** `H_MIN` and a tiny view-space bias stop the shimmer.
  Never use Bevy's depth bias alone: it is per pipeline and depends on slope. **J.**
- **E34. Stepping at 20 Hz.** Lerp the previous and current amounts in the shader (R9).
  Quantise thickness to a few steps, so most ticks change nothing. **J.**
- **E35. Sorting.**
  - Bevy sorts blended entities by centre, so a curtain and a film in one mesh can sort wrong.
  - Fix: separate entities; alpha about 0.8 hides the rest. **J.**
- **E36. Shadows.** A film 0.05 over the ground would shadow it (acne): `NotShadowCaster`.
  **C.**
- **E37. Culling.** Window chunks only: drawn unculled, and the depth test hides them behind
  rock. Never touch terrain parts' `RenderLayers` or `Visibility`. **C.**

---

## 5. Questions for the user

1. **Q1. Case g:** may water pass from corner 7 to corner 0 through the rock inside the cell?
   - **No** (recommended): water lives on samples and moves only between empty neighbours.
     It pours from 0 only if a real path of air leads there through the neighbouring cells.
   - **Yes:** keep per-cell water, which crosses every diagonal seal the terrain draws closed
     (88 cases).
2. **Q2. Deep water:** film only, thin, for this iteration (recommended)? Or a flat surface
   once water is deep? That is settled water, later.
3. **Q3. Drops:** water clings down walls as a film and detaches only under overhangs
   (recommended)? Or it detaches at every cliff top into a curtain?
4. **Q4. Thickness:** accept the room cap (E7), where thin moving water shows thinner on ground
   that sits high in its cell? Or allow thicker films? That goes toward the October fill model.
5. **Q5. Later:** drips from cave ceilings, and water visible on far terrain: wanted?
6. **Q6. Building into water:** delete it (recommended), push it aside, or refuse the build?
7. **Q7. Saving:** sources only, re-settled on load (recommended)?

---

## 6. If agreed: build order

1. Sample sim (R2): port `water/sim.rs` from cells to samples, 6-connected. Tests:
   - the diagonal seal holds (case 129 with no path, no water at 0);
   - with a path, water reaches 0;
   - recede, no infinite water, and edits, as now.
2. Film mesher (R3 to R6): per wet cell, the terrain's triangles with slid vertices. Tests:
   - watertight across cells and chunks;
   - never in rock;
   - ceiling vertices dry;
   - the 48 saddle cases bounded.
3. Lips and curtains (R7), with the orphan ribbon. Tests: the lip is shared across cells; the
   curtain lands on the landing cell's triangles.
4. `water_cell` and `water_cells` updated: every case of §4 rendered headless, for review.
5. Water shader (R9), then the game (F/G as on the branch).
