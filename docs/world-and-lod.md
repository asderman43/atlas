# World generation and LOD

The demo was one dense 4×1×4-chunk grid (244×64×244 samples) with fog at 520
units: a diorama. This plan turns it into a world that reaches the horizon,
in line with the art direction (*near: Ocarina of Time 3D; far: Breath of the
Wild vastness*), without giving up anything the near terrain has: edits,
water that matches the mesh, and bit-identical chunk seams.

Status: built (December 2026). Numbers and test names are in the README
("World generation", "LOD and streaming", "The sea"). Where the build
departed from the plan, the plan below says so.

## The split: a play area inside a generated world

- **Play area (the window).** It stays a dense, editable `Terrain`, grown to
  4×2×4 chunks (244×124×244) so mountains and the spring fit. The water sim,
  field and brick boxes cover exactly this box, as now. Edits are limited to
  it.
  - *As built (second phase):* the window follows the camera ("The moving
    window" below), so edits are possible anywhere.
- **Everything else comes from the generator.** `WorldGen` is a pure
  function of world position: it doesn't depend on world size or on
  neighbouring samples in an array. A chunk buffer anywhere is generated on
  demand, at any sampling step.
- **One source for every chunk buffer.** A sample inside the window reads
  the dense grid. Every other sample calls the generator. Unedited terrain is
  identical either way (the window is filled by the same function), so a
  chunk straddling the window edge meshes seamlessly, and a chunk just
  outside the window sees edits in its apron.

The window is the world's special place in one way only: the generator keeps
the sea at least ~600 units from it, so its border is dry land. Water can't
cross the window edge (the sim is bounded), so the border must never run
through a lake.
- *As built (second phase):* that holds for the start window only. A moved
  window can sit on a coast, so its edge columns keep water up to sea level
  and drain only what is above it (`WaterParams::edge_level`): the sea
  inside meets the sea outside.

## Generation v2

The old generator was value noise (blobby, grid-aligned), concentric terraces
with one step height, and a lake bowl placed relative to the world size.

- **Noise.** Gradient noise in 2D and 3D, with integer hashing, replacing
  value noise, plus fbm, ridged multifractal (each octave weighted by the
  one before, so valleys stay smooth while crests stay sharp), and domain
  warping.
- **Height, all in world units:**
  - *Continent* (a 2400-unit warped fbm) sets lowland against sea. It is
    raised within ~600 units of the window, so the start valley is inland.
  - *Hills*: a warped fbm at 180 and 40 units.
  - *Mountains*: a mask (950-unit fbm) times ridged multifractal at 330
    units, from about 40 high near the window to about 370 far off. Mountain
    massifs rise around the valley and fade into the fog.
  - *Mesas*: a separate mask applies terraces with a step height of 4.5–8
    that varies by region. Ledge edges are offset by noise, so they aren't
    contour rings.
    - *As built:* the mask switches over a narrow band, and only heights
      over ~4–14 terrace. Half-terraced swells grew risers that the dirt
      rule striped brown.
  - *The start valley*: a lake bowl at a fixed world position, and a
    mountain inside the window for the spring.
  - *Highland lakes* (later): a lake needs a level above the sea, and the
    flood rule needs that level as a pure function of position. A lake per
    600-unit grid cell at most, from the cell's hash, kept only where no
    stronger candidate nearby would let two lakes' reach meet. That way
    each point is touched by one lake at most, and the lake is a function
    of its cell alone. A site qualifies on land at least 4 over the sea,
    off rock, 500 from the start, with bed and rim inside one height band
    (so a window holds all of it).
    - *Level*: the ground at the centre, no higher than 8 over the ground
      round the rim (sampled where lobes can put the rim) or 16 over it
      further out, and at most 30 below the middle. The rim it needs is
      modest wherever the lake sits.
    - *Carving* is three continuous rules over the raw height: a dam
      (raise to level + 1, plus a 2-high bank, out to the rim at 1.45
      radii, then fall away), a cap (the bowl inside the shore, then a cone
      steepening quadratically until it clears any mountain within 110
      units, so a lake in a slope sits in a cirque), and no rock, caves or
      terraces in the bowl. `max` and `min` of continuous functions stay
      continuous, so the mesher sees no step (tested at quarter-sample
      spacing against the raw ground's own risers).
    - *Shape*: stretched up to 1.8× along a random axis, shore lobed by a
      70-unit fbm (0.3 radii). The first version (round, 0.1 lobes, a flat
      rim at level + 1) read as craters with sand rings.
    - *As built*: about one lake per 7 km² near the start, levels 21–37
      (land there is mostly 20–30 high; the mountains are rock).
  - *Rivers* (`world/rivers.rs`): the water a lake overflows, and springs.
    A river must be a function of its cell too, or a chunk and the window
    would carve different channels; it is traced from its head alone.
    - *Heads*: every lake's outlet (the lowest ground just past its rim),
      and a spring at a cell's candidate point where there is no lake, if
      the ground there is 14 over the sea and 400 from the window centre.
    - *Tracing*: steps of 4 along steepest descent of a potential, the raw
      ground plus 120 × the continent noise (which falls toward the coast:
      without it rivers wandered the lowland flats). 16 directions, looked
      at 1, 2.5 and 6 steps out, never back on itself, never into a 6-unit
      cell it crossed (loops). Out of a hollow it takes the lowest sill up
      to 8 high: it fills the hollow and spills. Kept only if it reaches
      the sea, or a lower lake whose river is kept, in 12–700 points: a
      river ending in a hollow would pour into a dead end forever. Most
      springs sit in basins with no way out, so rivers are few.
    - *Level*: never rises; a sample under the ground followed, falling at
      most 1.2 per step (the banks rise around it where the ground drops
      faster), and straight down where it would stand more than 8 over the
      ground: a waterfall. An outlet holds its lake's level, shallow, for
      10 points, or its sill would drain the lake below its rim.
    - *Carving*: over every segment within reach, not the nearest (a river
      bending back near itself stepped where the nearest switched): the
      max of the dams, banks a sample over the water out to 1.5 half-widths
      and falling away, then the min of the caps, a parabolic channel and
      a cut opening out until it clears what is near (80 units). No dams
      inside a lake; a lake's rim is restored against every river but its
      outlet and those ending in it.
    - *Index*: segments in 64-sample buckets, in one global map per seed
      and window. A region (600 units) answers only once every river that
      can reach it has been traced, so the answer doesn't depend on which
      thread asked first. The start's region costs ~200 ms once; a `shape`
      near no river pays a bucket lookup.
- **3D features.**
  - *Overhangs*: rock gets 3D noise added to its distance (amplitude 3,
    wavelength 22), so cliffs lean out and hollow in.
    - *As built:* the noise applies to all rock, not just steep rock. Its
      vertical slope stays below 1, so on gentle ground nothing lifts off.
      A finer noise (wavelength 10) crumpled every face and was dropped.
  - *Caves*: tunnels where two 3D noises are both near zero, only inside a
    cave mask and between 3 and 40 units under the surface. Some break out
    through hillsides. `flood_below` fills only a column's open-sky room, so
    caves stay dry until water reaches them.
- **Distance, not steps.** The result is an approximate signed distance.
  `density_from_distance(distance / step)` keeps the ramp about two samples
  wide at every LOD step, so a coarse chunk is as smooth as a fine one, not
  a staircase.
- **Materials.**
  - Grass on gentle ground; dirt in noisy patches and under the grass.
  - Sand on beaches (within a band of sea and lake level) and in dry
    lowland patches.
  - Stone on cliffs, on mesas, above a ragged rock line on mountains, on
    overhangs and in caves.
  - Slope is the central difference of the height at ±step, from the same
    pure function, so the window and a chunk agree.
  - *As built:* the layers under the surface (dirt, then stone) are
    measured from the surface less `step − 1`. A coarse chunk's first solid
    sample can be a whole step down, and it banded the hills in dirt along
    the contours.

## LOD

- **Nodes.** A node at level `L` covers `60·2^L` units per axis and samples
  its 64³ buffer at step `s = 2^L`. Its key is `(L, index)`. Sample `i` sits
  at world `index·60·s + APRON + (i − APRON)·s`, so the cells a node owns
  start exactly at its nominal origin. The 8 children tile their parent
  exactly, and at `L = 0` this is the old chunk layout unchanged. The mesh
  is built in node-local cells and placed with translation
  `index·60·s + APRON − APRON·s` and scale `s`.
- **Selection** (`world/lod.rs`, pure and tested).
  - Top-level nodes at `L_MAX` cover the view radius around the camera.
  - A node splits when the camera is within `K·size` of its box
    (`K` ≈ 2, which keeps triangles around 10 px).
  - It merges back only beyond `1.2·K·size` (hysteresis), so hovering
    doesn't thrash.
  - *As built:* `K` = 1.5 (about 12–18 px per triangle), merge at 1.25,
    view radius 3400, nothing above y = 480 (720 since the great peaks). Before that cap and with
    `K` = 2, the octree split the empty sky as finely as the ground: over
    1300 leaves instead of about 600.
  - Nodes touching the window always split down to `L = 0`: the water and
    edits need full resolution there.
- **Empty nodes.** Each node's column heights give a height range, cached
  per `(L, x, z)` so a vertical stack shares it. A node wholly above the
  terrain (plus the overhang margin), or wholly below the deepest cave, is
  known empty without filling its buffer.
  - *As built:* `BoundsCache`. When the cache already knows a node is
    empty, the stream installs it as empty with no task at all.
  - Roots come in two rows, y index 0 and −1, so ground dug or generated
    below y = 2 is drawn beyond the window too. Nothing is generated below
    `GROUND_FLOOR` (4: the sea floor is about 6, caves stop at 6), so a node
    owning nothing above it is solid rock with no surface: `lod::below_ground`
    skips it unbuilt (a test samples 80 km to hold that).
- **Streaming.**
  - Wanted nodes are generated and meshed on the async compute pool,
    nearest first, a bounded number in flight.
  - Swapping without holes or double-draw: a ready node stays hidden while
    a node it overlaps is still shown. An old node stays until every wanted
    node overlapping it is ready.
- **Seams between levels: skirts.**
  - Same-level neighbours are seamless (same samples, same mesher).
  - Across a level change, each chunk's open boundary edges, the edges with
    only one triangle (found by position, since flat-shaded corners are
    duplicated), get curtains into the solid: one along the negative
    vertex normal, 3 cells long (a neighbour one level coarser strays up to
    2 of this chunk's cells), and one in the plane of each chunk face the
    edge is near, longer the more the surface grazes that plane (up to 4×).
    Where there's no crack they hide inside the terrain.
  - Why both: the first version had only the normal curtain, 1.5 cells.
    On mountains below a high window, a slope crossing a horizontal face at
    a slant showed a line of holes seen from above: the crack lies in the
    face's plane, and two curtains standing across that plane leave it
    open between them. An in-plane curtain alone is edge-on seen along the
    face. Along a chunk's edge the crack runs in both faces' planes.
  - Curtains hang from one normal per position (the mean of the copies'
    normals): a flat-shaded corner's copies carry their faces' normals, and
    curtains hung from them splay apart, opening wedges.
  - Each curtain is cut half a cell before the node's nearest samples along
    it turn to air (`trim`), so a curtain longer than a rock fin is thick
    never pokes out of its far side as a flap.
  - Window chunks get skirts only on faces at the window border, so a dug
    tunnel never shows one.
- **Edits.** These remesh the `L = 0` nodes whose buffers contain the edit
  box: window chunks and the generator-fed chunks just outside, which read
  the dense apron.
  - *As built (second phase):* chunks outside read the edit store, not the
    dense grid.

## Far water

Outside the window, the generator's sea lies at `SEA_LEVEL`. It is drawn as
four large quads around the window (a hole where the simulated water is)
with a light shader:

- depth from the prepass, for shore foam and murk;
- Fresnel sky reflection;
- fog;
- the near water's colours, so the two read as one.

Lakes, rivers and parked water use the same shader with a second material whose
uniform carries the window's box, discarded in the fragment shader (a 3D
box: a lake above the window's band still shows over it).
- **Lakes**: a sheet per lake within 3600 units, at its level: the grid
  quads (4 units) whose corners are all inside the rim less a margin. The
  rim is a sample over the level from the shore (1.2 radii) to 1.45, so the
  sheet covers the water and hides under the rim; tested by sampling.
- **Rivers**: a sheet per river within that distance: unit grid cells
  whose centres lie within 0.9 of its half-width, each corner at
  `river_carve`'s level (the lowest channel it is in; lower where another
  stretch's cut removes the bank). A strip along the river was tried
  first: where it winds back through a pond the strip folded over itself,
  and the translucent layers and corners at the upper stretch's level
  showed as dark slabs floating over the pond. Cells spanning more than a
  unit of level (waterfalls) are a flat step at the level at their centre
  (left out, the dry bed showed at every step). Its UVs carry the flow downstream
  (1.2 units a second, more where it falls), and the shader moves the
  ripples along it with a two-phase flow map. Lakes and rivers are found and
  meshed on the async pool when the camera enters another lake cell (the
  index can trace hundreds of cells, too slow for a frame).
- **Parked water**: a unit quad per parked column at each visible room's
  surface, rebuilt (at most once a second) when the parked store changes.
  Blocky up close, but up close the window simulates it.

## Camera and atmosphere

- Far plane 12 000; sky dome radius 10 000.
- Fog from 260 to 3200 units.
- Shadows: only `L ≤ 2` nodes cast them; 4 cascades end at 700.

## The moving window (second phase)

Status: built (December 2026). The first phase fixed the window at the
origin. This phase lets it follow the camera, so the whole world is
editable, and keeps what was done wherever it was done.

### Edits live in the world, not in the window

- An `EditStore` keeps every edited sample in world coordinates, in 16³
  bricks of `Option<Sample>` (`None`: the generator's). A brick is an `Arc`,
  so copying the store for a background job, or the bricks a chunk needs
  (`Overlay`), is cheap.
- The window is a cache: generator, then the store's samples in its box.
  Brush edits change the window and are recorded into the store
  (`EditStore::record`).
- Level-0 nodes outside the window lay the store's bricks over the
  generator. A window chunk and the same chunk built outside are therefore
  identical sample for sample (tested), so moving the window redraws
  nothing; only skirts change, in the background.
- Coarse nodes lay over the edits that fall on their lattice
  (`Overlay::lay_over_step`), each density rescaled from distance in samples
  to distance in the node's cells (`density_from_distance(d / step)`; air
  and solid at the ends of the range stay), so a crater dug far away stays
  a crater from any distance. An edit marks the coarse nodes reading its
  box stale (`TerrainLod::edited`); they rebuild in the background.

### When the window moves

- When the camera's focus is more than 90 units (1.5 chunks) from the
  window's centre on either axis, the window moves by whole chunks to centre
  on it (`Window::follow`), at least two chunks per move.
- Up and down it moves between **bands** as tall as itself (120 units:
  origin y a multiple of its height in chunks, so world y 0, 120, 240,
  360), once the focus is 16 units (`BAND_MARGIN`) past its band, never
  below the band holding `DEEP_FLOOR` (−120..0: the deep caves). Only rooms
  reaching the window's top flood to their level (`WaterSim::open_above`),
  so in a band under the sea a sealed cave stays dry. Bands never overlap, so water parked for one is never half
  covered by another: parked columns are keyed by world column and the
  band's world y, with room floors relative to the band, as the sim has
  them.

### Water outside the window

- The window is simulated finely; water that moves outside it runs in the
  coarse far sim (below). When the window moves, the water of the columns it
  leaves is **parked** per world column (`ParkedWater`): each room's floor,
  water and outflow. When the window comes back they take it back.
- **The flood rule.** A column that isn't stored holds what flooding it to
  its water level gives: the generator's sea, lakes and rivers, or nothing
  above them. Only where the generator put water: a column whose
  generated ground is `DRY_MARGIN` (a cell) or more above its level gets
  `NO_WATER`, so a hole dug below the sea on dry land stays dry instead of
  filling when a window is built over it (decided 2026-12-04). The level is per column (`WaterLevels`, from
  `WorldGen::water_levels` over the window, built with the window in the
  background and kept in `WaterSim::levels`: a highland lake's inside its
  rim, a river's in its channel, else sea level), as pure as the generator, so flooding never needs
  to know what was there before. Floors less than `MIN_HEAD` under it stay
  dry and `evaporate_at` is below `MIN_HEAD`: flooded water is exactly
  what the tick keeps, so an untouched lake never differs from its flood
  and is never stored. Parking stores only columns whose water differs from that: a pond
  poured on a hill, or a bay drained dry (as an empty list). Unvisited
  columns flood when the window first covers them. The store grows with the
  water the player changed, not with the distance travelled. Storing every
  column covered would have cost about 36 000 entries per move.
  A river never quite matches its flood (it flows: it is lower downstream
  of where it enters), so a lake's or river's column counts as flooded
  while its floors match and its water is within a cell of the flood.
- **Rivers flow through.** `WorldGen::river_inflows` gives the cells where
  rivers feed the window: a head inside it, and where each river crosses
  into it. They are sources (`WaterSim::inflows`, a cell per tick at most),
  and the water leaves over the downstream edge, which keeps it at the
  river's level outside.
- **Edges.** Edge columns keep water up to the level outside them and
  drain what is above: per column (`WaterSim::set_edge_levels`; on the GPU
  in a spare word of each room's waterfall record), so where the window's
  side cuts through a lake, the lake inside meets the lake outside, as the
  sea does. In a band
  above the lowest, rooms open at the window's floor drain too
  (`drain_floor`): the band below isn't simulated meanwhile.
- **Drained water runs on.** The tick reports what it drained, per column
  (`WaterSim::take_drained`; the GPU tick writes it into a spare word of
  each room's waterfall record). Through the floor it becomes *loose* water
  in the cell just below the band, for a window over that band, unless the
  surface is below it in open air: then it falls into the far sim. Over a
  side it goes into the far sim's column just outside. A coarse column is
  the window's only if its surface is inside the window's height
  (`window_covers`), so water under a high window stays outside.
- **The far sim** (`water/far.rs`; design and decisions in
  `docs/far-water.md`) runs it on: 4 × 4 coarse columns, one room each,
  pipe flow with momentum, 5 Hz, sparse (a column not stored holds its
  flood; only awake columns step, at most 5000 a tick in turn). Lakes rise
  and drain back over their rim; the sea and rivers hold their level and
  take what reaches them, counted (`absorbed`), as are films that
  evaporate, so totals add up. The window is a wall to it except its
  border, whose heads the window passes in: water flowing into the window
  is *outflow* at its columns, and `ParkedWater::release` puts it onto the
  top room (the nearest open column within 4 if that one has none). Edge
  columns hold up to the far head outside, so the two meet level.
- **Exact until disturbed.** At a swap, parked columns still flowing (flux
  over `MOVING` on any side) give their water above flood to the far sim
  (`park_moving`); a still pond stays parked, fine and exact. A window that
  covers far columns takes them (`take_far`) before releasing. So water is
  conserved: tests pour a pond by the edge, run it outside, and count every
  unit back into a window over where it went.
- Far water is drawn as a sheet of 4-unit quads at the coarse surfaces,
  corners averaged, flow in the UVs; parked water as a quad per column;
  loose water isn't drawn.

### Building in the background

A move rebuilds about 7 M samples, 60 000 columns of rooms, the water field
and its bricks: 130–150 ms, with generation split over every core. On the
main thread that was a visible hitch, so:

1. **Trigger.** The main thread takes copies: the edit store (cheap,
   `Arc` bricks) and the parked water the new window needs, with the old
   window's water as it is now. That is about 3 ms.
2. **Build on the async pool.** Terrain, rooms, water (unpark and flood),
   cells, field, the texture data and the brick meshes.
3. **Meanwhile** the old window keeps ticking and taking edits; each edit
   box is noted.
4. **Swap** (2–4 ms):
   - The old window's water is parked.
   - The new window takes the edits made meanwhile (`EditStore::apply`, then
     rooms re-read over each box).
   - Its water catches up (`ParkedWater::catch_up`): every column whose
     water differs from the store's, or from the flood rule where nothing is
     stored, takes the current water. Only those columns go through the
     usual field update.
   - New field textures: the current one from the build, the previous one
     filled by a GPU copy.
   - The water boxes are respawned at the new origin, and the water
     uniform's `origin` is set (`field()` samples at `p − origin`).
   - Far columns the new window covers are taken, and loose water and
     outflow it covers go into it.
   - The sea's hole moves (and closes when the window is above the sea),
     and `TerrainLod::set_window` marks the old and new window chunks for a
     skirt rebuild.

   One move runs at a time.

### The cursor beyond the window

The cursor ray takes the nearer of the window's terrain and the ground
beyond it, up to 1500 units: a march over the generator's height field (2
units, then 8 bisections; about 750 `shape` calls at most, under 0.5 ms),
then the exact hit in a 2×2×2-chunk patch around it (generator plus edits,
kept while the cursor stays in it). Digging and building edit the patch
and are recorded in the store, remeshing level-0 nodes there and marking
coarse ones stale; any part inside the window is applied to it too.
Pouring there adds water to the far sim. The window doesn't need to follow the
cursor.

### Saves (version 8: the generator's regions; 7 the far sim's columns)

A save holds the store's samples, every parked column per band (the
window's parked with the rest), loose water and outflow, the far sim's
columns (water and momentum) and absorbed count, the window
origin, the spring and the camera. Loading builds the window where it
was. Older versions are refused (and moved aside at start-up). Four slots:
F6 picks, F5 saves, F9 loads while playing. A load replaces the store and
the parked water at once and builds the window at the save's origin as a
move does, but doesn't park the old window's water (it belongs to the
world being left; the tick's drains are dropped meanwhile), then marks
every terrain node for a rebuild.

## Limits (later phases)

Done since the second phase began: vertical bands, coarse nodes showing
edits (`Overlay::lay_over_step`: edits on a coarse node's lattice, their
ramps rescaled to its step), water that leaves the window flowing on
in a coarse far sim instead of vanishing, save slots, and the cursor beyond the window.

- **Water outside the window** runs coarsely, one room per 4 × 4 columns:
  caves outside keep what the window left. Rivers and the sea outside are
  held at their generated level (a river's ripples drawn flowing), not
  simulated. Loose water (fallen through a window's floor into a cave)
  isn't drawn.
  Rivers wander into ponds where they fill hollows, and don't merge.
  Far sheets follow the generator, not the edits.
- **Coarse edits are point samples** of the store on the node's lattice:
  a dig thinner than a coarse cell can vanish at that level, as thin
  generator features do.
