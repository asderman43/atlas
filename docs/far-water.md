# Far water: a coarse simulation outside the window

Status: **built** (`water/far.rs`, `water/parked.rs`, `demo.rs`
`step_far_water`, save v7, now v8). This note records the problem, the design as
agreed, the decisions taken and how the build differs from the proposal.

## The problem

Only the window (243 × 123 × 243 cells) is simulated finely. Before this,
outside it:

- **Parked water** waited exactly as it was left. A pond poured on a slope
  and walked away from never ran down the slope.
- **Water leaving the window** over its edge was routed by `run_off`
  (steepest descent on the generator) into the sea, a lake or a hollow in
  one step. It didn't travel, and the loose water it left in a hollow
  wasn't drawn.

The goal: water outside the window keeps flowing, at lower resolution. It
fills hollows, runs down slopes, raises lakes and reaches the sea, and it
is drawn while it does. It must stay conserving, cheap, and seamless when
the window comes back.

## Decisions

1. **Column size: 4 × 4** (matches LOD level 2).
2. **Lakes are simulated.** "All water is simulated": water reaching a lake
   raises it, and the lake drains back out over its rim until it is at its
   level again. The **sea and rivers are held at their level** (sinks):
   a coarse river has nothing feeding its head, so simulated it would just
   drain dry. Water reaching them is taken and counted.
3. **Exact until disturbed.** Parked columns stay fine and exact unless
   their water is moving when they are parked.
4. **`run_off` is replaced** entirely.

## Design as built

### Columns

`FarWater` holds `FarColumn { floor, water, flood, flux: [f32; 4] }` per
coarse column in a `HashMap`.

- **One room per column**, the surface's. The floor is
  `parked::world_ground`: the top solid sample within ±24 of the
  generator's height, with the `EditStore` laid over, so digs and builds
  outside count. Caves outside keep what the window left in them.
- **Units** are the fine sim's: a sample of depth over a coarse column is
  `CELL` = 16 · `FULL`. Volume is exact; the surface is
  `floor + water / CELL`.
