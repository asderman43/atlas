---
status: current
updated: 2026-12-28
---

# Chunk size, voxel size and LOD levels stay constants

**Decided:** 2026-12-28, by the user. **Built, then taken out:** `77ffa83` and `122af44`, in the history of `feature/yaml-world`.

They were settings for a day, in a YAML file built into the program. Generation and materials stay in YAML, with
the world lab (`docs/plans/world-lab.md`) to see a change at once.

**Why not read at the start, as the generator's values are.** The compiler needs the chunk size. Read at run time, rows of bits
(masks) took 1.37 to 1.44 times as long, slopes 1.8 to 2.0 times and cut cells 1.1 times. The generator's values cost
1.6 % of a chunk.

**So the file was read when compiling:** every change meant building again, which is no better than changing a constant.

**What other sizes gave** (terrain triangles in view, `--view "60,100,85,22,48,30"`):

| Chunk, voxel, levels | Triangles |
|---|---|
| 64, 1, 7 (as it is) | 321 k |
| 64, 0.5, 8 | 528 k |
| 64, 0.25, 8 | 954 k |
| 64, 2, 6 | 180 k |
| 32, 1, 8 | 99 k |

A chunk's level goes by its distance in chunk widths, so chunks of 32 lose detail at half the distance, and small voxels are
fine only near by.
