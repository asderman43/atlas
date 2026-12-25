---
status: current
updated: 2026-12-25
---

# Objects over chunk borders, measured

For `docs/plans/object-visibility.md`. The prototype is on the branch `experiment/object-visibility`. Machine: i5-9400F, Windows 11, shared with other work.

```bash
cargo run --release -p atlas-visibility --example object_visibility             # all, 86 s
cargo run --release -p atlas-visibility --example object_visibility -- hills    # one scene; or walk, or time
cargo run --release -p atlas-visibility --example object_visibility -- rules    # the rules by the fan's lines, 60 s
cargo run --release -p atlas-visibility --example object_visibility -- moving mountain    # or hills, hillside: 50 to 150 s
cargo run --release -p atlas-visibility --example object_visibility -- levels   # after a change of level, 90 s
cargo test --release -p atlas-world rim                                         # trees by their columns
```

## How

- **Scenes**: ten, 602 to 737 chunks of all levels each. Five of the game's land with its own trees; five made.
  Buildings (towers, halls, L shapes, bridges, 12 to 240 long) and hanging things (4 to 162) are made up,
  by fixed rules. Tree shapes are copied from `src/render/foliage/trees.rs`.
- **Shown**: the game's fan after 240 passes at rest, looking all round, plus the chunks of air it knows.
- **Truth for the rule**: every triangle cut by the six sides of every shown chunk. The ways compared use another
  test (separating axes), and no code of the truth.
- **In sight**: ground and objects drawn into a cube of 1024 pixels a side round the eye; 3 pixels count.
  Cracks between levels aren't closed there.
- The counts are the same in every run. Times are the best, middle and worst of three on one thread.

## All scenes

46,732 objects with 1,088,519 triangles are asked for by the rule. 20,017 of them are in sight, and 23 more
that it doesn't ask for.

| way | missed | drawn | too much | triangles too much | units drawn | in sight, not drawn | bytes |
|---|---|---|---|---|---|---|---|
| all neighbours (the baseline) | 1 | 76,620 | 29,889 | 603,721 | 672 | 1 | 497,018 |
| the same, ground alone | 4 | 67,282 | 20,554 | 307,867 | 584 | 4 | |
| a chunk, by the sides reached over | 1 | 65,392 | 18,661 | 342,256 | 454 | 10 | 133,378 |
| blocks of half a chunk | 0 | 54,064 | 7,332 | 115,855 | 1,263 | 17 | 236,578 |
| one box an object | 0 | 46,752 | 20 | 1,249 | 46,752 | 23 | 5,187,566 |
| a box a primitive | 0 | 46,750 | 18 | 317 | 46,750 | 23 | 5,167,826 |
| chunks touched, an object | 0 | 46,749 | 17 | 310 | 46,749 | 23 | 5,161,846 |
| **chunks touched, in groups** | 0 | 46,749 | 17 | 310 | 2,430 | 23 | 1,027,414 |
| the same, ground alone | 9 | 46,738 | 15 | 166 | 2,424 | 26 | |
| the same, every chunk of air | 0 | 46,751 | 19 | 9,710 | 2,432 | 23 | |
| and what is over 18 tall in known chunks | 0 | 47,082 | 350 | 126,938 | - | 13 | |
| and chunks a line goes through | 0 | 69,514 | 22,782 | 416,170 | 3,404 | 0 | |
| and all known chunks | 0 | 76,670 | 29,938 | 591,264 | 3,711 | 0 | |

- "Ground alone" leaves out chunks of air. The rule is always scored with them.
- The 17 are the trees' 0.36 units for the wind, and the turning room of far cards.
- With one whole mesh for each shown chunk and groups only for hidden ones, the 2,430 units are 329 meshes and 289
  groups: 618. That stores 364,398 of 1,927,162 triangles twice.
- "Chunks a line goes through" was found with 30,000 lines of the test's own. By the fan's lines: the next part.
- Bytes are of the lists alone, over 6,489 chunks.

## The one rule, by the fan's own lines

The fan notes which chunks with surface its lines **from the eye** go through and out of again (`Fan::seen_through`):
those for what is in sight now, and those aimed at a crest from the eye. Lines from round the eye and its
way ahead (`Close`, `Near`, `Know`) don't count, as the eye may not see there. Some, on the move, start where
the eye is 0.15 s later; they count, as it does for the ground.

