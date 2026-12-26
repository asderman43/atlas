---
status: current
updated: 2026-12-26
---

# Closing seams between levels without patches

The user: "the seam needs to go, we need an alternative, this is way too slow." On
`experiment/seam-alternative`, from `86ae3fd`. Machine: i5-9400F, Windows 11, shared with other
builds: times are good to some 20 %. Before this: `lod-seams.md` (what others do), `mesh-speed.md`.

**Outcome: each chunk closes itself off.** Its rock on a face, by its own samples, is a *cap*. A
chunk with its caps is a closed body, so any two chunks side by side leave nothing open. A build
keeps only an outline of each face (0.15 ms for all six), and a cap is made of it when it is to be
shown (20 us). In the game that is 0.24 ms a chunk in all, before 7.0.

## What the patches cost

Counted in the game (release, a flight of 40 s at 65 units/s, and 20 s at rest in hills):

| | flight | rest |
|---|---|---|
| chunks built | 1175 | 252 |
| faces made ready for a patch | 7050 | 1512 |
| patches not empty | 5361 | 1095 |
| of these ever shown | 3230 (60 %) | 229 (21 %) |
| shown at one time, of those there | 194 of 895 | 134 of 786 |
| the coarser samples for them | 5.6 s | 1.6 s |
| cutting and lighting them | 2.7 s | 0.7 s |
| **share of all building** | **15.6 %** | **18.5 %** |
| memory on the graphics card | 21 to 30 MB | 23 MB |

So at rest four of five were never seen. In flight 60 % were, some time: building a patch only
where it is needed saves about half there. The coarser samples cost twice what the patches do.

## The ways

`cargo run --release -p atlas-mesh --example seams`: 140 real chunks, dug ones too, all six faces,
us, middle of 9, mean of the kind. Others worked on the machine; two runs agreed to some 15 % but
for the dug ones, and a busier third kept the order of the ways:

| | flat | hills | mountains | caves | dug |
|---|---|---|---|---|---|
| coarser samples from the generator | 4365 | 4647 | 4397 | 4900 | 3974 |
| patches as they were | 1902 | 2673 | 2388 | 3435 | 1309 |
| Transvoxel's tables, the mesher's way | 268 | 344 | 357 | 387 | 331 |
| the same without light | 148 | 190 | 193 | 226 | 217 |
| **outlines (each build)** | **119** | **152** | **147** | **123** | **73** |
| **caps (only those shown)** | 88 | 115 | 119 | 168 | 67 |
| fine samples bent, chunk meshed again | 579 | 1096 | 1432 | 1839 | 981 |
| (the chunk's own mesh) | 380 | 887 | 1229 | 1590 | 768 |
| (the chunk's samples) | 17665 | 23916 | 35124 | 47300 | 31516 |

Triangles and KB for six faces, in hills: patches 3894, 156 KB; tables 2241, 73; caps 6677, 138;
outlines 19 KB; the chunk itself 27,045, 600.

| way | a chunk build, hills | a change of level | needs of others | closed for certain | verdict |
|---|---|---|---|---|---|
| as it was | 7.3 ms | nothing | coarser samples | yes, one level apart | replaced |
| a. patches when needed | 0, and the fine face kept | 1.2 ms a face, and wait | coarser samples | not while it is built, unless the swap waits | saves about half in flight |
| b. samples bent | 0 | the fine chunk again: 1.1 ms and its samples (24 ms, or 0.5 MB kept a chunk) | coarser samples, those of chunks across edges too | **no** | dropped |
| c. tables | 0, and the fine face kept | 0.06 ms a face, 0.8 with the coarser samples | coarser samples, levels at most one apart | yes, with a fallback | good, but not simpler |
| d. skirts, overlap | about 0.1 ms (estimate) | nothing | nothing | **no** | not built |
| e. border vertices moved | some bytes a vertex (estimate) | a flag to the shader | coarser contour | **no** | not built |
| **f. caps** | **0.15 ms** | **0.02 ms a face shown** | **nothing** | **yes, any levels** | **built** |

**a.** The honest baseline. Either the swap to other levels waits for the patches, or there is a gap.

**b. Bent samples.** The fine face takes the coarse samples, in between by their lines. The two
borders still aren't one: within a coarse cell bilinear samples cross on a curve, the coarse mesh
on a straight line. Of the bent crossings 62 to 69 % lie off the coarse contour, up to 0.8 of a
fine cell. Moving those vertices as well (e) would close it. And a chunk must bend an edge or a
corner too where only a chunk diagonally across is coarser, or it parts from its own neighbours. Only
the border layer needs meshing again in principle, but vertices are shared, and the samples are gone
after a build.

**c. Transvoxel the flying-edges way** (the user's idea; `examples/seams/strip.rs`). Both faces as
rows of bits, a row's cut cells by shifts, triangles counted from the case numbers and vertices from
the bits, one allocation, each vertex once by its edge, [Lengyel's 512 cases](https://transvoxel.org/)
as published ([tables](https://github.com/EricLengyel/Transvoxel), checked against our mesher in
`crates/mesh/src/transvoxel`). At zero width, so neither mesh moves. It covers the same area as the
patches on every face tested (to 0.05 cells²), and is **8 times faster** than they are. The counting
pass is what makes it fast, and caps are made with the same one. It loses to caps for what it needs,
not for its speed: both sides' samples, a neighbour exactly one level away, and to be made again when
either side changes.

**d.** Skirts were taken out by the user (`docs/decisions/2026-12-22-no-skirts.md`): they stand out
of cave ceilings. A crossfade doesn't hide a gap that is there at rest, and terrain has none (only
trees fade).

**e.** A vertex can only go to a coarse one that is there. In 7 % of the cut cells at level 0, 32 %
at level 2 and 50 % at levels 4 and 5 the fine contour crosses a side the coarse one doesn't.

**f. Caps** aren't described in what we found; nearest is a skirt drawn "only where it is solid"
([Unity Discussions](https://discussions.unity.com/t/how-to-fix-lod-seams-with-marching-cubes/1684672)).
A patch is the rock of one side less that of the other. The cutting was only to leave out what both
have, and that lies inside the rock, where nobody sees it. Without the cutting neither side needs
the other. A wrong neighbour, a dug one, one two levels away or none at all: each body stays closed.

## Do two levels agree on the samples they share?

The tables take it that they do. Caves are carved at every level since 2026-12-14. Over 761,000
shared samples on real faces **31 differ** (0.004 %; by the contour 0.02 %); of 98,000 cut cells 114
(0.1 %) can't use the tables. None in caves, none from level 4 up. Dug chunks weren't in that count; an edit's
sign is the same at every level by its rule (`edits::at_step`).

- **What makes them differ:** the slope that turns height into distance is measured over two of the
  chunk's own steps (`WorldGen::columns`), and rock noise fades from a step of 8 (`distance_at`).
  Rounding never flips a sign: a distance of 0 or more is always solid.
- **Closing the odd cell:** cut as the patch does. Its neighbours all agree on the samples between
  them, so they fit. This is in the prototype.
- **Exactly never**, "as Transvoxel means it": the coarse chunk asks the fine rule on its faces.
  Estimated at the price of the coarser samples above, 4 to 5 ms a chunk, against 16 to 47 ms for
  the whole chunk's samples. The far view would hardly change: the same caves are there, and one
  border sample in 25,000 turns. The finest level stays as it is.
- Caps need none of this, so the generator stays as it is.

## In the game

The same flight and rest, counted again:

| | flight before | after | rest before | after |
|---|---|---|---|---|
| for seams, in the builds, a chunk | 7.06 ms | 0.14 ms | 8.94 ms | 0.15 ms |
| on the main thread, a chunk | not counted | 0.10 ms | not counted | 0.08 ms |
| share of building | 15.6 % | 0.4 % | 18.5 % | 0.5 % |
| on the graphics card | 23 MB | 3.4 MB | 23 MB | 3.6 MB |
| outlines in memory | 0 | 2.9 MB | 0 | 2.9 MB |

The most the main thread spent on it in one frame was 4.0 ms, once, while the world loaded.

**Flights**, 30 s at 65 units/s (`ATLAS_VIEW=60,100,85,22,48,30 ATLAS_FLY=60,25`), old and new in
turn, three times each with no other build or game running (checked every 2 s; disturbed ones were
flown again), frames held to 80 a second:

| | median ms | 99th percentile | worst | chunks waiting, mean | frames with any waiting |
|---|---|---|---|---|---|
| before | 12.5, 12.5, 12.5 | 22.5, 19.9, 22.9 | 61, 54, 61 | 4.0, 3.9, 4.0 | 27, 26, 27 % |
| after | 12.5, 12.5, 12.5 | 18.2, 22.2, 22.6 | 39, 63, 64 | 3.9, 3.8, 3.6 | 26, 26, 26 % |

**No difference to be told in play.** A seventh less building doesn't show where the generator takes
most of a build. The streaming's last step takes 0.10 ms a frame, 0.07 before.

**Pictures**, without trees, 1280 × 720, before and after:

| view | pixels that differ by over 8 | holes after | with seams left open |
|---|---|---|---|
| hills, from near | 1 | 0 | 1 hole |
| mountains | 34, the gap below | 0 | 11 holes |
| a mountainside over the window | 1: a hole before | 0 | 30 holes |
| far, from high up | 1 | 0 | 40, 40 and 59 holes |
| four pits dug across borders | 5 | 0 | |
| a deep cave | 0 | 0 | 0 (no border in its view) |
| the start | 0 | 0 | 11 holes |
| hills, mountains, with the old light | 1, 1 | 0 | |
| an eye inside rock | 7165 | 0 | 211 (sky through the ground, as before) |

"Left open" is `ATLAS_EXP=nopatches`. At first it left the walls of all-rock chunks standing; the
column was made again without them. They had hidden nothing: hills and mountainside are the same, and
the 48 first counted in the mountains had the gap below in them.

In the mountains there is **a gap of 34 pixels**, in a cave mouth far off: in the picture before, and
in one of two after. With every chunk built (`ATLAS_ALL=1`) neither way has it: a chunk the culling's
lines hadn't met, not a seam.

**On the move**, looking down so that no sky is in sight, 200 frames each, 2.4 and 2.7 units a frame:
sky through the ground in 59 and 6 frames before (77 and 6 pixels; 55 and 6 when run again), in
**none** after, both times. Likely
patches' corners on the middle of an edge; caps have none there.

**Digging at a border of levels**, 137 and 208 units off, 200 frames each, the eye still or moving
along the border, digging or building all the while: below the horizon sky through the ground in
**no** frame of 800 after. Before, in 2 frames of the 200 of one run and 4 of another, a pixel each.

**Chunks that are all rock.** Does another level's chunk have air on a face of theirs? From 20 eyes,
all levels: 9,988 such pairs, **none** has. So only digging can, and only there do they get walls.

**A load** (F9) makes every chunk stale at once. While stale chunks never fitted, all got caps in one
frame: 22 ms of streaming in it, a frame of 42 ms. Now chunks of the world before fit each other:
1.0 and 0.9 ms, a frame of 13 ms.

## What looks different

- **An eye inside rock** (flying through the ground) sees caps where detail changes: a wall of cut
  ground 120 units away or more. Before it saw through. From the air nothing is different.
- A cap's vertices have the material and light of their own samples; a patch had one a piece.

## What is left open

- A chunk come into sight and not built yet is a gap, as before; its neighbours show no cap to it.
- Caps are made in the frame that needs them, without a budget: held back, they would be holes.
- A chunk built in the background beside a dug one that waits for its remesh gets caps till nothing
  waits (a test shows it; it was never met on screen).
- With the old light on, caps of chunks under the ground cast shadows, which nobody sees.

## Not tested

Processors without AVX2 (caps use none). Time on the graphics card. A chunk's own twelve edges,
where two of its caps meet, may have a corner on one side only.
