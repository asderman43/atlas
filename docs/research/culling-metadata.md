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

## Screened (2026-12-24)

All 20 scenes of `isosurface_bench -- culling`, 512 lines a frame. Misses are pixels in a
million of the sphere round the eye, added up over the scenes (moving ones at their
worst moment). Memory is the mean of the scenes. Two runs side by side, so the times here
only rank the methods; those of the finalists alone are further down.

| method | bytes a chunk | all metadata | meshes held | over-draw | chunks missed | misses | pass | build |
|---|---|---|---|---|---|---|---|---|
| **baseline** | 32 KiB | 7.8 MB | 521 MB | 13% | 29 | 1572 | 0.15 ms | - |
| bricks 4 | 16 | 17 KB | 846 MB | 651% | 3 | 1142 | 1.29 | 35 us |
| bricks 10 | 250 | 70 KB | 631 MB | 343% | 0 | 0 | 0.61 | 109 |
| bricks 15 | 844 | 186 KB | 393 MB | 183% | 0 | 0 | 0.64 | 202 |
| bricks 30 | 6750 | 1.1 MB | 186 MB | 76% | 0 | 0 | 0.95 | 732 |
| bricks 10, met only where it stops | 250 | 70 KB | 620 MB | 332% | 10 | 892 | 0.59 | 126 |
| bricks 20, met only where it stops | 2000 | 379 KB | 313 MB | 122% | 7 | 676 | 0.74 | 380 |
| slices 10 | 500 | 110 KB | 378 MB | 182% | 0 | 0 | 0.99 | 159 |
| slices 15 | 1690 | 299 KB | 237 MB | 107% | 1 | 137 | 1.21 | 325 |
| slabs 10 | 400 | 87 KB | 230 MB | 121% | 0 | 0 | 0.87 | 225 |
| slabs 20 | 1600 | 285 KB | 176 MB | 72% | 0 | 0 | 1.41 | 600 |
| shafts 1 | 8 | 9 KB | 167 MB | 61% | 193 | 163841 | 0.38 | 24 |
| shafts 2 | 40 | 16 KB | 227 MB | 109% | 45 | 21947 | 0.38 | 167 |
| shafts 3 | 160 | 41 KB | 223 MB | 73% | 140 | 22095 | 0.34 | 799 |
| cards 10 | 40 | 24 KB | 640 MB | 239% | 60 | 22592 | 0.29 | 81 |
| **words** | ~2.7 KB | 666 KB | 122 MB | 15% | 9 | 100 | 0.89 | 79 |
| two tiers, bricks 4 | 16 | 4.2 MB | 125 MB | 14% | 11 | 311 | 1.27 | 42 |
| **two tiers, bricks 10** | 250 | 4.2 MB | 124 MB | 14% | 6 | 34 | 1.01 | 125 |
| two tiers, bricks 15 | 844 | 4.2 MB | 125 MB | 15% | 8 | 295 | 1.02 | 211 |
| two tiers 10, anything near counts | 250 | 4.1 MB | 125 MB | 17% | 2 | 18 | 1.01 | 121 |
| two tiers 10, only what is hit | 250 | 4.1 MB | 124 MB | 14% | 15 | 645 | 0.99 | 122 |

The metadata and the samples kept of the two tiers count in "all metadata", with 48 bytes
of crests a chunk. The baseline's 7.8 MB are the bits of every chunk it built.

### What it says

- **A mesh is a hundred times its metadata.** What matters is which chunks have one.
- **"All solid" is the bit that works.** Bricks, slices and slabs miss nothing: a line they
  stop is stopped. What they lose is thin rock, and each halving of the brick halves the
  over-draw. A small join opens only its own bricks ("small join": 0% over from bricks
  10 up).
- **Faces alone don't say enough.** Shafts and cards know where a line comes in and goes
  out, not what is between: a chunk whose own hill is in sight, or that a line at a slant
  passes, is wrongly shut. Same cause as the flood fill's trouble, the other way round.