The rules: **strict**; **one**, any chunk gone through; **height**, only what stands as high as the lowest line there;
**height with room**, the same with a fifteenth of the chunk's height to spare; **cells**, only what touches one of the
chunk's 4 x 4 x 4 parts a line went through; **30,000**, the one rule by the test's own lines.

**What it costs the pass** (`isosurface_bench -- replay`, us, mean of 21 scenes, three runs by turns; the digest is
1b01d126d9de21bb in all). Built without Bevy: the replay's own files in a small crate outside the repository, with
Bevy's math and collections, on the crates before and after.

| noted | at rest | moving |
|---|---|---|
| nothing (before) | 392 / 393 / 381 | 465 / 466 / 450 |
| the chunk | 405 / 404 / 393 | 480 / 480 / 467 |
| and the lowest line | 408 / 405 / 394 | 491 / 482 / 468 |
| and the cells | 505 / 492 / 490 | 592 / 577 / 575 |

**At rest, 600 passes.** Lost: in sight in 3 pixels or more and not drawn. Triangles against the strict rule's.

| rule | hills: lost, times | hillside | mountain | ten scenes: lost, times | objects drawn | without "high up" |
|---|---|---|---|---|---|---|
| strict | 4, 1 | 15, 1 | 3, 1 | 23, 1 (1,106,239) | 48,062 | 1 |
| one | 0, 3.28 | 0, 2.35 | 0, 1.28 | 0, 1.36 | 69,514 | 1.86 |
| 30,000 | 0, 3.28 | 0, 2.35 | 0, 1.28 | 0, 1.36 | 69,514 | 1.86 |
| height | 0, 1.25 | 0, 1.24 | 0, 1.05 | 0, 1.05 | 48,798 | 1.13 |
| **height with room** | 0, 1.51 | 0, 1.43 | 0, 1.08 | 0, 1.10 | 52,560 | 1.23 |
| cells | 0, 2.05 | 0, 1.43 | 0, 1.04 | 0, 1.13 | 55,814 | 1.30 |
| all neighbours | 0, 3.26 | 0, 2.35 | 0, 1.95 | 1, 1.53 | 76,620 | 2.26 |

- The strict rule's 23: 13 trees and 10 buildings, 19,521 pixels in all, 4,639 at most.
- "High up" all is in sight, and in the caves and the small scenes but "across a level border" all the rules but
  neighbours draw the same. There: strict 1 lost (a building, 449 pixels); one 2.44, height 1.15, with room 1.35,
  cells 1.84.
- **After 60 and 180 passes** the ten scenes are nearly there: one 1.38 and 1.38, height 1.05 and 1.06, with room 1.10
  and 1.11, cells 1.12 and 1.13. Lost: strict 23, cells 1 (a building, 13 pixels, till pass 497), the others 0.
- **How long until an object in sight is drawn**, from nothing known, in passes, at the middle and the last: hills 7 and
  11, hillside 9 and 14, mountain 9 and 26 (height with room). The strict rule: 7 and 11, 10 and 14, 9 and 16, but for
  those it never draws. None went away again at rest, by any rule.

**In whole groups.** Above, each object is judged alone. The plan draws the objects of a chunk that touch the same
chunks as one, so a group shows if its highest does. Height with room, 600 passes:

| groups | hills | hillside | mountain | ten scenes | groups drawn |
|---|---|---|---|---|---|
| strict | 1 | 1 | 1 | 1 | 1,271 |
| one | 3.28 | 2.35 | 1.28 | 1.36 | 1,747 |
| height with room | 2.05 | 1.75 | 1.09 | 1.17 | 1,431 |
| the same, cut by height, 4 bands a chunk | 2.01 | 1.60 | 1.09 | 1.15 | 1,595 |
| 15 bands | 1.66 | 1.54 | 1.08 | 1.12 | 2,121 |

**On the move**, after 180 passes at rest: what is really in sight is looked at every 15 passes, and lost and triangles
are summed over the looks. The chunks stay as chosen at the start.

