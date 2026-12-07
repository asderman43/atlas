# Volume water: finite pools, infinite rivers, marching cubes

> **Status (2026-12-07): agreed with the user and built** on branch
> `water-in-world` (`water/still.rs`, `rivers.rs`, `volume.rs`, `world.rs`;
> `examples/water_cells.rs` shows every scene). It replaces the film model
> (`docs/moving-water.md`): the film mesher and its one-cell example are
> gone. "As built" below lists what building it changed.

## What the user asked for

- Water is **finite**, Terraria-style, with **8 levels** per sample
  (Minecraft's count). Poured water falls, spreads and settles. The total
  is kept, except for water that cannot settle, which is **removed for
  ever**.
- **Still water balances**: the levels of one body even out, through any
  connection (a U-tube settles level).
- A body that only **trickles** out (a little water on a mountain top
  pouring over its lip) is a **spring**. The trickle is a **river**, and
  rivers are **infinite**: the spring never runs dry.
- A river **never raises still water**. It stops at a dead end, and where
  it reaches a pool it ends there.
- Where two springs' rivers meet, **the bigger spring** (more water)
  carries the joined river.
- Dig the ground away round a body (a breach, not a trickle) and the
  **volume moves**: finite water, flowing out and settling elsewhere.
- Drawn as a **volume**: marching cubes over the water's amounts, not
  planes.
- Waterfalls follow where they came from: every river sample keeps its
  **parent** (the sample that feeds it), so rivers are trees rooted at
  springs. The water is remeshed only where it changed.
- **F pours continuously** while held. Saves don't keep water (not wanted
  yet).

## The model

Water lives at **empty samples** of the terrain lattice and moves between
face neighbours (6-connected), as before (`docs/moving-water.md` R1, R2):
it never crosses a seal the terrain draws closed.

### Still water (`water/still.rs`)

Still water is an amount `1..=8` per sample, kept in world coordinates
(bricks of 16³), so it stays where it is when the window moves. It is
simulated only inside the window: water just outside it is frozen, and the
window's edge holds water in like a wall.

**Each tick**, every active sample, bottom up:

1. **Fall** into the sample below as far as it has room.
2. If it can't fall (the sample below is ground or full), **spread** to
   each side neighbour:
   - half its water if that neighbour is a **drop** (empty, with an empty
     sample below it);
   - otherwise half the difference, if the neighbour is at least 2 levels
     lower.

   Water at most 1 level apart is settled: nothing moves.

Moves are made at once, in order (Gauss–Seidel), so water is conserved
exactly. The side visited first rotates each tick, so nothing drifts one
way.

**Every few ticks, per body** (a 6-connected set of still water touched
since the last pass):

- **Balance.** A surface sample is one with no water above it; its height
  is `8·y + amount`. While the highest surface is at least 2 above the
  lowest place that can take water, one level moves from the first to the
  second. That place is a surface sample that isn't full, or the empty
  sample over a full one. Moving through the body like this is
  Dwarf-Fortress pressure: U-tubes level out, and film on a slope drains
  to its foot.
- **Remove what can't settle.** If no water moved in the body and its
  surfaces still differ by exactly 1 (the remainder of an uneven share),
  the higher ones lose that level. The pool is then flat.
- **Spring or breach.** The body's **outlets** are where it spills over
  its lip (see "As built" for the exact rule).
  - With at least [`SPRING_VOLUME`] levels of water and 1 to
    [`SPRING_WIDTH`] outlets, it is a **spring**. Each outlet becomes a
    river source, with the body's volume as its strength. Still water no
    longer enters it, so the body stops draining.
  - Otherwise (no outlets, or a breach wider than that) its springs go,
    and the water drains as still water.

### Rivers (`water/rivers.rs`)

Rivers follow Minecraft's rules: the existing `water/sim.rs`, its sources
being the springs' outlets.

- Levels drop by one per sample over flat ground, and falls are full, so a
  river runs downhill for ever and **stops 7 samples into a dead end**.
- **Still water counts as ground for rivers**, and a river sample over
  still water doesn't spread. A river reaching a pool ends at its surface
  and never raises it.
- Rivers are recomputed from the springs and the ground (still water
  included), so a spring that goes takes its river with it.

**The tree.** Each river sample's parent is the sample that feeds it:
- for a fall, the sample above;
- for flowing water, a side neighbour one level higher that spreads to it;
- for a source, the spring's outlet sample in the pool.

Ownership is handed out from springs in order of strength, biggest first,
so where rivers meet, the bigger spring's tree takes the joined part. The
parent gives each sample's flow (away from its parent), which the shader
carries its ripples and foam along.

### Drawing (`water/volume.rs`)

- **One value per sample**: `max(still amount, river level)` (river falls
  and sources are full, 8).
- **Density.** The value maps to a density that puts the marching-cubes
  surface at the right height inside the sample's cell (for an amount `a`
  over full water, `a/8` up the cell):
  - `a ≥ 4`: `v = 0.5 / (1.5 − a/8)`;
  - `a < 4`: `v = 1 − 0.5 / (a/8 + 0.5)`;
  - density `v·255`, crossing at 127.5.
- **Into the ground.** Terrain samples next to water take the highest
  value round them, so the water's surface runs on into the ground and
  meets it with no gap. The terrain hides the rest.
