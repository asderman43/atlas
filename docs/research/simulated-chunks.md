---
status: current
updated: 2026-12-25
---

# Chunks that are simulated: which stay, how they meet, what is saved

## Question

How do streamed voxel or grid worlds with a running simulation decide which chunks stay in
memory and in what form, simulate across borders, and save the results? Formats and codec
speeds are in `chunk-memory.md`. Nothing was run. All figures are *reported* unless marked.

## Answer

- Simulation reach is set apart from view reach. Around the ticking chunks is a ring that is
  loaded and readable but does not tick.
- Settled cells are skipped by a list of pending positions (Minecraft, Luanti) or a dirty
  rectangle per chunk (Noita).
- A changed chunk is saved before it is dropped. Pending work is saved with it (Minecraft)
  or a timestamp lets it catch up (Luanti).
- Far views draw separate, coarser data that is not simulated (Distant Horizons,
  `godot_voxel`).
- I found no engine that says it keeps far simulated chunks compressed in memory.

## Which stay, and in what state

**Minecraft Java** (community wiki, so second-hand). Tickets give chunks a level, lower is
stronger, and it rises by 1 per chunk outwards [1]. Level 31 ticks entities, 32 ticks blocks
only, 33 ("border") is accessible but runs nothing, 34 and up is inaccessible [1]. The
simulation square is `min(2s+1, 63)` chunks wide for simulation distance `s`, apart from
render distance [1].

**Paper / Moonrise** (source). A chunk may not unload while its ticket level holds it, while
neighbours use it, or while loading, generation or serialization is pending. Unload runs in
stages and is abandoned if the chunk is wanted again meanwhile [2]. Paper delays unloads by
10 s by default [3].

**Luanti** (source). Active blocks are within `active_block_range` of a player, default 4
blocks of 16 nodes [4][5]. Unused blocks unload after 29 s by default [5], and only with no
references [6].

## Skipping settled cells

- **Minecraft:** a block asks for a *scheduled tick*; only those positions are run. Fluids
  use this. At most 65,536 a game tick [7].
- **Luanti:** a queue of liquid positions, run every 1 s by default, at most 100,000 a step
  [5][8][9]. A changed node re-queues neighbours. The queue is processed at most once a step
  [8]. An optional purge drops the oldest entries if it keeps growing (off by default) [5][8].
- **Noita:** 64×64 chunks, each with a dirty rectangle of pixels to update [10] (third-party
  write-up of the GDC talk [11]).
- **OpenVDB:** each voxel or uniform tile is active or inactive [12]. Its `LeafManager` is
  for changing values over a static topology, with extra buffers for time steps [13].
  NanoVDB is read-only by design, so it does not suit a changing set [14].
- **SPGrid:** sparse uniform grids on virtual-memory paging, for stencil kernels [15]
  (abstract only).

## Across borders

Two patterns.

- **Ghost cells:** each block holds a copy of its neighbours' edge, refreshed by an explicit
  call (AMReX `FillBoundary`) that never changes owned cells [16].
- **Write the neighbour directly, in phases:** Noita updates in place in four checkerboard
  passes. A chunk's thread may move pixels up to 32 past its edges, so no two threads touch
  the same pixel [10].

Double buffering makes the result independent of update order, at the cost of a second copy
of the state [17]. In-place passes (Noita) need no second copy and depend on the order.

Luanti reads neighbours directly. Where a side or upper neighbour is not loaded, a liquid
node keeps its level, as a source may be there; an unloaded node below is treated
separately [8].

## The edge, and waking later

- **Minecraft:** fluid flows one block out of a block-ticking chunk and waits there until
  the next chunk's level improves [1]. The area just freezes.
- **Minecraft saves pending work:** `block_ticks` and `fluid_ticks` are stored in the chunk,
  each with block, position, priority and ticks remaining (may be negative). So flows resume
  after a reload [18].
- **Luanti catches up only where asked:** a block coming back gets the seconds since it was
  last active. Node timers are advanced by it, and load-time modifiers receive it [4][19].
  Random-chance modifiers raise their chance on return (`catch_up`, on by default) [19].
- **Luanti liquids:** `save()` in `servermap.cpp` writes blocks, and I saw no write of the
  liquid queue [8]. Pending flow may be lost on restart (my inference).

## Saving and eviction

- Minecraft Java autosaves every 6,000 ticks (5 minutes) [20].
- Paper saves at most 24 chunks a tick by default [3]. Moonrise skips chunks not marked
  unsaved [2], and picks autosaves by time since the last save [21].
- Luanti saves important changes every 5.3 s by default [5][9]. A modified block is saved
  before unload, and stays if the save fails [6].
- `godot_voxel` saves only modified blocks by default, on unload or on request,
  asynchronously [22]. Unloading with no save list given discards changes [23].