| rule | hills, 20 a second | hills, 100 | hillside, 20 | mountain, 20 | most pixels | longest in sight, not drawn |
|---|---|---|---|---|---|---|
| looks | 20 | 10 | 20 | 20 | | |
| strict | 53, 1 | 72, 1 | 47, 1 | 48, 1 | 9,965 | 263 passes |
| one | 0, 3.36 | 0, 1.84 | 0, 1.73 | 0, 1.18 | 0 | - |
| height | 2, 1.30 | 11, 1.14 | 8, 1.14 | 30, 1.01 | 862 | 34 |
| **height with room** | 0, 1.52 | 0, 1.29 | 0, 1.27 | 6, 1.03 | 106 | 7 |
| cells | 0, 1.91 | 2, 1.43 | 2, 1.23 | 6, 1.02 | 155 | 30 |

- **Flicker**: by the strict rule 14 objects in sight went away; by the others none that was in sight at both looks round
  it. Of those out of sight, 850 to 4,350 a run went and came back within a second by any rule but the plain one
  (0 to 5,130): seen by no one, but work, and a crossfade each.
- **When chunks change level** (hills, 8 stops of 50 units, 396 chunks): 4,940 times something was in sight, in two looks
  a stop. Two passes after, the one rule lost 12, with height 13, with room 12, the strict one 42; 20 passes after, 0, 1,
  0 and 24. A chunk asked for is built by the next pass here; in the game it takes longer.

## By scene

| scene | asked for | own chunk hidden | in sight | too much: neighbours | groups | in sight, not asked for |
|---|---|---|---|---|---|---|
| hills | 2,908 | 79 | 39 | 8,595 | 3 | 4 |
| hillside | 4,824 | 128 | 188 | 8,617 | 12 | 15 |
| mountain | 12,423 | 121 | 2,021 | 11,437 | 2 | 3 |
| high up | 25,439 | 0 | 17,338 | 0 | 0 | 0 |
| in a cave | 76 | 7 | 24 | 403 | 0 | 0 |
| tree behind a ridge | 6 | 5 | 2 | 0 | 0 | 0 |
| hangs from a hidden ceiling | 2 | 2 | 2 | 0 | 0 | 0 |
| hangs through a whole chunk | 1 | 1 | 1 | 0, and misses it | 0 | 0 |
| across a level border | 8 | 1 | 7 | 16 | 0 | 1 |
| halls full of stalactites | 1,045 | 21 | 418 | 821 | 0 | 0 |

The 23 in sight and not asked for: 13 trees (5 to 772 pixels) and 10 buildings (13 to 4,639). All stand in
hidden chunks whose samples the fan knows.

## On the move

24 stops over 1.2 km of hills: 1,477 chunks came by a change of level, 148 trees were felled, 24 buildings grew.
287,262 objects asked for, summed over the stops: none missed, 259 too many. The lists kept up all the way drew the same as lists
made afresh at each stop.

An earlier run missed 375. That was the test's fault: it brought back the old objects of a chunk that went and came again.

## Times

Hills: 11,930 objects of 108 chunks; 180 passes on the move, 72 chunks shown or hidden. In us.

| way | lists, a chunk | lists, an object | keeping up, a pass |
|---|---|---|---|
| all neighbours | 4.10 / 4.18 / 4.55 | 0.05 / 0.05 / 0.05 | 0.027 / 0.027 / 0.030 |
| by sides | 58.3 / 58.4 / 63.2 | 0.44 / 0.44 / 0.47 | 0.024 / 0.025 / 0.026 |
| blocks | 14.7 / 15.5 / 16.6 | 0.14 / 0.15 / 0.15 | 0.025 / 0.026 / 0.027 |
| one box | 19.7 / 21.0 / 21.9 | 0.26 / 0.27 / 0.28 | 0.065 / 0.067 / 0.094 |
| a box a primitive | 20.6 / 21.2 / 21.6 | 0.27 / 0.29 / 0.30 | 0.066 / 0.066 / 0.093 |
| touched, an object | 40.8 / 41.2 / 42.0 | 0.48 / 0.49 / 0.50 | 0.064 / 0.065 / 0.067 |
| **touched, in groups** | 49.2 / 49.9 / 50.7 | 0.47 / 0.48 / 0.49 | 0.027 / 0.028 / 0.029 |