- **Exactness is only needed at the surface.** `words` keeps the samples there and nothing
  elsewhere, so it is as exact as the baseline's 32 KiB in a twelfth of it.

## Dropped, and why

Each fails the baseline on a measure it has. All can be had back from the commit before
the one that deletes them.

| method | fails on | tried to mend it | how good it could get (estimated) |
|---|---|---|---|
| bricks 4 to 30, slices, slabs | triangles: 72 to 651% too many, against 13% | finer; planes instead of blocks; the thickest slab a column; "met only where it stops" (draws no less, and misses) | over-draw follows the brick's side, so 13% needs about 1-cell bricks: that is `words`, packed |
| shafts 1 to 3 | misses: 14 to 104 times the baseline's | finer tiles (more misses at 3 than at 2: 12 lines a pair of tiles no longer find narrow ways) | a bit for each pair right by an exact test: about 15 T^4 beams, milliseconds a chunk, over the budget |
| cards | misses: 14 times | - | a picture for each of 13 directions, 200 bytes; still blind to where in the chunk |
| two tiers, bricks 4 and 15; the other margins | nothing: no better than bricks 10 with the margin 0.35 | - | as bricks 10 |

**Not built.** *Horizon round the chunk*: says nothing in a cave, so it needs second data.
*Portals*: a hill's air is one opening, the flood fill's own trouble, and `small join` and
`pinhole` need the opening's box anyway, which `words` has exactly.

## Found on the way

Each cost a miss or a hole, and has its scene or test:

- A chunk just come into sight was built and not drawn: lines from the eye hadn't got to it
  yet. While moving, what lines from close by met is drawn ("up over a ridge").
- A crest just standing into a chunk is a sliver few lines hit: each chunk keeps 16 crests,
  and lines are aimed at the one highest against the sky ("over a ridge").
- Surface a fraction of a cell past a chunk's face ("high up": 16 chunks missed).
- Trees over a ridge whose ground is hidden: 128 bytes of heights for what stands on it.
- An eye in rock sees through it from behind: its lines first leave the rock. (The
  baseline is wrong there too: 3136 pixels at 150, 24, 120 against 159.)
- The pass shared three threads with sixteen builds and came a quarter of a second late.

## Added: one walk in place of the fan (2026-12-24)

From a side chat with the user: walk the chunks' `words` once, near to far, and carry what
is still lit, in place of sending lines one by one. The metadata is the same; nothing is
stored but while the walk runs. Written down before coding:

| | look-back | cube |
|---|---|---|
| what a bit means | this sample is reached: the one a step back towards the eye was, and this one isn't rock | the line through the middle of this bit still runs |
| kept while it walks | a bit a sample of the chunks reached | 6 x 64 x 64 bits, 3 KB |
| rounding | the step back is rounded, and the next starts from there: it may build up | none: every bit is one straight line |
| a small join | opens what lies on the rounded way behind it | opens the bits whose lines thread it |
| a chunk not known | asked for if a lit bit gets to it; it stops there | the same |
| proven | no | no: a line a bit, as many as 24,576 lines of the fan. The next pass moves them by a part of a bit |
| expected to break it | far slivers over many steps; borders between levels | much mixed ground close by (time); slivers thinner than a bit, until a later pass |

It isn't the flood fill again: that kept only which ways were taken, so any stair over a
hill counted. Here only the straight way back to the eye does.

### The cube, measured (2026-12-24)

`crates/visibility/src/meta/cube.rs`, `fan/walk.rs`, `Words::shade`; in the harness only
(`method=cube`). Three runs alone of all 21 scenes (one scene more than in the table
above); means of the runs, misses as each run had them.

