---
status: current
updated: 2026-12-26
---

# How fast a chunk can be made, and shown

The experiment of `docs/plans/chunk-speed.md`, on `experiment/chunk-speed`; the baseline is `c7250e7`.
Machine: i5-9400F (6 cores, no hyper-threading, AVX2, 9 MB L3), Windows 11. Other agents built on it
most of the time: what was measured in quiet says so. Never compare with numbers from another machine.

**Reached: columns 6 times, samples 7 to 11 times as fast, the world the same bit for bit. Not 100.
What the picture lacks in flight went down far more, mostly by the order of building.**

## How it was measured

- **Sameness**: `cargo run --release --example chunk_speed -- digest`: samples, trees, meshes, boxes of 592
  chunks at 14 places of every kind, all levels, a row under and over the ground, half of them with
  edits. `17dc960f452a9221` before and after every step.
- **Build**: `-- time`: each step's best of three, mean of some 25 chunks a level, one thread.
- **Late**: `-- flight` writes a path, `ATLAS_REPLAY` flies it, `ATLAS_CHUNK_LOG` writes down what happens to
  every chunk, and `-- late` compares that with what is really in sight: a line a pixel (192 by 108)
  through the chunks' own triangles, every fourth frame. *Picture-seconds* are the share of the picture
  lacking, added up over time. A look is some 60 ms after the one before, so a delay can be that much
  too long or short.

## Where a build's time went

Baseline, in quiet, ms:

| | columns | samples | solid bits | mesh | trees | seams, faces' samples too | grass | sky light | packing | whole |
|---|---|---|---|---|---|---|---|---|---|---|
| L0 | 5.7 | 34.3 | 0.2 | 3.7 | 0.1 | 7.3 | 0.3 | 1.1 | 7.0 | 60.7 |
| L1 | 5.7 | 37.5 | 0.2 | 5.9 | 0.3 | 9.1 | | 1.3 | 11.3 | 72.6 |
| L2 | 5.6 | 28.3 | 0.2 | 5.4 | 1.0 | 9.9 | | 1.5 | 10.2 | 63.2 |
| L3 | 5.8 | 20.7 | 0.2 | 4.3 | 1.0 | 10.1 | | 1.5 | 8.1 | 58.5 |
| L4 | 5.9 | 15.7 | 0.2 | 2.8 | 0.8 | 10.1 | | 1.5 | 5.3 | 46.5 |
| L5 | 5.9 | 10.3 | 0.2 | 1.5 | 0.8 | 9.6 | | 1.6 | 3.4 | 37.4 |
| L6 | 5.9 | 8.5 | 0.2 | 0.9 | 0.8 | | | 1.6 | 1.2 | 21.4 |

Uploading isn't in it: Bevy does it on the render thread, and it was not timed.
Meshing, sky light, packing and the seams' polygons are `experiment/mesh-speed`'s work
(its own note is on that branch), and are untouched here.

## Methods, one after another

| | | |
|---|---|---|
| 1. the land and the caves' rules written once over "a number or eight"; the caves' noises read a row at a time along x (two straight lines blended), exact again only where that could change a sample | L0 samples 34 to 3.2, columns 5.7 to 0.95 ms | kept |
| 2. each rule a cheap test up a column that lists where it matters, then its work there | with 1; L0 deep caves 6.1 to 4.9 ms | kept: it is also how a rule is added |
| 3. cones asked for only where a cave's air is within their reach, eight cells at a time | L4 samples 6.5 to 3.6 ms | kept |
| 4. the seams' coarse faces from the node's own columns: the same places | 4.5 to 0.6 ms a node | kept |
| 5. trees' ground asked eight at a time | L2 0.8 to 0.4 ms | kept |
| 6. no closures round work on lanes: some weren't inlined, so not compiled for AVX2 | columns 1.74 to 0.78 ms, after an unrelated change had slowed them | kept: the trap to know |
| 7. a noise's corners once for eight columns in one cell of it | nothing | in (it came with 6) |
| 8. several octaves in one call | nothing | dropped |
| 9. buffers in aligned memory, tables of one cache line a row, fewer rows at a time | nothing alone | the first two in, the last dropped |
| 10. a moved window copies what the old one held | half of a move's 7.4 M samples | kept |
| 11. order of building by what the screen lacks, 12 at once | below | kept |
| 12. nothing under the ground in a split chunk's place unless a line got to that eighth | below | kept |
| 13. keeping meshes of chunks that left | not built: 9 to 12% of builds are of a chunk built before (gap 3 to 5 s), and no hole came from one | dropped for now |

