---
status: current
updated: 2026-12-25
---

# How fast the culling pass can be

The experiment of `docs/plans/culling-speed.md`, on `experiment/culling-speed`. The baseline is
`words` at `523c506`. Machine: i5-9400F (6 cores, no hyper-threading, AVX2, 9 MB L3), Windows 11.
Never compare with numbers from another machine.

## How it was measured

- **Time and sameness**: `cargo run --release --example isosurface_bench -- replay`. All 21 scenes,
  300 passes at rest and 180 moving, nothing left to chance, all of a scene in 20 s. The same
  answers give the same digest. Times are the middle pass of a scene, then the mean of the scenes.
- **Misses**: `isosurface_bench -- culling`, three runs of all scenes. Two halves ran side by side,
  so times from those runs count for nothing.

## Methods, one after another

| | at rest | moving | answers | |
|---|---|---|---|---|
| baseline | 940 us | 1011 us | | |
| 1. chunks to aim at looked up once a pass | 834 | 918 | the same, all 21 digests | kept |
| 2. a block is left at once if the box round the line's way in it holds no rock | 605 | 684 | the same in 19 scenes of 21 | kept |
| 3. the same code compiled for AVX2 and bit counting | 592 | 673 | as 2 | dropped: 2% for `unsafe` |
| 4. chunks found with a cheaper floor and a table | 599 | 678 | as 2 | dropped as a method of its own: under 1%; the table came back with 5 |
| 5a. all lines chosen first, then followed | 639 | 697 | not the same order, misses alike | kept: 5b needs it |
| 5b. eight lines at a time (AVX2) | 403 | 490 | as 5a, line by line (a test) | kept |
| 6. its helpers for the three axes written out | 393 | 466 | as 5b | kept |
| 7. a short loop for steps from cell to cell in a leaf | 397 | 475 | as 5b | dropped: nothing |
| 8. a line over all of a chunk's trees, or under them, isn't walked through their tiles | 405 | 476 | the same as 6, with trees too | kept, then gone with 9 |
| 9. lines don't look for trees at all | 397 | 472 | the same without trees; with them, a tree isn't found by its top | kept: the user's order |

- **1.** With nearly all chunks met, each of 128 aimed lines went over all 650 chunks to find one
  that wasn't: 0.8 ms of "high up"'s 1.4. "In a cave" went from 854 to 247 us.
- **2.** One AND says whether 64 samples hold anything on the way. It halved the steps, 20,000 to
  45,000 a pass before.
- **4.** Guessed from counts, and wrong: a profile then showed no one place that costs. A line is
  one chain, each step waiting for the one before. That is why only following several at once helped.
- **5b.** Rounds are 4 to 5.5 lanes full of 8, some 2,800 a pass at 107 ns.
- **8.** The scenes have no trees, so none of the times above show what trees cost. With trees set on
  the ground of the replay (not kept): 721 us at rest and 879 moving before it, 532 and 582 after.
- An eye that goes *into rock* costs 1.8 to 2.1 ms a pass ("small join", moving), before and after:
  leaving the rock goes a cell at a time. Not looked into.

## In the game

The middle of the last 250 passes at rest, `ATLAS_EXP=sightlog`, a run each. It takes longer there than in
the scenes: trees, more chunks, and the frame's own work beside it.

| `ATLAS_VIEW` | baseline | without 8 | with 8 | with 9, as it is now |
|---|---|---|---|---|
| 60,100,85,22,48,30 | 1418 us | 973 | 639 | 538 |
| 150,60,120,300,50,100 | 1444 | - | 596 | 495 |

Both pictures are the same, to the pixel, as with everything built and drawn, with 8 and with 9. Two
views don't show that no tree goes missing over a ridge: with 9 some will. Not measured: flying, and
the frame rate, which doesn't wait for a pass.

## Misses, before and after

Three runs of the scoring each, 21 scenes ("moving in hills" counted twice, in both).

| | chunks missed | ppm, summed | scenes with a miss | draws too much | latest chunk |
|---|---|---|---|---|---|
| baseline | 14, 14, 16 | 560, 1087, 1088 | 7, 7, 7 | 14.1 to 14.5% | 38, 29, 33 frames |
| 5a | 21, 14, 15 | 990, 1006, 508 | 8, 6, 6 | 13.8 to 14.7% | 38, 34, 35 |
| 6, what is kept | 13, 12, 12 | 912, 520, 564 | 7, 7, 5 | 14.1 to 14.4% | 22, 34, 34 |

As many lines go out a pass as before, so no difference is expected. One more run of each, alone,
gave 141 ppm before and 1155 after, 1058 of it in "up over a ridge". That scene alone, 12 runs each:
261 ppm at the mean before (0 to 724), 182 after (0 to 724). So it is luck, and none is worse.

**Time by the scoring harness**, a run each with nothing else running: 0.93 ms before, 0.40 after
(the middle scene); the worst pass, middle scene, 1.31 and 0.60.

## Why not a hundred times

A hundredth of 0.94 ms is 9.4 us. **Not reached, and out of reach of this method here. That no
method at all could do it is not proven.**

**What a pass is made of now** (us, mean of the scenes, about): choosing lines 45, following them
350, writing down what they found 10. The first and last alone are six times the 9.4.

**Fewer lines.** What time buys, with the code as it is now (measured, one run each below 512):

| lines | pass, middle scene | chunks missed | ppm | scenes with a miss |
|---|---|---|---|---|
| 512 | 0.43 ms | 12 to 13 | 520 to 912 | 5 to 7 |
| 256 | 0.23 | 17 | 574 | 8 |
| 128 | 0.13 | 23 | 970 | 10 |
| 64 | 0.08 | 30 | 2147 | 12 |
| 16 | 0.03 | 56 | 8167 | 15 |

(Two scorings side by side, so these times are a little high.) Sixteen lines still take three
times too long, and miss over four times the chunks. So this method can't get there by sending less.

**More cores.** The lines are independent. All six cores, shared perfectly, would give 0.39 / 6 =
65 us (worked out, not built): 14 times faster than the baseline, not 100. The processor time stays
the same, and the game doesn't wait for a pass anyway, so nobody would notice. Not done.

**A bound that holds for any code that follows these lines?** Looked for, and too weak:

- Reading each piece of data once that a pass's lines read, and nothing else: 1,630 cache lines,
  2.4 us at the middle, 5.3 at most (measured, 166 passes, from L3). Below 9.4, so it rules nothing out.
- A pass makes some 14,000 moves (3,400 chunks entered, 10,500 steps). In 9.4 us one core has
  38,000 cycles: 2.8 a move. Eight lanes that are always full would have 22 cycles a round. A round
  needs some 50 vector operations at the least, so 17 cycles or more (estimated). It takes about 400 now.
  Not ruled out on paper; no real code is near it.

So faster by a hundred needs another way to find what is in sight, that looks at far less than
500 lines do. The flood fill and the two walks of `culling-metadata.md` looked at more, and were slower.

## What is left, estimated

| | gain | cost |
|---|---|---|
| 256 lines a pass | about twice | some more misses: 17 against 12 to 13 in one run; three more runs would tell |
| fewer lines once the eye has rested for some seconds | up to 4 times, at rest only | slivers not found yet are found later |
| lanes kept full by sorting lines by what they wait for | up to 1.5 times | days, and the copying may eat it |
| a graphics card | the processor's time to nearly nothing | weeks; answers come frames late |
