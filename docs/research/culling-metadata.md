---
status: current
updated: 2026-12-24
---

# One small metadata per chunk for terrain out of sight

The record of the work on `feature/culling-metadata`: what was tried, what it
measured, and what is next. The baseline is `c43e93b` (a line of sight per chunk,
and the horizon walk from level 3 up).

## Why the flood fill drew everything

**In short: it has a bug, and the bug is not why.** Measured by
`crates/visibility/tests/flood_fill.rs`, which writes the same method again
(sharing only the samples) and compares; it was committed with the old walk still
in the tree, and leaves with it.

**The method.** Pour water in at the eye. It runs from chunk to chunk through
whatever air joins, and never turns back against a direction it took. Chunks that
stay dry are hidden. Dry means unseen, always. Wet does not mean seen: water runs
round corners, and sight doesn't.

| scene (level-0 chunks) | walk reaches | the method written again | in sight |
|---|---|---|---|
| caves under flat ground, no hole | 36 | 36 | 36 |
| the same, a hole one sample wide 183 away | 41 | 41 | 36 |
| the same, the hole 43 away, in the eye's chunk | **73 of 73** | 73 | 36 |
| two rooms, a bent slot one sample wide | 16 | 16 | 4 |
| bare hills, no caves | 84 | 84 | 10 |
| generated, hills | 104 | 104 | 34 |
| generated, mountain | 145 | 145 | 33 |
| generated, hillside | 161 of 161 | 161 | 38 |
| two tunnels touching at a corner on a chunk face | **3** | 2 | 2 |

- **The limit.** One bit says "some air joins these". It holds neither how wide the
  join is nor which way it points. Hills are one body of air, so everything behind
  a hill is wet. A hole in the eye's own chunk is worst: no direction has been taken
  yet, so nothing is ruled out below it.
- **The bug.** Where two tunnels only touch diagonally the surface between them is
  shut. Inside a chunk the labelling knows that. A chunk's face was kept as squares,
  a square set when *any* corner of it is in the space, so both tunnels set the
  square between them and the water got through. It needs tunnels a sample wide
  that touch exactly on a face: on generated ground it made 0 of the 70, 112 and
  123 chunks drawn too much. Masks of samples (61 a side) instead of squares mend it.

## Candidates, written down before coding them (2026-12-24)

**What they share.** A fan of lines goes out from the eye over the whole sphere, a few
thousand a frame, always new directions. A line goes from chunk to chunk and asks each
one's metadata: do I touch your surface, and do I stop? A chunk touched is in sight and
stays so for a while. Caves and horizon are the same question, at every level. A
chunk nobody touches keeps its metadata alone. The baseline aims lines at every chunk,
hidden ones too; a fan costs nothing for what is hidden.

**A chunk never built** has no metadata. A line that gets to one stops there and asks
for it: it is built once, its metadata is taken, and it is dropped if nothing in it is
touched. Metadata depends on the chunk's own samples alone, so an edit remakes one
chunk's (and its neighbours' where the brush reaches them), and it outlives samples
and mesh. No line proves a chunk unseen: what a bit says can be proven, that no line
was missed cannot. So all of these are *probably* unseen, but for the last two.

| | the bits | bytes a chunk | read by | expected to break it |
|---|---|---|---|---|
| **bricks** N | N³ bricks, a bit each: all samples in it solid (stops, proven), and a bit: surface in it | 2·N³/8: 16 (N=4), 250 (10), 844 (15) | stepping through bricks | thin rock (a crust over a cave, a ridge's edge) has no full brick |
| **slices** N | flat tiles on N planes along each axis, a bit: all solid | 3·N³/8 and surface bits | the planes a line crosses | the same, less: a tile needs no thickness |
| **shafts** T | for each pair of face tiles, a bit: some straight line gets through | 15·T⁴/8: 2 (T=1, Minecraft's), 30 (2), 480 (4) | one look a chunk: where it came in and went out | a small join opens a whole shaft; and surface inside the chunk isn't placed |
| **slabs** T | per T×T column, the thickest solid run: from, to | 2·T²: 128 (T=8) | the run's box | caves cut the ground into thin runs |
| **cards** T | six pictures, T×T: nothing gets through here going straight along the axis | 6·T²/8: 48 (T=8) | the face tile a line comes in by | lines at a slant pass where straight ones don't: hides what is in sight |
| **two tiers** | in sight: the samples' bits, 32 KiB. Out of sight: 4³ bricks, a bit: surface in it | 8, and 32 KiB for those in sight | as the baseline's lines; hidden chunks only ask "is there surface here" | much in sight; what is behind comes back when a line crosses its brick's air |
| **levels in one word** (the user's octree) | a word of 4³ bricks: solid; a word: mixed; a word for each mixed brick | 16 and 8 for each mixed one | stepping, coarse first | as bricks; it packs them, it doesn't say more |
| **horizon round the chunk** | 16 ways, 4 distances: how high the land stands between | 64 | the eye's height against one number | says nothing from inside a cave; an edit reaches every chunk that looks over it |
| **portals** | the openings' boxes on each face, and which pairs a line can join | ~8 an opening | walking chunk to chunk, the view narrowing | the flood fill's: a hill's air is one opening |

**What "occluded" means, and small joins.** In bricks and slices a hole opens the bricks
it runs through and no more: a line must still thread them all, so what leaks is seen
through a hole a brick wide. In shafts it opens every pair of tiles it joins. The harness
holds each to "small join", "pinhole near" and "pinhole far".

Horizon round the chunk is ruled out unmeasured: it cannot answer for an eye in a cave,
so it would need second data for caves, which the goal rules out.