## Now

As it is on the branch, ms, best of three as above. The last run was in a loaded machine (steps this
work didn't touch took 0 to 50% longer than in the baseline), so the gains are if anything larger:

| | columns | samples | trees | faces' samples | seams' polygons | whole | whole, before |
|---|---|---|---|---|---|---|---|
| L0 | 1.0 | 3.8 | 0.05 | 0.7 | 3.0 | 27.1 (20.1 in quiet) | 60.7 |
| L1 | 1.0 | 4.1 | 0.1 | 0.9 | 5.5 | 37.9 (29.3) | 72.6 |
| L2 | 1.0 | 4.6 | 0.5 | 0.7 | 5.5 | 32.8 (27.5) | 63.2 |
| L3 | 1.0 | 4.7 | 0.5 | 0.8 | 5.4 | 29.4 | 58.5 |
| L4 | 1.1 | 6.7 | 0.5 | 0.9 | 6.7 | 31.0 | 46.5 |
| L5 | 1.0 | 4.7 | 0.5 | 0.8 | 5.1 | 20.0 | 37.4 |
| L6 | 1.0 | 3.5 | 0.5 | | | 9.0 | 21.4 |

What is left is mostly meshing, light and packing: `experiment/mesh-speed` takes those from 14 to about 1.5 ms
(its numbers). At L0 columns and samples were 40.0 ms and are 4.0 in quiet.

## Together with the other branches

On `feature/fast-world`: this, the mesher and caps ([mesh-speed](mesh-speed.md),
[seam-alternative](seam-alternative.md)), trees by the chunks they touch and the new textures. ms, best of
three as above, two runs alike to 1 %; one other game was open:

| | columns | samples | sky light | mesh | trees | outlines | grass, foliage | whole | whole, at first |
|---|---|---|---|---|---|---|---|---|---|
| L0 | 0.9 | 3.1 | 0.07 | 1.1 | 0.03 | 0.13 | 0.47 | **5.7** | 60.7 |
| L1 | 0.9 | 3.7 | 0.07 | 1.7 | 0.1 | 0.19 | 0.34 | 6.9 | 72.6 |
| L2 | 0.9 | 4.2 | 0.07 | 1.7 | 0.4 | 0.21 | 0.37 | 7.8 | 63.2 |
| L3 | 1.0 | 4.3 | 0.08 | 1.3 | 0.4 | 0.20 | 0.35 | 7.5 | 58.5 |
| L4 | 1.0 | 5.1 | 0.06 | 0.8 | 0.4 | 0.20 | 0.03 | 7.6 | 46.5 |
| L5 | 1.0 | 4.5 | 0.05 | 0.5 | 0.4 | 0.18 | 0.03 | 6.8 | 37.4 |
| L6 | 1.0 | 3.3 | 0.04 | 0.3 | 0.4 | 0.18 | 0.02 | 5.4 | 21.4 |

The samples are the same to the bit at every level (`chunk_speed -- digest`). The fast flight, against
`feature/culling-metadata` (`9a089d1`), by turns:

| | before | together |
|---|---|---|
| frame, middle / 99% / worst, ms, 80 a second at most | 12.5 / 36 / 66; 12.5 / 37 / 65 | 12.5 / 18 / 23; 12.5 / 18 / 25 |
| the same, no limit | 5.5 / 35 / 71 | 2.4 / 6.4 / 19 |
| frames over 33 ms | 32, 37; 43 | 0, 0; 0 |
| most memory in use (peak working set) | 829, 780, 822 MB | 737, 700, 704 MB |
| more on the graphics card (all programs) | 584, 584, 598 MB | 464, 555, 552 MB |
| nothing there, picture-seconds (worst moment) | not logged | 0.0008, 0.0006 (0.4%) |
| another level there, picture-seconds | not logged | 0.12, 0.14 |

## What made chunks pop in

Runs with nothing else on the machine, of the last steps but the review's fixes (one run a cell where
not said; the fast flight's baseline is its first run):

| | slow flight (40), old | new | fast flight (100), old | new |
|---|---|---|---|---|
| chunks late | 143, 134 | 130, 78 | 217 | 218 to 252 |
| nothing there, picture-seconds | 0.0003, 0.0001 | 0.0007, 0.0002 | 0.193 | 0.0010 to 0.0016 |
| worst moment | 0.1% | 0.1 to 0.4% | 28% | 0.9 to 1.3% |
| another level there, picture-seconds | 0.47, 0.45 | 0.18, 0.13 | 6.5 | 0.50 to 0.58 |
| needed to drawn, nothing there, middle | 229, 125 ms | 265, 76 | 675 ms | 83 to 136 |
| needed to drawn, another level there, middle | 161, 195 ms | 63, 99 | 224 ms | 86 to 101 |
| the same, worst | 1349, 1323 ms | 297, 300 | 5193 ms | 292 to 383 |
| frame, middle / 99% / worst, ms | 14.1 / 44 / 84 | 16.2 / 44 / 47 | 11.3 / 55 / 98 | 16 / 29 to 47 / 45 to 133 |

Three runs each by turns of the branch as it is, while others built and flew their own games (up to 9
processes; hitches of up to 0.6 s in old and new alike):

| flight, atlas | nothing there, picture-seconds (worst moment) | another level there | the same, needed to drawn, middle | frame 99% |
|---|---|---|---|---|
| slow, old | 0.0000, 0.0003, 0.0018 | 1.04, 0.61, 3.42 | 281, 231, 188 ms | 87, 66, 161 ms |
| slow, new | 0.0003, 0.0006, 0.0018 | 0.22, 0.44, 0.77 | 91, 126, 142 ms | 53, 203, 262 ms |
| fast, old | 0.307 (37%), 0.016 (9%), 0.004 (1%) | 9.5, 8.2, 13.3 | 259, 319, 228 ms | 86, 99, 290 ms |
| fast, new | 0.006 (5%), 0.002 (1%), **0.712 (62%)** | 0.48, 0.43, 1.24 | 95, 67, 133 ms | 44, 44, 134 ms |

The new one's third fast flight was worse than any: 4 s of frames of 120 to 500 ms. The old one's third
flight had such hitches too, so other work on the machine is the likely cause, but that isn't proven.

That it was other work is borne out by three more fast flights each, by turns, the next morning, with no
other build or game running in the last three (at most three processes in the others):

| | old | new |
|---|---|---|
| nothing there, picture-seconds | 0.171, 0.095, 0.076 | 0.0016, 0.0028, 0.0004 |
| worst moment | 36, 23, 17% | 1.2, 1.2, 0.1% |
| another level there, picture-seconds | 7.5, 7.4, 6.8 | 0.53, 0.50, 0.50 |
| the same, needed to drawn, middle | 247, 229, 294 ms | 94, 100, 78 ms |
| the same, worst | 5313, 5671, 5429 ms | 375, 295, 262 ms |
| frame, middle | 12.5, 12.2, 12.4 ms | 14.0, 12.1, 12.0 ms |
| frame, 99% | 67, 67, 64 ms | 43, 47, 48 ms |
| most memory in use (peak working set) | 756, 793, 795 MB | 801, 790, 792 MB |
| memory of its own at the end | 1509, 1425, 1395 MB | 1460, 1495, 1460 MB |

So memory is the same.

After the second review's fixes (a split chunk's parts ranked as one; `061b85c`), in quiet, two fast flights
and a slow one: nothing there 0.005 (worst moment 4%) and 0.001 (1.2%), slow 0.0004; another level there 0.51, 0.50,
slow 0.21; middle delay of those 92, 91, 95 ms; 66 and 70 builds under the ground never seen. No gain that can be told from
chance, and no loss: the fixes are for cases that seldom come up in these flights.

