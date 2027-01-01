---
status: done
updated: 2027-01-01
---

# Chunks of half the resolution, over the same ground

## Goal

A chunk covers the ground it covers today with a quarter of the surface samples: 30 cells a side, 2 units each, where it
had 60 of 1. Levels, distances, chunk boxes, trees and what is culled stay as they are.

## Data

| what | now | after |
|---|---|---|
| a chunk's buffer, `CHUNK`³ of `u16` | 64³, 512 KB | 34³, 77 KB |
| its own cells, `STRIDE` | 60 | 30 |
| units a sample at level L | `2^L` | `2 · 2^L` |
| the window, 4 x 2 x 4 chunks | 244 x 124 x 244, 14 MB | 124 x 64 x 124, 1.9 MB |
| a saved chunk, unpacked | 60³ | 30³ |
| an edit brick, 16³ | 16 units a side | 32 units a side |
| ground meshes | 93 to 105 MB | 35 to 49 MB expected |

34 and not 32: `APRON` takes 2 samples on each side, and 28 cells don't divide 60 units. A row still fits one `u64`.

## Design

- **One constant, `VOXEL: i32 = 2`**, units a sample at level 0, beside `CHUNK` in `atlas-voxel`, so that the mesher has
  them too. `atlas_world::terrain` passes them on.
- **Two spaces, told apart by what a thing is.** *World units*: every `NodeKey` box, every point, length and box outside a
  buffer, the whole face of `EditStore`. *Samples*: places in a buffer or in `Terrain`'s grid, and only those.
  - `NodeKey`: `step() = VOXEL << level`, `size() = STRIDE · step()`, `min() = index · size + ORIGIN`, where
    `ORIGIN = 2` units. So each chunk owns the very box it owns today; `sample_origin() = min() - APRON · step()`.
    Every sample of every level lies at an even world place.
  - `Terrain`: `origin()` is the world place of sample 0. `density_at`, `raycast`, `brush` and `brush_fits` take world
    points and lengths. `get`, `set`, `dims` and the boxes of `brush` and `record` are samples; one helper turns such a box into world.
  - `EditStore`: takes and gives world places on the lattice (`debug_assert`), keeps its bricks by sample.
  - `at_step(s, step)` rescales from `VOXEL`, not from 1; "step == 1" means "level 0" and becomes `step == VOXEL`.
- **The generator stays as it is.** It takes a step already; level 0 now asks for 2, the step level 1 had.
- **Mesher:** `N` is `CHUNK`. Masks keep the quick way for 34 a row (32 and 2).
- **Culling:** `Words` stays a tree of 64³; past the last sample it repeats it, so rock stays rock and costs nothing.
  A line is scaled by `CELLS / size`, which is right as it is; places that take `STRIDE` for units take `NodeKey`'s box.
- **Old saves, 60³ a chunk.** The chunk boxes are the same, so chunk `c` stays chunk `c`.
  - Region files go to version 3, the folder to `FORMAT` 2, so that an older atlas leaves them alone.
  - Read from version 1 or 2, a chunk keeps every second sample of its *edits*, rescaled (`at_step`), over the generator's;
    an untouched chunk is dropped, as the generator makes it again.
  - **Nothing of the old world is deleted:** before the first save over it, its folder's `chunks/` and `world.bvs` are kept beside it
    as `before-half/`. Detail finer than 2 units is lost in the game, not in that copy.

## Result

- **Agreed 2027-01-01**, in the user's words: "make our chunks have less resolution with 32 samples instead 64,
  same distance tho so we save memory", "in a seperate branch", and of two ways shown with numbers: "Coarser everywhere".
- *Measured before* on `dev`, release, 1280x720, one run a view, the detail of this plan tried by a throwaway switch
  (split at half the distance, nothing finer than level 1). Ground meshes: 93.0 to 34.7 MB over the cliff
  (`60,100,85,22,48,30`), 104.9 to 48.5 MB in the hills (`-400,60,500,-300,45,400`). Working set 516 to 487 MB.
- **Built 2027-01-01**, tasks 1 to 6. *Measured*, release, GTX 1060, i5-9400F, 1280x720, the same code with 64 samples a
  unit apart against 34 two apart:

  | | 64 | 34 |
  |---|---|---|
  | ground meshes, cliff (2 runs) | 91.6, 90.1 MB | 20.5, 20.2 MB |
  | ground meshes, in flight over hills (2 runs) | 123.1, 124.3 MB | 28.0, 28.8 MB |
  | working set, cliff | 532, 493 MB | 455, 411 MB |
  | working set, in flight | 598, 577 MB | 478, 426 MB |
  | main pass on the card, in flight | 1.68, 1.45 ms | 0.31, 0.31 ms |

  Part of the working set is the column cache, now 256 blocks of `CHUNK`² (some 37 MB less, *calculated*). Frames in flight are held
  to 80 a second by the cap in both. Single stutters of 100 to 270 ms came in both alike, at no fixed place: something else
  on that machine.
- **No holes:** the cliff with a pit and the hills are to the pixel what they are with every chunk built and the culling off.
- **What is lost to the eye:** far mountains are smoother than in the trial above, and where grass, dirt and rock meet on slopes the edge is
  more jagged.
- An old world loaded, saved and loaded again in the game: its copy is byte for byte the old files.
- No sums had to be made anew: `golden` keeps none, it prints them. That a sample goes by its place and step alone is held by
  `a_block_matches_the_window_where_they_overlap`.

## Left out

- Light spreads a level a *sample*, so at level 0 it reaches twice as far into a cave as today, as level 1 does now.
- The light and day branches (`feature/vertex-lighting`, `feature/two-suns`) have 64 written in shaders. They are not in `dev`;
  whoever joins them to this does that there. (Far chunks came into `dev` meanwhile and go by `CHUNK`; their cache on disk is
  made anew, as its key holds the sources.)

## Tasks

| # | what | agent | check |
|---|---|---|---|
| 1 (done) | `crates/voxel`, `crates/mesh`, `crates/visibility`: every 64, 60, 61, 62, 63 that means a chunk comes from `CHUNK`; masks and `Words` right for 34 as for 64. `CHUNK` still 64 | implementer | their tests, with new ones at 34; `mesh_speed` the same meshes, no slower |
| 2 (done) | `crates/world`, `src`, `examples`: samples and units told apart as above. `CHUNK` 64, `VOXEL` 1, `ORIGIN` 2 still | implementer | all tests, golden sums unchanged |
| 3 (done) | The switch: 34 and 2. Tests that name old numbers; golden sums made anew, only after a test shows level L's samples equal the old level L+1's at the same places | implementer | all tests, clippy |
| 4 (done) | Old saves | implementer | a world written by the old code, kept as a test file, loads with its edits; the copy is there; a cut-off copy harms nothing |
| 5 (done) | Measure and look: bytes, working set, build time, pictures, digging, seams | main chat | numbers here |
| 6 (done) | `docs/memory` | docs-writer | `check_docs.py` |

1 and 2 may run together: they share no file but the constants, which task 1 puts in `crates/voxel` first.

## Risks

- A place that mixes the two spaces compiles. Tasks 1 and 2 change nothing that can be seen, so what goes wrong after 3 is such a place.
- Thin walls and narrow passages under 2 units go or close. Level 1 shows today how that looks.