| method | all metadata | meshes held | over-draw | chunks missed | misses, by run | pass, median / worst | late, at worst |
|---|---|---|---|---|---|---|---|
| baseline | 7.8 MB | 508 MB | 16% | 34 | 2727, 2727, 2727 | 0.14 / 0.6 ms | 143 frames |
| words, by the fan | 679 KB | 130 MB | 21% | 9 | 57, 96, 114 | 0.91 / 52 | 22 |
| tiers | 4.4 MB | 129 MB | 20% | 10 | 139, 117, 93 | 1.00 / 2.5 | 24 |
| cube 64 | 639 KB | 126 MB | 15% | 23 | 265, 212, 244 | 10.7 / 20 | 23 |
| cube 32, a face a pass, 64 lines | 664 KB | 125 MB | 16% | 16 | 665, 705, 218 | 1.47 / 6.8 | 29 |
| cube 64, a face a pass, 64 lines | 665 KB | 125 MB | 16% | 14 | 494, 83, 1407 | 2.4 / 17 | 17 |

- **It answers right.** No opening leaks: "small join" and the pinholes are as with the
  fan. Every bit is one straight line, so nothing builds up.
- **It doesn't beat the fan.** Whole, it takes 12 times as long; a face at a time 1.6 to 2.6
  times, and misses more while moving, since a face waits six passes for its turn ("up
  over a ridge", "rising fast").
- **A line costs a quarter of the fan's** (0.44 us against 1.7), but one needs so many: 512
  lines find what is in sight once they are aimed. What the walk shares, the way through
  chunks and blocks of air, is the cheap part. The dear part is ground a line skims, and
  there each line is alone in its samples.
- **Broke it:** cost, as expected ("pinhole near": 12 ms). "High up": 115, the chunks just
  past a face that the fan counts by a rule of its own (`beside`), which the walk hasn't.
  Slivers under a bit came with the next passes, as meant.
- **Not in it:** trees (`canopy.rs`), so it couldn't run in the game as it is.

**On the way.** Samples tested one by one as boxes: 34 ms. Following only the lit lines in a
block of 4 samples a side: 12. One walk a pass, and the tree of chunks kept: 10.7.

**How good it could get (estimated, nothing of this measured).** "Pinhole near" holds about
66,000 boxes against the cube a pass. At some 60 ns each that is 4 ms, the other 8 are the
lines followed inside 4-sample blocks. Rows of a box and lines in a block could go eight at a
time (AVX2): a third of the time, so about 3.5 ms whole and under 1 ms a face. A day or two
of work, to draw level with the fan. On a GPU the count of lines stops mattering, but
there the fan gains the same.

### The look-back walk, measured and stopped (2026-12-24)

Built sample by sample first (`back.rs`), in three ways of rounding the step back, then a
row of samples at a time (`swift.rs`). Stopped by the user while it was being timed: too slow.

| scene | nearest: missed, over | any between: missed, over | by turns: missed, over |
|---|---|---|---|
| small join | 6 ppm, -6% | 0, **47%** | 6, -6% |
| over a ridge | **2757**, 21% | 0, 47% | 0, 11% |
| high up | **13652**, -18% | 0, 64% | - |
| pinhole near | 0, 61% | 0, 67% | 0, 65% |

- **Rounding was the trouble, and can be mended.** To the nearest sample the way drifts off
  the line and shuts what is in sight; any sample between leaks. *By turns* (whether a
  sample steps aside hangs on its place, as often as its line asks) keeps to the line.
- **Time is what sinks it.** By turns, a row at a time: 24 to 28 ms a pass, against 0.7 to 1.3 for
  `words` (checked again on six scenes). It works on every sample of air that is reached; a
  line of the fan steps over a block of 16 at once, and there are only 512 of them.
- It draws 8 to 17% too much where `words` draws 0 to 9% (hills, hillside, two ridges), and
  misses 51 ppm in "high up". The fork's totals over all scenes, three runs, not checked: 26.4 ms,
  67 to 70 ppm missed, 27 to 33% over.
- **Working some of it out beforehand** (shared tables of the turns by slope; what a block
  lets through by direction; keeping the last answer) was begun and stopped before it was
  built or measured: branch `worktree-agent-a4444ff8db0c2154c`, `sweep.rs`. It would have had
  to be 25 times faster (estimated) to stand beside `words`.

Both walks are deleted: the cube fails on time (10.7 ms) and on misses in "high up", the
look-back on time.

## Final numbers (2026-12-24)

21 scenes, three runs, nothing else running. Sums and means over the scenes.

| | baseline | words | tiers |
|---|---|---|---|
| kept of a chunk out of sight | 32 KiB, and its mesh | ~2.7 KB | 250 bytes (and 48 to 176: crests, foliage) |
| all metadata | 7.8 MB | 0.68 MB | 4.4 MB |
| ground mesh held | 508 MB | 130 MB | 129 MB |
| of it out of sight: underground, behind land | 371, 54 MB | 4, 42 MB | 4, 42 MB |
| over-draw | 16% | 15% | 14% |
| missed, ppm summed | 2727 | 220, 401, 1046 | 129, 1078, 402 |
| a pass: median; worst, middle scene | 0.14; 0.23 ms | 0.91; 1.21 ms | 0.99; 1.40 ms |
| worst wait for a chunk to appear | 143 frames | 38 | 42 |
| made, a chunk (built in about 40 ms) | - | 80 to 110 us | 114 us |

**In the game** (four flights each, 40 units a second over hills): frames 4.5 to 4.8 ms for the
baseline, 4.2 to 4.9 words, 4.2 to 4.5 tiers (medians); 99th percentile 7.8 to 9.5, 7.0 to 8.7,
6.5 to 8.4; the worst frame 35 to 61, 36 to 67, 36 to 56: no difference beyond the spread. Culling on the
frame: 0.54 to 0.83 ms, and 0.10 to 0.12 for both. The pass is off the frame. Ground 285 MB at the start of the
flight, 124 and 125. Loading 4.6, 3.5, 3.7 s. Still views: the same pixels as with everything
built in all but one ("above", 7 and 8 pixels). Holes over 24 frames, three moves: 1257, 7867, 503
the baseline; 119, 567, 0 words; 119, 84, 0 tiers.

**Where they are worse than the baseline.**
- "up over a ridge": 0 to 725 ppm for a few frames in some runs; the baseline misses nothing, as it
  holds every near mesh already. Fixes tried: near chunks kept, highest crests first, a look each pass,
  the way ahead, all near drawn on setting off.
- "down a shaft", tiers: 30 ppm in two runs of three.
- A pass costs six times the processor time, in the background.
- In single scenes they draw more (up to 14% of what is in sight). Mostly the baseline draws less
  there because it hides what is in sight.

## Potential (estimated, but where it says measured)

| | now | could be | from | work |
|---|---|---|---|---|
| words, bytes | ~2.7 KB | ~1 KB | most leaves are cave walls no line gets to: 8 bytes each, some 250 a chunk; drop those not passed in a while, ask again when one is | days; a dropped leaf must stop lines |
| words, time | 0.91 ms, 512 lines | 0.25 ms | 128 lines: 0.23 ms *measured* on an earlier fan, with ten times the misses of 512. Or 8 lines at once (AVX2), about 3 times faster: a step is some 30 operations with no branch but its end | a day for lines by need; a week for AVX2 |
| tiers, bytes | 250 | 16 | 4 a side in place of 10: *measured* before, no worse in kind, 25% slower | an hour |
| tiers, all metadata | 4.4 MB | ~0.8 MB | its second tier as `words` in place of 32 KiB | a day; it is then words with a cheaper rest |
| either | on the processor | a tenth of a millisecond of GPU | 512 independent lines, 0.7 MB to read | weeks: answers come back frames late |

## Chosen (2026-12-24)

The user kept `words`. Tiers and the baseline are deleted, so the game and the harness run it
alone; the baseline's numbers to hold a new method to are in "Final numbers". The code of all
three is in git at `67872be`. Next: a flood fill again, with stricter rules and tables worked
out beforehand, at the user's word.

## A flood fill with stricter rules (2026-12-24)

Written down before coding. All three fill air outward from the eye, near blocks before far
ones, over the 4³ blocks of `Words`, which line up across chunks of a level (60 is 15 fours).
None sends lines. What the old fill carried was "wet"; these carry *which directions from the
eye* are still open. A direction doesn't change on its way, so passing it on costs no rounding.

| | windows | tiles | front |
|---|---|---|---|
| carried, a block | one rectangle of directions, as slopes on a face of a cube round the eye: 16 bytes | 8 x 8 tiles of directions, a bit each, laid on a grid the same for all blocks: 8 bytes and its place | none; one picture of what is lit for the whole way that far, 6 x 128² bits |
| a step | the window and the opening's own rectangle, whichever is narrower | the tiles, shifted to the block's place, and those the opening covers | the picture and that of the next plane's air |
| two ways meet | the rectangle round both | either's tiles: nothing is added | cannot: a direction is in the picture once |
| bytes a chunk, kept | none past `Words` | none past `Words` | none past `Words` |
| looked up | the rectangle of air in a 4 x 4 face (65,536 bytes) | the same; and rectangles as tiles (64 words twice), tiles made coarser or finer (256 each) | how a row of 60 samples falls on the picture, by depth |
| a hill's air | behind it only directions over its crest are left | the same | the same |
| a pinhole in the eye's chunk | leaves the hole's own directions, and they go straight on | the same | the same |
| never hides what is in sight | meant to: every rounding is outward | the same | the same, if a tile with any air counts |
| expected to break it | slanting crests: the rectangle round a half lit block is all of it, and the next goes on from there ("over a ridge", "mountain") | time: air is filled block by block; and a tile half shut stays open | tiles are samples wide far off: "high up"; time, 600 planes a face |

### What was built, and what broke each

Screened on ten scenes, plain code, every chunk known from the start. Over-draw, and what was missed.

| | hills | hillside | mountain | over a ridge | pinhole near | high up | time a fill |
|---|---|---|---|---|---|---|---|
| windows | 40% | 54% | 119% | 33% | 68% | - | 35 to 41 ms, made quick |
| tiles | 36% | 55% | 92% | 116% | - | - | hundreds of ms |
| tiles, open only if their middle is | -4% | -19% | 34% | - | - | - | the same; about 3500 ppm missed |
| both, sifted | 13 to 16% | 3% | 34% | 13% | 49% | 44% | 290 to 460 ms |

(Screened one after another, while what counts as met was still changing: compare within a few points only. `-`: not run in this form.)

- **Windows** were broken by slanted crests, as expected: the rectangle round a half lit block is all of it.
- **Tiles** by thin openings and half shut tiles, which stay open and leak on. Made strict (the middle counts), they lose what is seen from along an edge.
- **The front was not built.** It has the tiles' fault with coarser tiles far off, and 600 planes a face to fill.
- **Both together** is what was kept: a direction is open if window *and* tiles say so. The window's edges are exact, the tiles know what within it is shut. Inside a block of rock and air the light is *sifted* by its four layers.
- **What counts as met** mattered as much as the rule. A chunk is met where light *ends* on its samples, not where light passes them: the mountain went from 76% to some 34%.

**Hills and pinholes no longer open everything**: hills 15% over, both pinholes 60% where words has 61 to 66% (much the same as the sealed caves without a hole: what is over there is the land, not the caves). Of the caves one chunk
is held, by the pinhole near the eye, and none by the other.

### The tables, with and without

| table | size | without | with |
|---|---|---|---|
| which 20-sample parts of a chunk hold air, rock, both; open air is then filled by parts, not by 4s | 16 bytes a chunk, once when built | 122 ms (mountain) | 43 ms |
| - the same rule, the table worked out each fill | | 34, 50 ms (mountain, high up) | 24, 44 ms |
| what lies past each side of a chunk where the level changes | 96 bytes a chunk, once for a set of chunks | 43, 8.7 ms (mountain, small join) | 24, 3.5 ms |
| rectangle of air in a 4 x 4 side | 65,536 bytes, shared | 24.6, 45.5 ms (mountain, high up) | 23.9, 44.0 ms |
| rectangles as tiles | 576 bytes, shared | 24.8, 46.0 ms | 23.9, 44.0 ms |
| one over each depth in a chunk | 516 bytes, one at a time | 24.5, 46.9 ms | 23.9, 44.0 ms |

One run each. The two that know something about the *world* bring five times. The three that stand for a few
operations bring 2 to 6% each: a rectangle is worked out about as fast as it is fetched. A flag for blocks lit
all over brought 3% and was dropped. Beyond that nothing could be looked up: what a block hands
on depends on the eye.

### Never hides what is in sight?

Meant to: every rounding is outward, so a direction open through the samples stays open. With the tiles
rounded nearer (a quarter of a tile), over-draw fell a little (high up 42% for 55%), but for two
frames in "up over a ridge" 39 chunks went dark (74,880 ppm), seen along an edge. It is **not proven**: it
holds for samples as boxes, and the mesh cuts corners off those.

An eye in rock sees nothing, and trees aren't met: `words` does both.

It misses 1.4 ppm (two far chunks, 9 pixels) in one still scene of 17, "peak over ridge", with every
chunk known. Why was not looked into.

### Final numbers of the fill

All 21 scenes, three runs, nothing else running, a fill or pass every frame. Runs apart by `/`.

| | flood | words |
|---|---|---|
| **a fill or pass, median scene** | **37.1 / 35.7 / 35.7 ms** | 0.92 / 0.91 / 0.89 ms |
| its worst frame, middle scene | 41 / 41 / 39 ms | 1.25 / 1.16 / 1.27 ms |
| over-draw, all triangles | 27 / 28 / 28% | 15 / 14 / 14% |
| missed, ppm summed | 370 / 360 / 360 | 242 / 1378 / 880 |
| still scenes with a miss, of 17 | 1 / 1 / 1 | 3 / 2 / 6 |
| worst scene for misses, "up over a ridge" | 300 / 300 / 300 | 137 / 1058 / 725 |
| worst wait for a chunk to appear | 3 frames | 22 / 34 / 19 |
| ground mesh held; underground, behind land | 128 MB; 8, 37 | 130 MB; 4, 43 |
| kept, a scene | 0.73 MB | 0.68 MB |

- Its misses are nearly all in moving scenes, in the few frames after setting off, where chunks are still
  being built. They are asked for by fills from where the eye is going.
- Worst over-draw: the scenes with caves (60%, where words has about the same), "high up" (55%; words
  6%), "mountain" (37%; 13%), "cave mouth" (31%; 4 to 9%).
- At rest it gives the same answer every time: there is no luck of where lines fall.
- **It is 40 times slower**: about 130,000 boxes at some 280 ns. The best case, a closed cave, is 2.2 ms.

### Potential of the fill (estimated, but where it says measured)

| | now | could be | from | work |
|---|---|---|---|---|
| wait for an answer | 36 ms | 8 to 10 ms | the six faces share nothing but what they met: a core each, of six | a day; the same processor time |
| processor time | 36 ms | 15 to 20 ms | most of a mixed block is laying up to 8 rectangles for each of 4 layers on the tiles, 15 or so operations each: 8 at once (AVX2) | a week |
| over-draw, "high up" | 55% | 42% *measured* | tiles rounded nearer; but it brings back the dark frames | not worth it |

Both together leave 4 to 5 ms to wait, and still 15 to 20 times the processor time of `words`. **What
blocks it is the count of boxes**: a fill visits all the air in sight, a line only what is on it. Fewer
boxes means larger ones where rock and air mix, and the small ones are what keeps a crest sharp.

It was not run in the game.

**Deleted**, at the user's word: 40 times slower than `words`, and it draws more. The code was not kept:
its branch is deleted too, so this record is what there is. What it did better is open for `words`:
chunks missed for a few frames while moving.