- Noita (developer answer as quoted in a third party's notes): 512×512 areas, about 12 kept,
  old ones saved to disk [24].

## Distant views

- **Distant Horizons** keeps its own LOD database. Rows carry `ApplyToParent` and
  `ApplyToChildren` flags that drive passing changes between levels, and a compression mode
  [25]. Version 2.4.0 uses block-wise Zstd only [26].
- **`godot_voxel`:** only full resolution is edited, near the viewer [27]. Edits are
  downscaled into parent levels, one level at a time, and must be before saving. In
  streaming mode a parent that is not loaded is skipped with an error [23].

## What carries over to atlas

These are my inferences.

**Fits**

- Three sets, each with its own radius: simulated, a readable ring at least one chunk wider,
  and drawn. The window and level-0 distance should not decide the first by accident.
- An active set per chunk, or per brick (`EditStore` already uses 16³). Cost: the
  bookkeeping, and waking neighbours across borders.
- Saving the active set, or a last-simulated time, with the chunk. This is a `VERSION` bump.
- The 2-sample apron can serve as ghost cells for a reach of 2 or less. The 64³ buffer is
  about 18% apron (*estimated*, arithmetic). It must be refreshed each step.
- A second buffer only for chunks being stepped: 512 KiB more each (*estimated*), if the
  whole sample is double-buffered. All 32 window chunks would add 16 MiB (*estimated*).

**Does not fit as is**

- Atlas writes saves when the player saves, not on unload. So a changed chunk that leaves the
  simulated set must stay in RAM until saved, raw or compressed. The clean copy is not enough.
- Every change must be `record`ed (`window-edits.md`). `record` marks a whole box as edited.
  A simulation stepping through it would mark unchanged samples as edited and dirty chunks
  often. A design likely needs its own write path.
- Coarse nodes lay only edited samples (`saves.md`). That already shows changes far off, but
  its cost under constant change is unknown.
- The generator stays pure; time-dependent state has to live in stored data.

## Not found

- Teardown: nothing primary on sleeping voxel simulation or streaming.
- The Noita talk itself (video or transcript), its behaviour at the simulated edge, and
  catch-up. [24] is third hand, and the Reddit original was not opened.
- Mojang's source. Nothing official on Minecraft's ticket levels.
- The SPGrid, VDB and ghost-cell pattern PDFs could not be read here (no PDF renderer).
- DH's enum of compression modes (HTTP 403), and what it does for unloaded chunks.
- Any published figure for keeping far simulated chunks compressed in RAM.

## Sources

1. [Minecraft Wiki, Chunk](https://minecraft.wiki/w/Chunk)
2. [Moonrise `NewChunkHolder.java`](https://raw.githubusercontent.com/Tuinity/Moonrise/master/src/main/java/ca/spottedleaf/moonrise/patches/chunk_system/scheduling/NewChunkHolder.java)
3. [Paper world configuration](https://docs.papermc.io/paper/reference/world-configuration/)
4. [Luanti `serverenvironment.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/serverenvironment.cpp)
5. [Luanti `settingtypes.txt`](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/settingtypes.txt)
6. [Luanti `map.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/map.cpp)
7. [Minecraft Wiki, Tick](https://minecraft.wiki/w/Tick)
8. [Luanti `servermap.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/servermap.cpp)
9. [Luanti `server.cpp`](https://raw.githubusercontent.com/luanti-org/luanti/master/src/server.cpp)
10. [80.lv, Noita: a game based on falling sand simulation](https://80.lv/articles/noita-a-game-based-on-falling-sand-simulation)
11. [GDC Vault, Exploring the Tech and Design of Noita](https://gdcvault.com/play/1025695/Exploring-the-Tech-and-Design) (not watched)
12. [OpenVDB overview](https://www.openvdb.org/documentation/doxygen/overview.html)
13. [OpenVDB `LeafManager.h`](https://raw.githubusercontent.com/AcademySoftwareFoundation/openvdb/master/openvdb/openvdb/tree/LeafManager.h)
14. [`NanoVDB.h`](https://raw.githubusercontent.com/AcademySoftwareFoundation/openvdb/master/nanovdb/nanovdb/NanoVDB.h)
15. [SPGrid project page](https://pages.cs.wisc.edu/~sifakis/project_pages/SPGrid.html)
16. [AMReX documentation, Basics](https://amrex-codes.github.io/amrex/docs_html/Basics.html)
17. [Nystrom, Game Programming Patterns, Double Buffer](https://gameprogrammingpatterns.com/double-buffer.html)
18. [Minecraft Wiki, Chunk format](https://minecraft.wiki/w/Chunk_format)
19. [Luanti `lua_api.md`](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
20. [Minecraft Wiki, Autosave](https://minecraft.wiki/w/Autosave)
21. [Moonrise `ChunkHolderManager.java`](https://raw.githubusercontent.com/Tuinity/Moonrise/master/src/main/java/ca/spottedleaf/moonrise/patches/chunk_system/scheduling/ChunkHolderManager.java)
22. [`godot_voxel` streams](https://raw.githubusercontent.com/Zylann/godot_voxel/master/doc/source/streams.md)
23. [`godot_voxel` `voxel_data.cpp`](https://raw.githubusercontent.com/Zylann/godot_voxel/master/storage/voxel_data.cpp)
24. [Noita dev log notes (third party)](https://benlau6.github.io/notes/noita/)
25. [Distant Horizons `FullDataSourceV2Repo.java`](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/raw/main/core/src/main/java/com/seibel/distanthorizons/core/sql/repo/FullDataSourceV2Repo.java)
26. [Distant Horizons 2.4.0 changelog](https://modrinth.com/mod/distanthorizons/version/2.4.0-b-1.20.2)
27. [`godot_voxel` smooth terrain](https://voxel-tools.readthedocs.io/en/latest/smooth_terrain/)

Source files were read through a summarizing fetch tool, not line by line.
