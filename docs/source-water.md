# Source water: settled water stays, flowing water lasts only while fed

Agreed and built 2026-12-04: option B; poured water that settles becomes a source;
Minecraft's infinite-source rule is **in**. You asked for water that behaves
more like Minecraft's:
- settled water stays;
- moving water is temporary;
- once its source is gone, all of it goes.

## Today

Water is a conserved volume. Every unit poured is somewhere: in a column,
parked, in the far sim, or absorbed by the sea. A stream keeps flowing after
the spring stops until its water has run downhill and pooled; nothing
disappears except films under `MIN_HEAD`.

## The rule (Minecraft's, on our columns)

Every room of water in a column is one of two kinds:

- **Source (settled):** it stays forever, whatever is around it. Sources
  are:
  - the sea, lakes and rivers' beds as generated (their flood level);
  - the spring (G);
  - water you pour (F) that comes to rest, i.e. still for a moment
    (below). A bucket in Minecraft places a source; F is our bucket.
- **Flowing:** water that left a source and is moving or spreading. It
  exists only while a path of water leads back up to a source. Cut the
  source (dig it away, switch the spring off, build a wall) and the
  flowing water downstream drains away in a few seconds, from the source
  end first, as in Minecraft.

## How, in the sim

Option **B** is recommended over a Minecraft cellular rewrite (A), because
it keeps the sim, the rendering, the parking and the far water we have.

- **A, a rewrite as levels:** each cell holds a level 0–7 recomputed from
  its neighbours, falling infinitely, spreading 7 cells. It is exactly
  Minecraft. But it throws away conservation, momentum, waterfalls,
  pressure, the far sim and `sim.wgsl`, and our 1-unit cells would make
  rivers spread only 7 units. **Not recommended.**
- **B, a feed flag on the column sim (recommended):** the pipe sim stays as
  it is. Each room gains a `source: bool`. After each tick, a pass marks
  rooms **fed**:
  - start from every source room;
  - follow outgoing flux (from a room into the rooms it is flowing into,
    over each side and down waterfalls);
  - every room reached is fed.
  
  Each tick:
  - a flowing room that isn't fed loses water at `DRAIN_RATE` (it
    "evaporates", counted in `absorbed` so the conservation tests can
    still count it), so an unfed stream shrinks back from the cut, and
    disappears in a few seconds;
  - a fed room keeps its water as now.
  
  **Settling:** a flowing room whose water hasn't moved (flux under
  `MOVING` on every side, level steady) for `SETTLE_SECS` (say 3 s), and is
  fed, becomes a source. So a pond you filled stays once it is full and
  still, even after you stop pouring. A stream that is still moving never
  settles, so it goes when its source does. This is your "settled water
  stays".
  - **Drain:** digging a hole in the side of a settled pond makes its
    rooms move again. Moving source water stays a source, though, and
    the outflow is flowing water fed by it, so the pond empties into the
    hole by real flow, as now. Only the spilled stream evaporates once the
    pond is empty and stops feeding it.
- **Infinite sources (Minecraft's 2-source rule):** left out unless you
  want it. A flowing room between two source rooms on the same level
  becoming a source would let one bucket make a lake.

## Everywhere water lives

- `sim.rs` + `sim.wgsl`: the `source` flag per room, the feed pass, drain
  and settling. The feed pass is a BFS over awake columns. On the GPU it
  runs as a few propagation iterations per tick (flowing water only ever
  needs a path from upstream, and the propagation finishes within a few
  ticks, which is fine at 20 Hz).
- **Parking:** parked rooms keep the flag. Flowing water is never parked:
  when the window moves, unfed and moving water left outside drains (it
  would anyway).
- **Far water:** coarse columns get the same flag; lakes are sources; poured
  far water settles the same way.
- **Saves:** the flag per stored room (save `VERSION` bump).
- **Rendering:** unchanged. The field already shows falling and still water
  differently.

## Tests

- A spring's stream vanishes within N seconds after the spring is switched
  off; a filled pond stays after the pour stops.
- Cutting a river with a wall drains the reach below it; the reach above
  stays. (Superseded: rivers are held at their level, see "Rivers held".)
- A settled pond dug open drains into the hole. Then the spill goes, and
  the pond's water is accounted for (absorbed + held).
- Lakes and the sea are unchanged by the pass (all sources, so the lake
  and river tests hold).

## As built (2026-12-04)

- **Sim (`sim.rs`):** `Room { source, still }`. The fed set each tick is
  every room water was poured into (`poured`), every room a source or
  inflow topped up, and every source room that moved, closed along the
  tick's moves. Unfed flowing water **thinner than `SETTLE_DEPTH`** (half a
  cell) drains `DRAIN` (⅛ cell) a tick into `vanished`. Draining deep
  unfed water too made a sloshing pond vanish before it could settle; deep
  water left behind is a pond and settles. Settling: still for
  `SETTLE_TICKS` (60 ticks, 3 s) and at least `SETTLE_DEPTH` deep. The
  two-source rule applies whether or not the room is moving (the middle of a
  pond fed from both ends never goes still otherwise).
- **Sources as generated:** flooded rooms (`restore_water`, `flood_below`)
  are sources, so lakes, rivers and the sea and anything parked or far
  that comes back as a flood stay. Parked and far water aren't flagged
  yet: water parked as stored columns comes back flowing and settles again
  if still.
- **Rivers held (2026-12-06):** fed only by `inflows` where it enters the
  window, a river ran down its reach and out over the downstream side,
  leaving a film in 40 s; leaving the window parked that film (more than a
  cell off its flood), drawn as patches on a dry bed. Now every column of a
  river's channel (`parked::river_columns`: the generated level is a
  river's, not a lake's) is a source the sim tops back up toward its level
  (`RIVER_TOPUP`, half a cell a tick), and water heaped more than that over
  the level vanishes (momentum piled it at bends, over the banks). A
  diverting ditch dug from a river fills from it without end, as in
  Minecraft; a dammed river stays full below the dam.
- **GPU tick:** not mirrored in `sim.wgsl`; V refuses the GPU tick while
  source water is on.
- **Saves:** unchanged (no flag stored): loaded water comes back flowing
  and settles in 3 s; thin films drain.
- **Checked in game:** the spring's stream goes within seconds of G off and
  the lake stays; a pond poured into a dug pit is still there 30 s after
  the pour.
