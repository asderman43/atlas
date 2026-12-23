---
status: proposed
updated: 2026-12-07
---

# Water: a new plan

> **Status (2026-12-07): proposal, not agreed.** Every earlier water is
> deleted. The last one (volume water) is at tag `volume-water-removed`,
> and older ones are at `before-water-removal`. Nothing below is built until
> the user agrees it (the questions are in §9).

## 1. Why the last four attempts failed

| Attempt | What it drew | Why it looked wrong |
|---|---|---|
| Clipped quads | flat quads per cell, cut by the terrain | blocky; seams and curtains at every step |
| Film | the terrain's own faces pushed out | water could only be a skin; falls were 90° sheets ignoring where they came from |
| Volume (MC over 8 levels) | marching cubes over water amounts | bumps up walls, a bulge out of slopes, thin water hidden, steps per tick |
| Volume, patched | the same, clamped and eased | the clamp and the lift fight: bumps again (the user's last screenshot) |

The root cause is the same every time. **The water's surface was built from
the same coarse sample lattice as the terrain, in the same way.** One sample
is one unit. Where water meets ground, marching cubes has to decide on every
cut edge whether water or ground wins. Each rule I wrote was right in one
case and wrong in the next: on a wall, on a slope, in a thin film. Patching
the rules can't converge.

Every game whose water looks good does it the other way round:
- the water's surface is its **own smooth sheet**, at its own height;
- the **shoreline is where that sheet goes under the terrain**, drawn by the
  depth buffer, not by the mesher.

A flat lake surface can't bump. Where the ground rises above it, the ground
simply hides it.

## 2. The idea

Water is stored and simulated as **columns** (a height field), not as
voxels:
- every (x, z) of the window holds a **water depth** over a **floor**;
- the floor is the terrain's own surface there, taken from the same samples
  the terrain mesh is drawn from, so it is exact;
- water flows between neighbouring columns by the **difference in surface
  height** (a "virtual pipes" shallow-water model). That model is
  continuous: water levels out smoothly, runs downhill as streams, fills
  hollows to a flat level, and is conserved exactly.

It draws as:
1. **Surfaces:** one smooth sheet per chunk, a vertex at every column
   corner at the water's height. The terrain hides it below the shore.
2. **Falls:** where water leaves a column over a drop, a **ribbon** from the
   lip down to where it lands. It is bent along the way the water flows,
   so a fall comes off the lip in the direction its stream came from. That
   was the waterfall bug.

This is how From Dust, Cities: Skylines and Timberborn do water, and why
their water reads as water. It drops the "8 levels per voxel" look for
continuous depth (§9 Q1).

## 3. The model

### Columns and layers

- A column `(x, z)` holds **layers**: each is a stretch of open space, from
  a floor (ground top) up to a ceiling (ground bottom, or the sky).
  - Open ground has one layer.
  - A cave under a hill has two: the cave and the surface above it.
- Each layer holds a water depth `d ≥ 0`, so its surface is `floor + d`,
  capped at the ceiling.
- **Floors and ceilings come from the terrain samples.** On each vertical
  edge where the density crosses, the crossing is found with `crossing_t`,
  the exact height the terrain mesh puts its vertex at. So the water's
  floor *is* the drawn ground, to the float.
- Layers are found per column when the window is built and when an edit
  touches the column. That's the same moment the terrain remeshes.

### Flow (virtual pipes)

The model is Mei, Decaudin and Hu (2007), the standard for terrain water.
Each tick (fixed step, e.g. 30 Hz):

1. For each pair of neighbouring layers whose open spans overlap in height,
   a "pipe" carries flow:
   - the flow `f` gains `g·Δt·(surface_a − surface_b)`;
   - the flow is damped a little;
   - flow only runs where water is (`f ≥ 0` out of a layer).
2. The outflows are scaled so no layer gives more than it has.
3. The depths are updated by the net flow. The total is conserved to
   rounding.

What that gives:
- **Pools level out on their own**, through any connection: U-tubes, the
  user's "water levels from still water should balance out".
- **Streams** run downhill and keep going as long as water arrives.
- **Motion is smooth**: depths change continuously every tick, and the
  drawing interpolates between ticks (§4), so nothing steps.
- **A fall** is a pipe from a layer to a much lower one (a drop of more
  than ~1 unit between surfaces): the water pours over the lip and lands in
  the column below.

### Water that can't settle

A very thin film (`d` below ~0.02) that isn't moving evaporates: it's
removed for ever, as the user asked. That keeps slopes from staying damp
with water nobody sees.

### Springs: finite pools, infinite rivers

The user's rule: a pool that only trickles out becomes an infinite source.
In this model that is measured, not guessed from shapes:
- each still-water body (connected layers) knows its **volume** and its
  **outflow**: the flow through its pipes that leaves it over a lip or a
  fall;
- a body with volume `≥ V` whose outflow leaves through a **narrow** front
  (≤ 2 columns) for a few seconds becomes a **spring**. Its level is held
  fixed (it is refilled by what flows out), so it never runs dry and the
  stream below it never stops;
- a wide outflow (a breach: the user dug its wall away) is no spring: the
  body drains, finite water moving as a volume.

Where two streams meet, the water simply adds. "The bigger spring carries
it" falls out on its own: the bigger flow sets the level.

A river never raises still water above its outlet: water entering a
lake raises it only until it leaves over the lake's lowest lip, which is
what lakes do. If the user wants rivers to *never* raise a pool, a stream
entering a body is removed there instead (§9 Q3).

### Edits

- **Dig or build:** the touched columns' layers are found again. Water in
  space that became ground is pushed up into the layer above it, or lost if
  there's none. Water next to a new opening simply flows into it: a breach
  drains on its own.
- **F** pours water at the cursor while held (a depth per second).
- **G** takes it away round the cursor.

### The window

The sim covers the window (244 × 244 columns), and water is kept in
world coordinates like edits. Outside the window it is frozen and drawn as
it is. Moving the window resumes the columns that came inside.

## 4. Drawing

- **Surface mesh:**
  - one grid mesh per window chunk per layer, `61 × 61` vertices, a vertex
    at each column corner;
  - its height is the mean surface of the wet columns round that corner;
  - a corner with no wet column round it gets no triangles.
- **Shoreline:** a corner beside wet columns but over dry ground takes the
  wet columns' height, so the sheet runs on under the shore and the terrain
  hides it. Over a **drop** (the dry neighbour's ground is lower) it takes
  that lower ground's height instead, so the sheet bends down over the lip
  into the fall rather than standing out in the air. This is the one place
  where a bump could come back, so it has its own test (§7).
- **No remeshing per tick:**
  - the sheets are fixed grids;
  - heights live in a texture per chunk (`R16F`, 61 × 61 per layer),
    written each tick;
  - the vertex shader reads the last two ticks and blends them by the time
    since, so the water moves every frame.
  
  A mesh is only rebuilt when a chunk gains or loses wet corners.
- **Falls:**
  - a ribbon per lip column: a strip from the lip down to the landing
    surface;
  - it starts off moving the way the stream flowed and curves down
    (ballistic: the faster the flow, the further out it arcs);
  - its width and opacity come from the flow through it.
  
  Ribbons are rebuilt only when falls appear or go.
- **Shader:** water.wgsl's look can come back: ripples carried along the
  flow, fresnel reflection, foam where flow is fast and where falls land.
  Depth tints the water, since the column depth is known exactly. Shallow
  water is clear and deep water blue.

## 5. Why this fixes what the user saw

| Complaint | Why it can't happen here |
|---|---|
| Bumps up walls | The surface is a sheet at the water's height. A wall higher than it hides it; nothing is extended into the ground. |
| A bulge out of a slope below a pool | The pool's sheet is flat at its level. Below the shore the slope is above the sheet, so it hides it. |
| Thin water hidden or slab-like | Depth is measured from the real floor, a float. A film is a sheet 2 cm over the ground, with no 1-unit lattice. |
| Not smooth | Continuous depths, blended every frame on the GPU. |
| Falls ignoring their source direction | Ribbons start along the stream's own flow. |
| A pool on a hill should become a spring | Measured from its outflow, held at its level. |

## 6. Costs (estimates, to be measured)

- **Sim:** 244² ≈ 60 000 columns, about 1.1 layers each. About 4 pipes a
  layer and some 20 float operations per pipe, so ~5 M operations a tick:
  ~1–2 ms at 30 Hz on one core. Only wet columns and their neighbours are
  stepped (an active set), so it is usually far less. If not, it runs on
  the compute pool in strips, or on the GPU as a compute shader later.
- **Drawing:** a 61² texture upload per changed chunk per tick, and one
  draw per wet chunk layer.
- **Memory:** a few floats per layer: well under 2 MB for the window.

## 7. Tests and checks

- **Unit tests (pure, like the terrain's):**
  - conservation (total water constant without sinks);
  - a U-tube levels out;
  - a basin fills to a flat surface;
  - a stream on a slope reaches the bottom;
  - a breach drains a pool;
  - a notch makes a spring that holds its level;
  - layers found from samples match the terrain mesh's crossings to
    1/1024 of a unit.
- **The user's screenshots as scenes:**
  - a pool against a wall: no water above the waterline anywhere;
  - a pool on a slope: no sheet outside the terrain except over water;
  - pouring onto a hillside.
  
  The check is automatic: ray-cast the water sheet against the terrain,
  and fail any sheet point above dry ground by more than 1 cm.
- **Headless renders and a frame series** of a pour, to see the motion is
  smooth (the `pops`-style frame diff: no frame-to-frame jumps).

## 8. Steps, each shown to the user before the next

1. **Columns and layers** from the window samples, with the exactness test.
2. **The pipe sim** on a test height field: unit tests, and a headless
   example drawing columns as bars.
3. **Surface sheets** in a headless example: the wall and slope scenes,
   checked by the ray-cast test.
4. **In the game:** pour and drain, GPU height textures, blended motion.
5. **Falls** as ribbons.
6. **Springs.**
7. **Shader look:** ripples, foam, depth tint.
8. **Window moves**; saves later.

## 9. Questions for the user

- **Q1. Continuous depth instead of 8 levels per voxel?** This plan needs
  it: smoothness, no bumps, and thin water all come from it. Water still
  "fills" in visible steps if wanted (the depth rounded to eighths of a
  unit for drawing), but the recommendation is continuous.
- **Q2. Caves and overhangs in the first version?** Layers handle them,
  but surface-only (one layer per column) is simpler to get right first.
  Recommended: layers in the data from the start, drawn and tested on the
  surface first.
- **Q3. Rivers entering a pool:** raise it to its lip like real lakes
  (recommended), or vanish into it (the earlier rule)?
- **Q4. Springs automatic (§3) or placed?** The earlier rule was
  automatic, and it is kept. A key to place a spring by hand could come
  too, for testing.
