---
status: current
updated: 2026-12-25
---

# Objects of chunks that are not built

**Question**: how do other games know about an object whose chunk is not built, but which reaches
into one that is?

**Answer**: two ways. A cheap first step says *where objects are*, before any terrain, and a chunk
looks a fixed distance round itself for those that reach it; or a chunk is not finished until its
neighbours are partly built. The first fits atlas,
and our proposal is mostly that. One part should change: **which chunks are asked** should follow
from each kind's reach, not from "beside".

## What others do

| way | how | cost |
|---|---|---|
| **Minecraft structures** | A first step picks which structures start in a chunk, writing no blocks. A second looks over the 17x17 chunks round it and notes the starts that reach it; a start can't be referenced from further than 8 chunks ([NeoForged][neo]). Both steps come before the one that makes terrain. Both are saved with the chunk ([chunk format][fmt]). Where a start may be is one attempt in each cell of a grid ([structure sets][sets]). | A fixed, declared reach; 289 chunks looked at (*reported*). |
| **Minecraft features** (trees) | A chunk's decoration may write into the 3x3 round it, and needs its neighbours' earlier steps done first ([NeoForged][neo]). It spills into chunks already decorated, so the result can depend on the order ([wiki][wg]; the page could not be opened again to check). | Neighbours half built. Not a pure function. |
| **Ask again by position** | A block re-runs the tree function for its neighbour blocks and keeps what intersects itself ([Voxel Tools][vt]). | Trees are worked out more than once. The same page warns that with 3D terrain, finding where to stand may mean generating neighbours, "too slow". |
| **Grid of candidates** ([Veloren][vel]) | One jittered point a cell; a column reads the 3x3 cells round it, so reach is bounded by the spacing. | Nine hashes a column, plus what each tree needs. |
| **Unreal World Partition** | An actor goes to the lowest grid level whose cell is at least as large as its bounds, placed by its centre, so it overhangs at most half a cell. Actors that are not "spatially loaded" are always loaded ([Epic][wp]). | A list built in advance. |
| **Unreal HLOD** | Merged stand-in meshes show cells that are not loaded. *Second-hand*: [Epic's page][hlod] did not load for me; this is a search result's summary. | A build step. |

The idea to take from Unreal: sort objects **by size class**, each with its own grid. Then every
class looks one ring round, and one huge building doesn't widen the search for all trees.

## Hanging things

Minecraft's cave vines pick random points in a chunk, scan **up** at most 12 steps through air for a
face to hang from, and move one down ([game data, a mirror][vines]). Luanti can likewise place a
decoration on every ceiling of a mapchunk ([`all_ceilings`][lua]). Both do it while generating the
chunk; neither asks from outside.

The bounded scan is what would let us ask. With candidates in a 3D grid, each scanning at most N
up, and a longest length L, only candidates within reach of a box can matter, and each needs one
column of samples, not a chunk. N and L must be fixed per kind. *Estimated* by the
[earlier note](object-visibility.md): 2 ms a chunk for 25 places 60 units down (from 73 us for four
columns, *measured here*). A kind that must find every ceiling, however far, can't be asked this way.

## Being there in time

- Minecraft only decorates a chunk once its neighbours are far enough along ([NeoForged][neo]):
  nothing arrives late, at the cost of a wider ring of work.
- Unreal ranks cells by the viewer's velocity, and can stall the frame when loading falls behind
  ([streaming source][src]). atlas may not stall (`CLAUDE.md`).
- For atlas: ask ahead of the lines of sight, nearest and in the heading first, and fade what still
  comes late, as level changes already do (0.4 s, `docs/memory/foliage.md`).

## For our proposal

**Change: ask by reach.** The plan asks "each unknown chunk beside" a shown one. A level-0 chunk owns
60 units. The prototype's made-up things are longer, by choice and not by measure: one lamp of 162,
placed by hand to hang through a whole chunk, which "beside" missed (the other hanging things stop at 72);
buildings by a rule that stays under 240 (the longest placed is 236). Say instead: for a shown box, ask every unbuilt owner within that kind's largest reach, and
have the kind refuse, at build time or by a test, anything longer. The plan already says this for
buildings; make it the one rule. `rim::reaching` already takes boxes; its caller picks the owners.
*Sure* that adjacency is not enough for long objects; trees don't need more than it (13.3 tall and
5 sideways at scale 1, scale at most 1.35, canopies up to 3 times as wide in the larger far chunks: `rim.rs`).

**Keep**
- Trees by their four columns: it is "ask again by position", it was exact on 586 chunks
  (*measured here*), and atlas's generator being pure avoids Minecraft's order problem. *Sure.*
- A site list for buildings that depends on position alone, with sizes: Minecraft's starts and
  references. Add size classes if sizes differ widely. *Fairly sure*; untested. Such a list also
  knows a tall landmark without any chunk, should the rule for drawing want it.
- Drop nothing. The fallback "build every unknown chunk over a shown one" should not be needed if
  each hanging kind declares N and L. *Less sure*: no hanging generator exists to test it.

**Watch**
- The answer is only exact for the **level** the owner would be built at: `place` depends on it.
- Anything not made by the generator (built, moved by the player) can't be asked for by position;
  it needs a stored list of what it reaches, as Minecraft stores references ([chunk format][fmt]).

## Not found

A primary source on how any game streams large landmarks beyond Unreal's two mechanisms; how late
objects may arrive before players notice; a voxel engine that asks for ceiling objects from an
unbuilt chunk. Horizon Zero Dawn's placement slides were too large to open. How often atlas's
objects would appear late is not measured.

[neo]: https://docs.neoforged.net/docs/worldgen/chunkgeneration
[fmt]: https://minecraft.wiki/w/Chunk_format
[sets]: https://minecraft.wiki/w/Structure_set
[wg]: https://minecraft.wiki/w/World_generation
[vt]: https://voxel-tools.readthedocs.io/en/latest/procedural_generation/
[vel]: https://gitlab.com/veloren/veloren/-/raw/master/world/src/util/structure.rs
[wp]: https://dev.epicgames.com/documentation/unreal-engine/world-partition-in-unreal-engine
[hlod]: https://dev.epicgames.com/documentation/en-us/unreal-engine/world-partition---hierarchical-level-of-detail-in-unreal-engine
[vines]: https://raw.githubusercontent.com/misode/mcmeta/data/data/minecraft/worldgen/placed_feature/cave_vines.json
[lua]: https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md
[src]: https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/Engine/FWorldPartitionStreamingSource