(The middle frame rose in some runs and not in others: the frame cap is 12.5 ms and the screen 60 Hz, so
it jumps between the two.)

- **Fast flight** (100 units a second, the camera with Shift): nothing at all was there in up to 28% of the
  picture. Half of that delay was waiting to be built, a quarter not being asked for yet. So the user's
  guess holds: too slow a generator, and what storage has to do with it is only the order. But the order
  mattered as much: a sharper part of a drawn chunk queued behind chunks behind the camera
  (`lod-loading.md` had read it right).
- **Slow flight** (40): holes were next to nothing before too; chunks were late to turn sharp, two
  fifths of it waiting for the other parts of the same old chunk.
- What is left of holes is built and hidden: no line has met it yet. That is the culling's delay.

## Under the ground

Built, under the ground and in sight at no moment, by reason (fast flight, 24 s):

| | old | new |
|---|---|---|
| in the place of a split chunk | 76 | 44 to 55 |
| a line got to it (from round the eye, or from ahead) | 14 | 12 |
| all builds | 1486 | 1525 |

In the slow flight 35 and 4 of 538, now 18 to 21 and 2. So it was 6 to 7% of the builds, and is 3 to 4%.

At rest 1 of 8 builds in 24 s was such a one (asked by a line from round the eye).
Left: those a line did get close to. The **edit window** makes its samples whether seen or not:
28 chunks' worth a move, now half. It can't do without: digging, building and the cursor read it at
once, and it is what an edit is written to. A window that opens under the ground only where one can
get to is the storage plan's business.

