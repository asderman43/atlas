---
status: current
updated: 2026-12-26
---

# How fast a chunk can be meshed

The user asked why meshing takes 7 ms, and for it to be 100 times faster. On `experiment/mesh-speed`;
the baseline is `c7250e7`. Machine: i5-9400F (6 cores, AVX2, 256 KB L2, 9 MB L3), Windows 11, about
3.2 GHz while others worked on it. Never compare with numbers from another machine.

**Reached: 11 to 15 times for the chunk (37 where it has no surface), twice for its seams; chunk and
seams together 4 to 5. Not 100.**

## What the 7 ms was

The prototype that said 7 ms timed the solid bits and the mesher alone, on the finest level. A build
then did as much again and more, that nobody had counted: sky light, packing the mesh for the graphics
card, and the patches at the seams. Per chunk, old way, middle of 9 runs, mean of the kind, in us:

| | empty | flat | hills | mountains | caves | edited |
|---|---|---|---|---|---|---|
| solid bits | 208 | 208 | 203 | 210 | 206 | 215 |
| finding cut cells | 60 | 79 | 107 | 159 | 168 | 124 |
| edges and their numbers | 6 | 332 | 813 | 1785 | 1788 | 1037 |
| positions, materials | 0 | 156 | 318 | 568 | 672 | 269 |
| normals | 0 | 213 | 486 | 1143 | 1123 | 619 |
| triangles written out | 0 | 241 | 777 | 2014 | 2210 | 1428 |
| **"meshing" so far** | **0.3 ms** | **1.2** | **2.7** | **5.9** | **6.2** | **3.7** |
| boxes | 0 | 31 | 103 | 220 | 261 | 162 |
| sky light | 822 | 2983 | 2544 | 1803 | 25 | 1669 |
| packing | 0 | 1315 | 3853 | 8746 | 9316 | 4999 |
| seams, six faces | 134 | 3813 | 5067 | 6083 | 7775 | 2842 |
| **all** | **1.2 ms** | **9.4** | **14.3** | **22.7** | **23.5** | **13.4** |

Mean triangles a chunk: 0, 11,800, 27,000, 49,700, 56,400, 32,100.

## How it was measured

`cargo run --release -p atlas-mesh --example mesh_speed`: 140 generated chunks round five places, all
levels but the topmost, at most 6 of a kind and level (kinds by how much the surface goes up and
down); 8 of them dug into with balls. The old code is kept beside it (`before.rs`, `before_seams.rs`), so both ways run in turn on
the same chunk, whose samples are in the cache, as just after generating.

**Sameness.** A digest over every corner of every triangle, in order: position, normal, light, flat or
not, materials, to the bit; and the number of vertices and the box. Old and new agree on all chunks,
patches included (`5b6876ec31066465`). Only the numbers of a chunk's vertices differ: they go plane by
plane now, not by first use. So the surface is the same and neighbours meet as before.

## Methods

Chunk without seams, best time, mean of the kind, us, in hills / mountains / caves:

| | hills | mountains | caves | |
|---|---|---|---|---|
| the old way | 9384 | 14641 | 16000 | |
| 1. straight into the packed format: sizes counted from the solid bits first, triangles from bits alone, vertices eight at a time (AVX2), light spread 64 samples at once | 1580 | 2890 | 2010 | kept |
| 2. flat-shaded rock as a second bit a sample; eight cells or edges found whatever there are, so nothing to guess wrong | 1440 | 2590 | 1670 | kept |
| 3. a cell's triangles by one shuffle of its twelve edges' numbers | with 4 | | | kept |
| 4. light only where a cell's corners differ in it, spread only in planes that change | 950 | 1500 | 1690 | kept |
| 5. a layer's cells in three short loops | 880 | 1320 | 1430 | kept |
| 6. samples round vertices read row by row, not fetched one by one | +1% | +2% | +4% | dropped: slower |
| 7. triangles left out whose vertices are known to be round | +3% | +3% | -1% | dropped: slower |
| 8. five triangle starts in one store, not three | +2% | +1% | +2% | dropped: slower |

