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