- **Meshing.** Flying edges (`isosurface::flying_edges`) meshes the water
  per window chunk, over the same 64³ buffers at stride 60 as the terrain,
  so chunks meet seamlessly. Normals come from the gradient (smooth).
- **Only what changed.** A chunk is remeshed only when a value in its
  buffer changed (still amounts, rivers, or the ground beside water). The
  entity stays and swaps its mesh.
- **Shading.** `water.wgsl`, as before. Each vertex gets the flow and the
  falling and moving flags of its wettest end sample.

## Edge cases

1. **Thin trickles.** A single falling river sample is full, so a trickle
   is drawn as a tube about a cell wide: marching cubes can't draw anything
   thinner on this lattice.
2. **A level-1 film on flat ground** settles (at most 1 level apart from
   its neighbours) and stays as a thin sheet. On a slope, balancing drains
   it to the bottom. A film on a ledge (an open drop beside it) goes.
3. **Pouring onto a slope.** A stream of at least `SPRING_VOLUME` with a
   narrow front becomes a spring: water poured on a mountain turns into a
   river, as asked. Smaller pours stay finite.
4. **Building into water** deletes the water in samples that became
   solid.
5. **Digging under a spring's pool** opens a wide outlet: it is no longer a
   spring, its river recedes, and the pool drains.
6. **A spring's outlet filled by its own pool rising.** It can't be:
   still water never enters a spring's outlet.
7. **Rivers over the window's edge** are cut there, like the still water.

## Numbers

- `SPRING_VOLUME` = 32 levels (4 full samples).
- `SPRING_WIDTH` = 2 outlets.
- Bodies are passed over every 4 ticks, at most 200 000 samples each.
- Balancing moves at most 512 levels per pass.
- F pours 8 levels (a full sample) per tick, at 20 ticks a second.

## As built (2026-12-07)

Building and rendering the scenes changed these rules:

- **Pouring raises a pool.** Pouring into a full sample goes up through
  the full water to the first sample with room. Before that, a poured pool
  stayed one sample deep. Poured water counts as moving, so a body being
  poured into isn't "quiet" and doesn't lose its remainder.
- **Waking.** A change wakes the samples beside the one above it too:
  whether water there sees a drop depends on it. Without that, a sample
  next to a drop that opened later never ran off.
- **Films on ledges go.** A quiet body that is all film (no sample over 1
  level) with an open drop beside it is removed. One level can't be
  halved toward the drop, so it never runs off. Drawn, it is a slab whose
  rounded edge bulges out over the drop (terraced slopes were striped with
  them). A film held by walls or flat ground stays.
- **Outlets** are counted only:
  - at the body's surface (within one sample of its highest surface), so
    the trickle running away below doesn't count and a breach under the
    surface drains the body;
  - beside samples that stand on the ground. Water spilling over a rim
    crosses it there; water over water beside a gap is the body's own
    column draining (a "spring" inside a well froze the water above it);
  - where water goes and then on down: a side sample with room, over a
    drop, or 2 levels lower with a drop beside it. The trickle may already
    be in it.

  A spring's own outlet keeps counting for its body (still water no longer
  enters it), or the spring would end at the next pass. A spring that goes
  wakes the water round its outlet. When a spring forms, still water in
  its outlet is removed, and the river's source takes its place.
- **Puddles.** A river that reaches a still body of less than
  `SPRING_VOLUME` takes it in: the puddle goes (a trickle's leftovers
  stopped the river from a spring that formed later).
- **Rivers take still water's changes every 4 ticks** (`FLUSH_EVERY`), as
  a set: a film sample flickering wet and dry is looked at once. They take
  only changes near river water, by the river's 16³ bricks. Otherwise the
  river recomputation cost 3 ms a tick on a busy chunk.
- **One step** (`rivers::step`): still tick → springs → river tick →
  puddles. The game and the example both run it.
- **Drawing (2026-12-07, after the user's screenshot of bumps).** The
  water's surface is kept out of places it doesn't belong, and it moves
  smoothly:
  - **Kept inside the ground.** On an edge between a ground sample and a
    *dry* open sample, a water vertex never goes past the terrain's own
    crossing (it is put `UNDER` = 0.04 of the edge inside). Running the
    water on into the ground made it come out again where the ground was
    lower than the water: bumps up walls, and a bulge out of the slope
    under a pool. Edges into wet samples carry the water's own surface and
    are left alone.
  - **Depth from the real ground.** Over ground, the surface is at the
    sim's height (the amount's share of the cell from half a sample down),
    or `FILM` (0.08) over the terrain's own surface where that is higher.
    Otherwise thin water drew under sloped ground.
  - **Eased.** `WaterGrid` keeps the drawn amount per sample, easing it
    toward the simulated each frame (`EASE` 14/s); chunks are remeshed
    while it moves, so the mesh glides instead of stepping 20 times a
    second. The example snaps (`snap`).
- **Ground under water** is full (255) (or as `column` says over ground). Ground beside water takes the highest neighbouring
  value. `WaterGrid` keeps the drawn value and flags per window sample,
  updated from the changes, and marks the chunks whose buffers hold a
  changed sample (±2) dirty. At most 6 chunks are remeshed a frame.
- **Cost.** Pouring in the game: `run_water` about 0.7 ms a frame on
  average. `water_cells -- bench` (40 springs and 10 pours on a 64³ chunk):
  about 1.4 ms a tick, 4 ms to mesh the chunk.