## Why not a hundred times

**Not proven impossible.** What is known, one thread, this machine (`least` in `quick_tests.rs`):

- **Columns.** One octave of noise at a node's 4,356 places takes 11.5 us, eight at a time, with nothing
  else. A hundredth of the old time is 57 us: five octaves. A column's height alone rests on 19 or more
  octaves that always count (warp 6, wild 2, range 2, continent 6, massif 3), so 218 us. So: with this
  noise as compiled here, working out every column of a node in full, 26 times is the most. Measured
  kernel, counted octaves; it doesn't rule out a quicker kernel, more cores, or working out fewer
  columns and proving the rest.
- **Samples.** Density is neither full nor empty by a cave in 42,000 to 111,000 of a chunk's 262,144
  samples, and rests there on two noise values or more. Reading one costs 0.4 ns, so 33 to 87 us at the
  least, against 2300 to 4200 now and 340 for a hundredth. **Too weak to prove anything.** Writing the
  half megabyte is some 50 us more (estimated).
- **From needed to drawn.** At 80 frames a second a chunk asked for in one frame is put in place in the next
  at the earliest and drawn by Bevy in the one after: 25 ms, however quick the build. A hundredth of the
  old middle delay is less than that. This is proven for builds that start when a chunk is needed, at this
  frame cap; not for building ahead.

## What is left, estimated

| | gain | cost |
|---|---|---|
| cave noise at every fourth sample, blended between | samples 3 times or more | **another world**: thin caves change, saved edits meet other ground. Not tried |
| columns of a coarse chunk from its finer ones | up to a quarter of columns | they are kept without what is needed |
| the two sides of a chunk of cone work at coarse levels | a third of L4 to L6 samples | days |