The first two and the blocks also need new lists when a chunk beside them changes level; the others don't.

## Knowing the objects of a chunk never built

Eight chunks a level, nothing cached. In us, a chunk.

| level | samples, mesh and trees | samples and trees | trees that reach out, by columns |
|---|---|---|---|
| 0 | 63,792 / 64,277 / 64,541 | 56,353 / 56,428 / 56,446 | 133 / 133 / 133 |
| 1 | 62,938 / 63,131 / 63,944 | 51,620 / 51,807 / 51,846 | 696 / 696 / 716 |
| 2 | 45,471 / 45,555 / 48,550 | 37,146 / 37,192 / 37,244 | 2,509 / 2,527 / 2,533 |
| 3 | 33,108 / 34,819 / 51,610 | 27,210 / 27,718 / 27,864 | 2,162 / 2,167 / 2,173 |
| 5 | 16,503 / 16,605 / 23,675 | 14,856 / 14,869 / 14,943 | 17,244 / 17,440 / 20,656 |

- **Exact**: 586 chunks (two scenes share a place, so some count twice), all those with trees in the five scenes of the game's land, each taken as never built with
  all round it shown. 4,214 trees reach out; every one was found, and nothing that isn't there.
- **At rest it was never needed**: 58 to 115 never-built chunks beside a shown one in the four scenes above
  ground (66 in the cave), and no tree reached out of any. The baseline has to build them all to know that; the columns took
  96 to 156 ms in all above ground.
- **Hanging things did need it**: 23, in 16 never-built chunks of the four cave scenes, were asked for by the rule.
  The table above counts them as known. Unknown chunks over a shown one: 36, 14, 14 and 185.
- Four columns 60 units under the ground take 73 us. With 25 places a chunk, that is some 2 ms (an estimate).

## In the game

Built for trees on `feature/object-visibility`, against `c7250e7`, on the same machine (GTX 1060, Vulkan, "GPU
preprocessing is fully supported"). Eight views at rest: two fixed ones and six of a forest behind a ridge, found by a
search for trees whose top is in sight and whose chunk's ground isn't.

| | before | after |
|---|---|---|
| pixels missing at rest, 8 views | 16 (a tree's tip over a ridge), 7 views 0 | 0 |
| that view 5 more times | 0 | 0 |
| 12 more views at rest | 0 | 3 (ground, not a tree) |
| trees and grass there, thousand triangles, summed | 5,670 | 5,752 |
| of these drawn | all | 5,358 |
| tree meshes, mean a view | 138 | 713 |
| the pass, mean, us | 564 | 575 |
| flight of 40 s, median frame, three runs, ms | 2.79 / 2.76 / 2.75 | 2.78 / 2.85 / 2.71 |
| 99th percentile | 4.6 / 4.7 / 4.3 | 4.9 / 4.6 / 6.2 |
| worst | 57 / 59 / 11 | 28 / 14 / 28 |
| the culling in the frame, us | 101 | 152 |

- **Before lost little**: lines from up to 40 over the eye kept most of these chunks built, and all trees of a built chunk
  were drawn. So the rule is no great saving either: 6 % fewer triangles, up to a half behind a near hill.
- The flights: runs the desktop held to 17 ms a frame were done again. One more run after, 12,420 frames of some 13,600,
  had a median of 3.00 and a 99th percentile of 6.5.
- Looking for chunks to ask takes the frame 0.54 ms (median; 1.5 at most), ten times a second.
- Groups apart by every finest chunk were 1,281 meshes at the first view; by chunks of about their own size, 803.
- After these measurements the search for trees was made smaller (one task at a time, not two); the flights were not flown again
  with it, but for one run.
- **On the move** (40 frames beside one with everything built): no tree was seen to be late. Ground was, before and
  after alike, and differently each run: 0 to 633 pixels before, 0 to 599 after, six runs each.

## Not tested

- In the game: draw calls in a capture, DX12, how late an object appears in frames, a slower machine.
- Hanging things and buildings from a generator, since there is none; objects moving each frame.
- The prototype's fan while it looks one way, as in the game: there it looked all round.
- The height rule in whole groups on the move, and its room other than a fifteenth.
- Memory of the meshes stored twice, in bytes. Shadows were read in the code, not looked at.