(1 to 5 while others built on the machine: good to some 10%. 6 to 8 alone, on the finest level, three
runs in turn with the one before: the sum of the whole.) After 6, 7 and 8 brought nothing, in a row, it ended, as agreed.

Seams, six faces, in hills, us: 4987 before; 3940 with polygons on the stack in place of a list each;
2850 with one pass for both sides of a cut; 2400 with polygons cut in place, their length kept out of
memory. A chunk's patches are some 2300 pieces and 33,000 cuts.

- Guesses from counting operations were wrong here too: 6 to 8 each do fewer on paper.
- What helped most was not doing things: no list of loose corners to weld again (packing was the
  largest part), no light where it is even.

## Before and after

Three runs, old and new in turn on every chunk. The middle of 9 times a chunk, mean of the kind, and
of the three runs the middle one, us:

| | chunk, old | new | times | seams, old | new | times |
|---|---|---|---|---|---|---|
| empty | 1083 | 29 | 37 | 128 | 52 | 2.5 |
| flat | 5274 | 348 | 15 | 3581 | 1696 | 2.1 |
| hills | 9480 | 835 | 11 | 5086 | 2432 | 2.1 |
| mountains | 13848 | 1265 | 11 | 5174 | 2379 | 2.2 |
| caves | 14736 | 1300 | 11 | 6760 | 3083 | 2.2 |
| edited | 8968 | 666 | 13 | 2469 | 1155 | 2.1 |

Of a whole build that is some 9 to 17 ms less where there is a surface, by adding up; a build wasn't
timed as a whole. Generating and trees stay as they were. In the game, two views, one with
`ATLAS_EXP=lit`: the pictures are the same to the pixel but for the frame rate's number.

What is left, in hills on the finest level (370 us): triangles from bits 130, which vertices are flat
83, vertices 65, solid bits 32, light 36, second vertices 15, counting 6.

## Why not a hundred times

**What is proven, for this machine and this output:** every sample has to be read once (any one could
change the mesh) and every byte of the mesh written. Only that, measured (`-- floor`), us:

| | read | written | read + written | a 100th of the old | the new way |
|---|---|---|---|---|---|
| empty | 8.3 | 0 | 8 | 11 | 29 |
| flat | 8.6 | 10.6 (244 KB) | 19 | 56 | 381 |
| hills | 8.6 | 28.0 (600 KB) | 37 | 97 | 861 |
| mountains | 8.6 | 48.0 (1033 KB) | 57 | 142 | 1390 |
| caves | 6.8 | 75.8 (1454 KB) | 83 | 156 | 1513 |

So on one core no way is faster than about 250 times (hills) or 190 (caves), whatever it does. **That
does not rule out a hundred. It is not proven impossible.**

**Estimated, not proven:** in caves a hundredth leaves 74 us for the work itself, some 240,000 cycles
for about 32,000 cut edges and as many cells: under 4 cycles for each. In that time a cell's case must
be found, its edges' numbers put in order and it be known which vertices are flat; an edge needs a
division, and a normal a root and another division. The code now takes some 70. A half or a third of
that may be possible with much work; under 4 is not with any method known to us.

**The same 7 ms alone**, bits and mesher, against all of the new way, light and packing included: 3 to
5 times. The rest of the gain is what came after it.

## What else would help more

| | saves | cost |
|---|---|---|
| patches only for faces whose neighbour is coarser, when it is | most of the 1.8 to 3.5 ms of seams, and the generator's samples for them (2 to 3 ms, by the note on generating chunks, on another branch) | a small build when a neighbour's level changes; `stream.rs` |
| no sky light while lighting is off (`ATLAS_EXP=lit` alone shows it) | 20 to 200 us | a second kind of mesh |
| the generator writes the solid bits as it goes | up to 20 us | `crates/world` |
| one chunk on six threads | waiting, not work: at best 6 times less (not built) | cores the other chunks want |

## Untested

Processors without AVX2 run the plain twins: the same meshes (tested), their speed not measured. How
long the graphics card takes to draw the other vertex order wasn't measured.
