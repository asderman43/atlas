# World generation and LOD

The demo was one dense 4×1×4-chunk grid (244×64×244 samples) with fog at 520
units: a diorama. This plan turns it into a world that reaches the horizon,
in line with the art direction (*near: Ocarina of Time 3D; far: Breath of the
Wild vastness*), without giving up anything the near terrain has: edits
and bit-identical chunk seams.

Status: built (December 2026). Numbers and test names are in the README
("World generation", "LOD and streaming"). Where the build
departed from the plan, the plan below says so.

## The split: a play area inside a generated world

- **Play area (the window).** It stays a dense, editable `Terrain`, grown to
  4×2×4 chunks (244×124×244) so mountains fit. Edits are limited to it.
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

## Generation v2

The old generator was value noise (blobby, grid-aligned) and concentric
terraces with one step height.

- **Noise.** Gradient noise in 2D and 3D, with integer hashing, replacing
  value noise, plus fbm, ridged multifractal (each octave weighted by the
  one before, so valleys stay smooth while crests stay sharp), and domain
  warping.
- **Height, all in world units:**
  - *Continent* (a 2400-unit warped fbm) sets high land against low
    ground. It is raised within ~600 units of the window.
    - *As built:* 9000 units since the regions (`docs/regions.md`).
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
  - *The start valley*: at a fixed world position, with massifs round it.
- **3D features.**
  - *Overhangs*: rock gets 3D noise added to its distance (amplitude 3,
    wavelength 22), so cliffs lean out and hollow in.
    - *As built:* the noise applies to all rock, not just steep rock. Its
      vertical slope stays below 1, so on gentle ground nothing lifts off.
      A finer noise (wavelength 10) crumpled every face and was dropped.
  - *Caves*: tunnels where two 3D noises are both near zero, only inside a
    cave mask and between 3 and 42 units under the surface (`CAVE_DEPTH`). Some break out
    through hillsides.
- **Distance, not steps.** The result is an approximate signed distance.
  `density_from_distance(distance / step)` keeps the ramp about two samples
  wide at every LOD step, so a coarse chunk is as smooth as a fine one, not
  a staircase.
- **Materials.**
  - Grass on gentle ground; dirt in noisy patches and under the grass.
  - Sand in dry lowland patches (since the biomes, in deserts).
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
  - *As built:* `K` = 1.5 at first (about 12–18 px per triangle), now
    `SPLIT` = 1.0 (about 18–27 px at 1280–1920 px across: 1.5 drew more
    triangles over forest than the laptop GPU draws at 120 fps), merge at 1.25,
    view radius 3400, nothing above y = 480 (720 since the great peaks). Before that cap and with
    `K` = 2, the octree split the empty sky as finely as the ground: over
    1300 leaves instead of about 600.
  - Nodes touching the window always split down to `L = 0`: edits need
    full resolution there.
  - Balanced: leaves sharing a face are at most one level apart
    (`lod::balance`, after the split; transition cells need it). Round a
    camera near the window distance alone keeps to it, so it adds no nodes
    there (7700 leaves over 12 cameras either way, `select` 17 → 65 µs);
    the window's forced splits seen from far off and the merge hysteresis
    broke it (a level-0 node beside a level-2 or 3 one). Edges and corners
    too would add 13 % coarse nodes, so they aren't balanced.
- **Empty nodes.** Each node's column heights give a height range, cached
  per `(L, x, z)` so a vertical stack shares it. A node wholly above the
  terrain (plus the overhang margin), or wholly below the deepest cave, is
  known empty without filling its buffer.
  - *As built:* `BoundsCache`. When the cache already knows a node is
    empty, the stream installs it as empty with no task at all. It also
    holds a `ColumnCache`: the columns of the last 256 footprints asked
    for, so the nodes of a stack that need filling share them.
  - Roots come in two rows, y index 0 and −1, so ground dug or generated
    below y = 2 is drawn beyond the window too. Nothing is generated below
    `GROUND_FLOOR` (−124 since the deeper world: the lowlands bottom out at
    `BASE_LEVEL` − 11, and the deep caves close above `DEEP_FLOOR`, −116), so a node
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

## Camera and atmosphere

- Far plane 12 000. (A sky dome of radius 10 000 went with the sky on
  2026-12-12: far terrain fades into the clear colour.)
- Fog from 260 to 3200 units.
- Shadows: only `L ≤ 2` nodes cast them. *As built now:* 2 cascades end at
  450 (`loading.rs`; 3 with `ATLAS_EXP=fullshadows`).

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
  below the band holding `DEEP_FLOOR` (−120..0: the deep caves). Bands
  never overlap.

### Building in the background

A move rebuilds about 7 M samples, with generation split over every core.
On the main thread that was a visible hitch, so:

1. **Trigger.** The main thread takes a copy of the edit store (cheap,
   `Arc` bricks).
2. **Build on the async pool.** The new window's terrain: generator, then
   the store's samples in its box.
3. **Meanwhile** the old window keeps taking edits; each edit box is noted.
4. **Swap:**
   - The new window takes the edits made meanwhile (`EditStore::apply`).
   - `TerrainLod::set_window` marks the old and new window chunks for a
     skirt rebuild.

   One move runs at a time.

### The cursor beyond the window

The cursor ray takes the nearer of the window's terrain and the ground
beyond it, up to 1500 units: a march over the generator's height field (2
units, then 8 bisections; about 750 `shape` calls at most, under 0.5 ms),
then the exact hit in a 2×2×2-chunk patch around it (generator plus edits,
kept while the cursor stays in it). Digging and building edit the patch
and are recorded in the store, remeshing level-0 nodes there and marking
coarse ones stale; any part inside the window is applied to it too. The
window doesn't need to follow the cursor.

### Saves

A save holds the edited terrain (now as whole chunks in region files,
`world/regions.rs`), the window origin and the camera; later versions add
felled trees, torches and the time of day (still written, as the constant
`persist::SAVED_TIME`, and ignored on load since day-night was removed).
Loading builds the window where
it was. Four slots: F6 picks, F5 saves, F9 loads while playing. A load
replaces the store at once and builds the window at the save's origin as a
move does, then marks every terrain node for a rebuild.

## Limits (later phases)

Done since the second phase began: vertical bands, coarse nodes showing
edits (`Overlay::lay_over_step`: edits on a coarse node's lattice, their
ramps rescaled to its step), save slots, and the cursor beyond the
window.

- **Coarse edits are point samples** of the store on the node's lattice:
  a dig thinner than a coarse cell can vanish at that level, as thin
  generator features do.