- **Sparse.** A column not stored holds its flood (`Ground::flood`: up to
  a lake's level inside its rim, nothing on dry ground), as parked columns
  do. Only *awake* columns step (those that moved, and their neighbours),
  so cost follows the water that moves, not the area.
- **Flow.** Pipe flux per side with momentum: the new flux is
  `CARRY · old + GAIN · drop` (clamped to at least 0), scaled so a column
  never sends more than it has. Heads are taken at the start of a tick, and
  all moves apply at once.
- **Settling.** A dry-ground column with less than `FILM` left and no flow
  evaporates; a column back within `TOLERANCE` of its flood and still goes
  back to the flood rule. Both are counted.
- **Sinks** (`Ground::Sink`: the sea, river channels) take what reaches
  them into `absorbed`. `excess()` = held above flood + absorbed is what
  conservation counts.
- **Budget.** At most `BUDGET` = 5000 columns step a tick. With more awake,
  each tick takes the next 5000 in turn (a rotating cursor), so the water
  slows and the frame doesn't.

### Rate

5 Hz (`FAR_RATE`), **on the async pool**, one tick in flight at a time
(`demo.rs` `FarJob`). The tick takes the far water and the ground cache
with it; meanwhile `ParkedWater::far` is a stand-in *inbox* that takes what
arrives (drains, pours). When the tick lands (`finish_far`), the ticked
water replaces the inbox and the inbox is merged in (`FarWater::merge`:
its water over flood added, its absorbed count joined, what it woke
woken); edits made meanwhile are queued and change the ground then; ground
looked up on the main thread meanwhile joins the cache. What needs the
real far water lands the tick first, waiting for it (a few ms at most): a
window swap (which also releases what the tick sent into the old window
before parking it) and a save. A load drops the tick in flight, which
belongs to the world being left. The HUD shows the counts as the tick set
off, and the far sheet is rebuilt only on a frame with no tick in flight.
The budget still bounds a tick's length.

### Hand-over with the window

- **Leaving:** water drained over a side (`take_drained` / `Fall.drained`)
  goes into the far column just outside (`ParkedWater::drain`). Through a
  floor, it falls to the surface and goes into the far sim when the
  surface (`world_ground`) is below it; under a window in a band below the
  surface (a cave), it waits as *loose* water for a window over that band.
- **At a swap:** after parking, `park_moving` gives the far sim each parked
  column whose water still flows (any side's flux over `MOVING`), its water
  above flood, and drops that entry. A still pond stays parked, exactly.
- **Which columns are the window's** (`window_covers`): those whose centre
  is inside the window's columns *and* whose surface (ground, or a sink's
  level) is inside its height. Far water under a high window stays the far
  sim's: handed in, it would land on the window's floor and drain straight
  back out through it, five times a second.
- **The window as seen from outside** is a wall except its border coarse
  columns, whose head (the highest top-room surface among their fine
  columns) the caller passes in. Water flowing into the window is
  `Tick::to_window`.
- **Entering:** `to_window` water and the far columns a new window covers
  (`take_far`) are spread over each coarse column's 16 fine columns as
  *outflow* (`give`, clamped into the window: a coarse column counts as the
  window's by its centre, and the window's 243 columns aren't a multiple of
  4). `release` then puts outflow onto the top room's first cell whose
  centre is in it, or into the nearest column within 4 that has open room,
  so water at a solid border column doesn't wait for ever.
- **Edge levels:** each edge column holds up to the larger of its flood
  level and the far head outside it, so the water inside and outside meet
  level.

### Drawing

`far_mesh`: a quad per coarse column at its surface, each corner averaged
over its four columns, so running water on a slope is a slope. The column's
net flux is the flow in the UVs, so ripples run downstream as on rivers.
The lakes' material is used, with the window's hole. It is rebuilt every
second.

A lake drained through a dug rim: its columns hold less than their flood.
`FarWater::drained` lists those more than `DRAWN_DOWN` (half a sample)
below it (and `ParkedWater::drained_lakes` the
parked columns of a lake below its level, in the band holding it), the
lake's sheet is re-meshed without them (its grid is the far columns', on
the world's 4-unit lattice, so a dropped quad is exactly a far column), and
`far_mesh` draws what is left in them (`surfaces` takes columns below their
flood as well as above). Finding the parked ones takes 1.7 ms for 20 000
parked columns, only when the parked water changes. Seen in the game
(a channel dug through a lake's rim with `BEVY_VERSE_DIG`, which now wakes
the far sim where it digs, as a dig in play does): after 150 s the near
half has drawn down and meets the sheet without a gap.

### Saves (v7)

After outflow: the far columns (key, water, flux) and `absorbed`. On load
each column takes its ground again from `world_ground`.

## Tests

- `far.rs`:
  - water on a slope reaches the sea and is counted;
  - a lake rises, spreads and keeps what its rim holds;
  - a still lake is never stored, and a disturbed one goes back;
  - water reaching the window is handed over;
  - taking columns for a window returns their excess;
  - a tick over budget steps in turn and loses nothing.
- `parked.rs`:
  - drained water runs on outside and comes back into a window there;
  - moving parked water goes to the far sim, and still water stays;
  - outflow enters every column of a window, including the clamped last
    one;
  - water through a high window's floor falls into the far sim, which
    hands none of it to that window; under a cave-band window it stays
    loose; a window at the ground covers it.
- `save.rs`: far columns and `absorbed` round-trip.
- `far.rs`: an inbox filled while a tick ran merges into its result,
  conserved, and flows on; a lake whose rim is dug through to the sea
  drains into it, conserved, and reports its columns drained.
- `parked.rs`: a parked lake column below its level counts as drained, in
  its level's band only. `sea.rs`: a lake sheet leaves out its dry quads.

## Numbers

From `cargo run --release --example isosurface_bench`: 100 ponds of 3200
cells over a square kilometre, which is far more than play produces. At
the budget, a tick takes 1.2 ms on average and 2.7 ms at worst, every 0.2 s.

## Limits

Decided 2026-12-04 to stay as they are: rivers and the sea outside stay
held sinks, and cave water outside waits (undrawn, exact) for a window.

- One room per coarse column. Water doesn't flow through caves outside.
- Loose water (fallen through a window's floor into a cave below the
  surface) isn't drawn and doesn't flow until a window over its band takes
  it.
- Rivers and the sea outside aren't simulated: they hold their generated
  level.

## Films are not drawn (2026-12-06)

Far columns and parked rooms are drawn as flat opaque sheets at their
surface. A film (a sixtyfourth of a sample, the evaporation floor) lay on
sloping ground as a blue patch where the window's trace showed nothing. Both
now draw only from `sim::SHEET_MIN`, a sixth of a sample deep; the water is
still simulated and counted, only not drawn.
