---
status: current
updated: 2026-12-25
---

# What a chunk could keep next

**Question.** Which data could a chunk keep so that nothing in sight is lost, with fewer special cases? Why, and what
the special cases are: [culling-lessons](../decisions/2026-12-25-culling-lessons.md). Someone starting the search
can begin at the [brief](#brief-for-the-search).

Numbers without a mark are *measured here* (in [culling-metadata](culling-metadata.md), [culling-speed](culling-speed.md), or
`research/object-visibility.md` on `experiment/object-visibility`, commit `e2d2490`), *reported* by a source, or
**E**, estimated in this note. Nothing was run for it.

## 1. The user's idea: parts that hold their objects

"Dividing stuff into quadrants again, and storing objects in them so we draw them anyways if the algorithm finds
them." Each chunk is split into parts, perhaps again and again as a tree. Each part lists the objects that touch it.
Whatever way of seeing finds a part, a line or a new algorithm, its objects are drawn, over-draw accepted. Ground and objects share
one structure, and it doesn't depend on rays.

**Others list objects this way.** Quake and Source list an object in every cell it touches and draw it if one is
visible (sources: `research/objects-visibility-rules.md`, same branch). An object across many parts is the price; a
[loose octree](https://tulrich.com/geekstuff/partitioning.html) avoids it with one owner and nodes twice as wide, so looser.

**Two near relatives were measured:**

| | what it was | at rest, ten scenes | triangles, times strict: hills / hillside / ten |
|---|---|---|---|
| blocks of half a chunk | objects grouped by where they stand; a group drawn if its box meets a *whole shown chunk* | none of those asked for missed; 7,332 objects too many (115,855 triangles); 17 in sight not drawn | - |
| 64 cells a chunk | the cells lines went through; an object there is drawn, and all in shown chunks | 0 in sight lost | 2.05 / 1.43 / 1.13 |
| for comparison: height check, with room | one number a chunk | 0 in sight lost | 1.51 / 1.43 / 1.10 |

On the move the cells lost 2, 2 and 6 in three of four flights, the height check 0, 0 and 6. Noting cells cost a pass some
110 us at rest, the height 14.

**What those did not try.** Objects *and* what is seen split into the same parts: the blocks split only objects, and the cells
drew a shown chunk's objects whole. A deeper tree. Ground in the same tree. Any way of finding parts but lines.

**What it says and costs.** `Words` is already such a tree: 4 a side, blocks of 16, 4 and 1 samples. Hang lists on its
blocks (the cells measured were 15 samples, so they don't line up with it). A bit a part for "holds an object", 8 bytes, and the
lists: **E** 0.1 to 1 KB a chunk with trees. Measured, for whole chunks: 158 bytes a chunk for groups, 36 for blocks.

**It would replace** "air counts as shown", the separate object rule, and perhaps the **height check**: a part under the line
isn't found, so its objects aren't drawn. A quarter of a fine chunk is 15 units, taller than a tree (13.3 at scale 1), which may be why
cells drew more than the height in hills; parts of 4 samples could be tighter. Else keep the lowest line, but for
each of 4 x 4 columns.

**Expected to break it.** Smaller parts are missed more by the same lines, so more is lost: the way of finding has to
visit parts, not sample them. And it doesn't touch lateness.

**Cheapest experiment.** In the object prototype: lists by `Words`' blocks of 16, then of 4; draw an object only if a part it
touches was found; found once by the fan, once by the 30,000 lines. Lost and triangles against the height check.

## 2. The others

**Seen from a small box round the eye** (from-region visibility).
- *Says:* what may be in sight from anywhere the eye can be in the next half second. Not data of a chunk alone, but a chunk
  could keep what makes it cheap: its rock shrunk by one or two steps, **E** 1 to 3 KB each.
- *Replaces:* hold, lines from round the eye, `FRESH`, setting off: the largest group.
- *Others:* shrink what hides by the eye's moves, then one point answers for all of them
  ([Wonka 2001](https://www.cg.tuwien.ac.at/research/vr/instantvis/eg2001paper7_final.pdf));
  [Trim Regions 2023](https://www.cg.tuwien.ac.at/research/publications/2023/voglreiter-2023-tro) does so on the graphics card at
  60 Hz (reported; abstract only). [Camera Offset Space](https://patents.google.com/patent/US11263797) does it per
  pixel, tried for head moves of 5 to 10 cm (its patent, read in excerpts).
- *Tried here:* rock grown thin by the eye's box hid 18.7% of parts still, 1.0% at ±2 units, 0 at ±4, at one eye
  ([cave-occlusion](cave-occlusion.md)). *Different now:* there each pixel needed thick rock; the box can also be
  covered by several eyes, which isn't proof but is what our extra lines already do.
- *Breaks it:* thin crusts over caves. *Cheapest test:* no new data. With the harness's truth, join what is in sight from 27 eyes in boxes of
  ±2, ±8 and ±20, and compare with one eye. If that is far over the budget, no datum can save it.

**Heights of the ground, known before a chunk is built.**
- *Says:* the highest ground in each of 4 x 4 columns: 16 to 32 bytes **E**, asked of the generator, which is a pure function.
  It only asks for chunks early; it never hides one. So caves, overhangs and edits can't make it wrong, only useless.
- *Replaces:* part of the lines sent ahead. *Aimed at* the chunks missing while flying, **if** they are found late.
- *Tried here:* the old horizon walk used such heights from level 3 up, about 0.3 ms an eye, off the frame ([culling](../culling.md)), but
  *to hide*. `Crests` (48 bytes) hold heights, only of chunks known.
- *Others:* a safe horizon for each block of a quadtree, one test a block
  ([Stewart 1997](https://research.cs.queensu.ca/home/jstewart/terrainSummary), the author's summary).
- *Breaks it:* more is built than seen, and the build queue gets longer. *Cheapest test:* a flying scene (below), with
  the ask on and off; count late frames and builds.

**Horizon outdoors, `words` in caves.** The baseline came near this: 0.14 ms a pass, but 508 MB of meshes and 34 chunks missed
against 9 (it read 32 KiB of samples a chunk near by). Two data, which the brief ruled out. Only the use above is new. **Not to try.**

**Openness by direction** (what gets through a chunk, for each of some directions). That is shafts and cards: 45 to 193 and 60 chunks
missed. It could come back only with bits that mean "*proven* shut"; for shafts that test was put at 15 T^4 beams and
milliseconds a chunk (**E**, earlier). Octants' face links hid almost nothing ([octants](../occluder/octant-connectivity.md)). **Not next.**

**Distances to the next rock.** They skip empty space, 3 to 5 times and then twice faster in
[NAADF](https://www.cg.tuwien.ac.at/research/publications/2026/ulschmid-2026-naadf/) (reported, graphics card, against DAGs). They
add nothing about what is hidden, `Words` already steps over whole blocks of air, and a line's cost is where it skims rock. **Not next.**

**Shared blocks: DAGs, 64-trees.** The same bits, smaller. Editable ones exist
([Careil 2020](https://diglib.eg.org/handle/10.1111/cgf13916)); a 64-tree shares far less than a DAG
([guide](https://dubiousconst282.github.io/2024/10/03/voxel-ray-tracing)). `Words` is a 64-tree already, 0.68 MB in all beside
130 MB of meshes: at best half a percent. It replaces no special case. **Not to try.**

## Order

First split the delay in the game (brief, step 0). Then:

1. **Parts that hold their objects.** One structure for ground and objects; the data is nearly there, and a relative lost nothing at rest.
2. **Seen from a box round the eye**, its size first. It could remove the most special cases, and it is cheap to rule out.
3. **Heights before building**, if chunks turn out to be found late. If they wait for their build, better order or faster builds come first.

## Brief for the search

**The goal**, in this order: nothing in sight lost, at rest and flying; then an over-draw budget (*proposed*, the user decides: ground
30%, objects twice the strict rule's triangles, 150 MB of meshes); then time (*proposed*: 1 ms, off the frame). One structure for ground and
objects, caves and hills, all levels. The user is open to any algorithm; it need not send lines.

**The problem it must solve.** The user, flying in the game: "some chunks are not shown when we flying over them"; they pop in after a
moment. Not diagnosed.

| cause | can better data or another algorithm solve it? | how to tell in the game |
|---|---|---|
| not found yet: no line got there | **yes**, both | not in `sightlog`'s "lacking", though it is in sight |
| found, not built yet: 17 to 64 ms a build by level, 6 at once | **no**, only by asking earlier; else build faster or in better order | in "lacking", and "pending" while it builds |
| built, but hidden | yes, but popping in speaks against it | in F4 orange. (Grey, not in memory, is either of the other two) |

- **Step 0: split the delay**, chunk by chunk: until found, waiting for a build, building, until drawn. `ATLAS_EXP=sightlog`
  logs passes and what is lacking, not yet these times. F4 holds culling and streaming, to look round at the moment.
- A hint, from the scenes only: the flood fill's longest wait for a chunk was 3 frames, `words`' 19 to 38, with the same build times. So there most
  of the worst wait looks like *finding* (inferred; the scenes run a fill every frame, though one takes 36 ms). What the
  fill still missed was mostly while chunks were being built. In the game, 24 frames of
  three moves showed 119, 567 and 0 pixels of holes.

**Numbers to beat.** i5-9400F, 6 cores, Windows 11; never compare across machines.

| `words`, 21 scenes | |
|---|---|
| chunks missed; ppm summed, by run | 12 to 13; 520 to 912 (single runs 141 to 1378) |
| still scenes with a miss, of 17 | 3 / 2 / 6 |
| "up over a ridge", 12 runs | 182 ppm at the mean, 0 to 724 |
| latest chunk | 22 to 34 frames of 60 a second |
| over-draw; meshes; metadata | 14 to 15%; 130 MB; 0.68 MB, 2.7 KB a chunk |
| a pass | 0.40 ms, worst 0.60 (middle scene); 0.5 in the game |
| making a chunk's data | 80 to 110 us |
| objects, height with room, ten scenes | 0 lost at rest, 6 on the move; 1.10 times strict, hills 1.51 (2.05 in whole groups) |

**How to test.**
- `cargo run --release --example isosurface_bench -- culling`: 21 scenes, the truth from the drawn triangles, three runs. `why=1` says
  what was missed. A new method is a `Method` in `examples/isosurface_bench/culling/mod.rs`.
- `-- replay`: time alone, the same each run (20 s). Nothing else may run beside it.
- `cargo run --release -p atlas-visibility --example object_visibility -- rules` (or `moving hills`), on `experiment/object-visibility`.
- **To add first: a flying-over scene.** The moving ones are short or slow (20 to 90 a second, "moving in hills" 8 units up). *Proposed:*
  level over hills and mountains, 30 and 100 units up, 40 and 100 a second, ten seconds, the look ahead and down. Score chunks and
  pixels missing a frame, the longest gap, and the delay in its four parts. Making scenes harder means every method runs again.
- In the game: the same flight against `ATLAS_ALL=1 ATLAS_CMD="culling off"`, holes by `image_diff` ([culling](../memory/culling.md)).

**Tried, and lost.**
- Flood fill by faces: a hill's air is one space, so all behind it was drawn.
- Flood fill with directions: 36 ms a fill, 27% over-draw; made stricter, chunks went dark.
- Bricks, slices, slabs: lose thin rock, 72 to 651% too much. But all solid is the bit that can be trusted.
- Shafts, cards, octant links: faces don't say what lies between; they missed much, or hid nothing.
- Cube of lit lines, near to far: 10.7 ms whole, 1.5 to 2.4 a face at a time, with more missed while moving.
- Look-back walk, sample by sample: 24 ms and more.
- Two tiers, 250 bytes far off: as good as `words`, 4.4 MB in all. The user chose `words`.
- Line of sight a chunk, and a horizon walk: 508 MB of meshes.
- Portals: a walk narrowed at openings hid 3% more for three times the time ([sight-walk](../occluder/sight-walk.md)).
- Lines that look for trees: taken out by the user's order. Don't bring them back unasked.

**Open questions.**
1. Is a missing chunk late to be found, or late to be built?
2. What does over-draw cost a frame? Nobody has varied it alone.
3. How much more is in sight from a box round the eye than from one point?
4. Can a way that visits parts, near to far, stay under 1 ms? The two walks and the fill died of the number of boxes; larger parts with over-draw
   allowed were never timed.
5. How small must a part be to do without the height check, and how many lists is an object then in?
6. How can a chunk never built be asked for in time without building too much?

**Not read:** the bodies of Trim Regions and Stewart 1997, and Careil 2020 past a search result; NAADF's and Camera Offset Space's papers were too large
to open. No source was found that keeps, a chunk, data like ours for caves and open land together.
