---
status: proposed
updated: 2026-12-25
now: docs/memory/culling.md
---

# What culling taught us: lose nothing first

The order of the goal and "keep iterating on the metadata" are the user's (2026-12-25). The numbers for a
budget are **proposals for the user**. Runs apart by `/`. [M] is
[culling-metadata](../research/culling-metadata.md), [S] [culling-speed](../research/culling-speed.md), [O] is
`research/object-visibility.md` on `experiment/object-visibility`.

## Lessons

**1. Missing what is in sight is worse than drawing what is hidden.** Rules made to hide more lost things:

| rule | drew too much | lost |
|---|---|---|
| flood fill, a tile open only if its middle is [M] | -4% hills, -19% hillside | about 3500 ppm |
| flood fill, tiles rounded nearer [M] | 42% for 55%, one scene | 39 chunks dark for two frames |
| shafts 3 / cards 10 [M] | 73 / 239% | 140 / 60 chunks |
| objects: only those touching a shown chunk [O] | the least | 23 at rest, for good; 220 on the move |
| objects: by the lowest line, with room [O] | 1.1 times that, ten scenes; 1.5 hills | 0 at rest; 6 on the move |

**2. But drawing more doesn't by itself lose less, and exact data isn't what loses.** This goes against "perfect
culling is bad". Cards drew 239% too much and still lost 60 chunks. `words`, exact at the surface, drew 15% too
much and lost 9; bricks 10 lost none, for 343% [M]. What loses is a bit that says "shut" without proof, lines
that haven't found a chunk, and answers that come late.

**3. Where over-draw hurts is known; what it costs a frame is not.**
- *Memory:* 122 MB of meshes with `words`, 631 with bricks 10 [M]. The old baseline drew only 13% too much and held 521:
  what is held and what is drawn are two numbers.
- *Trees:* drawing all neighbours' takes 3.3 times the strict rule's triangles in hills [O].
- *Frame time:* no run varies over-draw alone. Hints: on another machine, 28% more triangles came with 3.9% fewer
  frames, with fewer entities too ([visibility](../visibility.md)); its GPU was held by pixels, but its slowest
  frames were heavy in triangles ([frame-pacing](../research/frame-pacing.md)). **Measure this before fixing a budget.**

**4. One small metadata per chunk works. Keep it, and iterate.** About 2.7 KB a chunk, 0.68 MB in all, in place of
32 KiB and 7.8 MB; ground meshes 508 to 130 MB; one rule for caves, hills and every level [M]; and a pass now takes 0.40 ms
[S]. It can't say that nothing was missed, know a chunk never built, or say what stands on
the ground. It is half a percent of the meshes' memory: the next data should *say more*, not be smaller.
[What to try](../research/culling-next-datatypes.md).

**5. Not solved: chunks missing while flying.** The user, from the game: "some chunks are not shown when we flying
over them", and they pop in after a moment. So they are *not found yet*, or *found and not built yet*, not built and
hidden. Which of the two is not measured. In the scenes the worst miss is "up over a ridge", 0 to 1058
ppm by luck, and the latest chunk comes after 19 to 38 frames, 0.3 to 0.6 s [M, S]. Near chunks kept, crests
first, the way ahead, all near drawn on setting off: all are in, and none ended it.

## The goal from now on

1. **Nothing in sight is lost**, at rest and flying. `words` isn't there: 3 / 2 / 6 of 17 still scenes had a miss [M].
2. **Then an over-draw budget.** *Proposed:* ground up to 30% too many triangles (now 15), objects up to twice the
   strict rule's, 150 MB of meshes (now 130).
3. **Then time.** *Proposed:* 1 ms a pass, off the frame.

## What feels like a hack, and why

None is wrong; each mends one of four gaps. **S**: lines are samples. **L**: answers and builds are late. **B**: a chunk
answers yes or no as a whole. **C**: samples are cubes, the mesh isn't.

| special case | makes up for | gap | goes away with |
|---|---|---|---|
| hold times (`HOLD`, `KEEP`) | a line doesn't hit the same sliver each pass | S | an answer for a region of eyes; some hold stays against flicker |
| lines from round the eye and ahead (`Close`, `Near`), all near drawn on setting off | the eye has moved when the answer, or the mesh, comes | L | an answer for a region; looking ahead for *builds* is inherent |
| `FRESH`: just built is drawn unmet | built before a line from the eye met it | S, L | the same |
| aimed lines, crests | a crest is a sliver | S | a way that visits instead of sampling |
| time left when a rest ends | what was found only by resting long | S | the same |
| air counts as shown; chunks a line went through (objects) | "met" is about ground, not space | B | parts of a chunk, marked when seen into |
| lowest line, a fifteenth to spare (objects) | a whole chunk is too coarse; the spare is for lines not sent | B, S | the same parts, if small enough |
| a face's neighbour is met too (`beside`) | a pit in the mesh that cubes shut | C | bits made from the mesh's cells |
| an eye in or beside rock | rock isn't drawn from behind, and samples don't tell the side | C | beside: such bits. In rock: inherent |

So most of them mend *how we look and when*, not the metadata. Better data alone removes B and C;
S and L need another way to look, or an answer that holds for more than one eye. Inherent: a mesh takes time
to build, and a chunk never built can't be known.
