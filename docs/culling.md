# Culling: what is out of sight isn't drawn

> **Replaced 2026-12-24** by one fan of lines for all of it: `docs/memory/culling.md`. This is the
> line of sight per chunk and the horizon walk that came before.

`crates/visibility` (pure, tested) and `src/visibility/` (the game). Rewritten
2026-12-22 at the user's word ("over engineered"); what was there before is
below, "What this replaced".

## The rule

**A chunk is drawn if a line from the eye gets to its surface.** (`seen.rs`)

- Each chunk remembers one point of its surface that was in sight. While a line
  still gets there, it is in sight: one line.
- When none does, points are tried at random, 8 at a time, until one is seen: one
  near the last, tops of columns (most of what is seen of a chunk is its ground,
  most of its surface caves), any surface cell. 256 in vain, and it is hidden.
- Chunks in sight, and those given up, take turns: a quarter of them a frame. One in
  doubt is looked at every frame.
- Lines step through the chunks' own solid samples (`solids.rs`), found by a grid
  of level-0 chunks round the eye, a sample at a time.

So nothing is worked out when chunks come, go or are dug: a chunk is in sight
until found otherwise. Hills, holes, cave mouths and levels need no case of
their own.

Around it (`src/visibility/mod.rs`), each frame, on the main thread:

- Looked at from where the eye is and where it will be in 0.4 s, so what comes
  into view is found before it does.
- An eye in rock sees through it from behind: nothing is hidden then. The chunk the
  eye is in is always drawn.
- Chunks are hidden whole (the user's rule), by moving their ground and seams to
  `CULLED_LAYER`: the sun sees it, so a ridge out of sight still casts its shadow. Trees
  stay: they may stand over what hides the ground.
- Buried caves not built (`docs/design/cave-lod.md`) are built once a line gets to a face
  of one.

**It can miss** a sliver of a chunk for a moment, when less than a hundredth or so
of its surface shows. It never keeps drawing what the ground hides.

## Measured

`isosurface_bench -- culling` (levels 0 to 2, all round; the truth: 4000 points a
chunk):

| view | all | before (graph, mouths, openings) | now | truth |
|---|---|---|---|---|
| hillside | 10409 k | 2660 k | 2364 k | 2364 k |
| mountain | 10742 k | 1811 k | 1425 k | 1425 k |
| hills | 10730 k | 2732 k | 1664 k | 1694 k |
| far range | 10287 k | 1917 k | 1198 k | 1220 k |

- **Time:** 0.04 to 0.13 ms a frame there; in the game, 0.4 ms (median) flying at
  20, 0.65 at 100, with all it does round it. Before: 1.3 ms a pass, and 0.13 on
  the frame.
- **Picture:** on/off the same pixels in seven views, a dug world among them. Moving, 24
  frames in four places: they differ no more than two runs with it off.
- **Code:** about 9400 lines less.
## Far terrain: the horizon walk (2026-12-22)

At the user's word: from level 3 out, what the horizon walk doesn't touch
isn't there, neither drawn nor in memory, and it may cheat.

- **The walk** (`far.rs`): 256 lines from the eye over the generator's heights on
  a 32-unit grid, each keeping the steepest slope so far, touch the nodes of the
  3D grid whose ground lies above it. No caves, overhangs or edits: a tower
  built on far land behind a hill isn't seen over it. About 0.3 ms an eye, off
  the frame, when the eye has moved 16 units or turned.
- **Ahead.** It looks from the eye, where it will be in 2 s, and half-way, so
  nodes are built before they show; one coming over the horizon is built before
  anything else. Left behind it, a node is kept 3 s.
- **Checked** against fine lines over the same heights: 18 of 108,082 points in
  sight missed, 429 nodes touched where 371 are in sight. Against every far node
  built (`ATLAS_ALL_FAR=1`): 4 of 6 views the same pixels, the others 12 and
  626 of 921,600. 14 to 27% fewer nodes, 15 to 23% fewer triangles in
  memory. Flying, one to five far nodes are missing for about half a second when
  setting off from a standstill, hardly ever after.

## Looking at it (F4)

F4 (console `freeze`) holds the culling, the streaming and the window where the
camera is; the camera flies on. F3 changes the lines: chunks (green drawn, orange
hidden, grey caves not built), sight (from the eye to the point of each chunk in
sight), all, none. The chunk in the middle of the screen is named: drawn, with a
yellow line to the point in sight; hidden, with red ones to where lines to it are
stopped. F7 goes on to no meshes at all. `src/visibility/probe.rs`.

## What this replaced

In git up to `26a2dfc`, with the documents that go with it (`docs/occluder/`,
`docs/visibility.md`, `docs/cave-mouths.md`, `docs/research/cave-occlusion.md`). In
order, each to mend the one before:

1. A walk over the open spaces of chunks: what no way through air leads to is
   hidden. Caves that open to the air led everywhere.
2. The same with a range of directions a space (cones, narrowed at each opening).
   One range for a cave and the sky it opens to was every way.
3. Straight lines inside chunks that were dug; then caves split from the sky at
   their mouths; then openings only where a line of sight gets to them.

The last step is what worked, and it needed none of the rest: a line to an opening
says as much as a line to the chunk.

Also tried: Bevy's GPU occlusion culling (`ATLAS_GPU_CULL=1`, slower here), rock
drawn into a depth cube, horizons by sector, octants and zones with full faces.
