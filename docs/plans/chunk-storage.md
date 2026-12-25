---
status: proposed
updated: 2026-12-25
---

# Plan: how chunks are kept, for a world that simulates

## Now

- Proposed, not agreed as a whole. Nothing is built. Two points are decided: "What the player
  notices", and chunk data and meshes on disk. First step: the experiment under "Building it".
- What is kept *about* a chunk (the culling's metadata, how hot it is), and how sight decides what stays:
  [chunk-records](chunk-records.md). Where the two differ on meshes or `Words`, that one holds.
- Water is not coming back with this. A fluid is only the hardest case to design for.
- Facts and sources: [simulated-chunks](../research/simulated-chunks.md), [chunk-scheduling](../research/chunk-scheduling.md),
  [chunk-memory](../research/chunk-memory.md), [chunk-compression](../research/chunk-compression.md). Numbers here are *estimated* unless marked.

## The idea

**One store holds every chunk's samples. Everyone else asks it.** Today three things hold them: the window
(`Terrain`), the edits (`EditStore`) and the loaded save. The edits only grow: a chunk edited all over takes 1 to 2 MB
there, and is never let go. A drawn chunk needs only its mesh; a simulated one needs its samples, seen or not.
So being kept and being drawn are separate.

## The states

| State | Held | Goes on when |
|---|---|---|
| **Made again** | nothing: the generator makes it, if the disk cache lacks it | someone pins it |
| **Open** | bricks, ready to read and write, 90 to 430 KB | no pin for 10 s: changed, it is packed; unchanged, dropped once the disk cache has it |
| **Packed** | LZ4, each brick by itself, 15 to 45 KB | pinned: open. Memory short: to disk |
| **On disk** | its place in a file | pinned: read and opened |

- A **pin** says who needs a chunk open: a simulation, a simulation's neighbour, the edit window, a build, a save.
  Minecraft's tickets work this way.
- **Simulated** is a pin plus a list of what moves, chosen by distance from the player, never by sight. The ring
  round it is open to read but stands still. A chunk starts once the neighbours it reads are open.
- **Asleep:** nothing moves in it. It gives its pin back, and wakes when a neighbour or an edit touches it.

## Bricks

A chunk is its 60³ own samples, as in the saves, cut into 5³ bricks of 12³. (The 16³ bricks of `EditStore` don't line
up with chunks.) A brick is one value if it is all alike, else 3.4 KB, shared and copied only when written.

- **Read:** chunk, brick, sample. The mesher gets its 64³ buffer put together from
  the chunk and its neighbours, so no border is held twice.
- **Insert and delete:** one pointer is swapped. Whoever still reads the old chunk keeps it.
- **A changed bit a sample,** in changed bricks only.
- **More than ground:** a simulation brings its own layer (such as an amount a sample) in the same bricks, packed and
  saved with it. `Sample` stays as it is.

## A simulation step

1. It reads the bricks as the last tick left them, across borders too, and writes new ones. So order doesn't matter,
   and no two threads write the same brick.
2. Only bricks on the moving list are stepped. One that changed keeps itself and its neighbours on it.
3. At the end all new bricks go in together, on the main thread: pointers only.
4. A side towards a chunk that isn't simulated is a wall, so nothing is lost there.

| What | Cost |
|---|---|
| A step of one brick, simple rule | 10 to 35 us, so 1 to 4 ms for a chunk moving all over |
| An edit | some bricks copied, 3.4 KB each |
| The ground's mesh again, level 0 | 8 ms (*measured here*, without seams and trees) |
| Its culling bits again | 0.1 ms (*measured here*) |

**Made anew only when needed:** the ground's mesh if a ground sample changed, at most 4 times a second a chunk, chunks
sharing a border together. `Words` only if a sample turned from rock to air or back. Other layers touch neither.
A player's edit has no such limit.

## Changed chunks: saving, and seen from afar

- What a simulation changed is no longer what the generator makes. It is saved whole, as edited
  chunks are now, with the changed bits, its layer and the list of what was moving, so it goes on after a load. That is a new save version.
- **A save is one tick.** Pointers to all changed chunks are taken between two ticks and written off the frame.
  Neighbours from different ticks could lose or double what flows between them.
- **The scratch file.** Saves happen when the player asks, so an unsaved chunk can't be put in a slot to make room. It
  goes to a file of this session, and from there into the slot at the next save. A load or a new start empties it.
  The save slots are never touched.
- Saves are renamed into place but never forced to disk today. Force them, or a power cut may lose both.
- Chunks only visited are saved as now, made again at the save if they were dropped.
- **Packed the same way in memory and on disk:** each brick's density, material and changed bits by themselves, with LZ4
  ([chunk-compression](../research/chunk-compression.md)). Unpacking takes some 0.1 ms, today's zlib 1.3. An edit packs only its
  bricks again. If the benchmark there finds zstd much smaller, the disk takes that.
- **Unchanged chunks go to disk too, samples and mesh** (decided by the user, 2026-12-25): every chunk that was built, with no size limit
  and no automatic deletion for now. Deleting land not visited for long may come later, when the user asks. It is a cache that can
  be deleted by hand at any time: [chunk-records](chunk-records.md), "On disk", with how fast it grows. The limit on *memory* below stays. It is neither the scratch file nor a save slot.
- **Coarse levels** lay changed samples over the generator, as now. Each changed chunk also keeps every 4th
  sample (7 KB), so levels 2 and up need not open it. They are rebuilt when it settles, or every 2 s at most.

## Memory

Aim for 768 MB, never over 1 GB. Kept meshes have their own cap, since they lie on the graphics card. When over the aim, these go first:

1. unchanged chunks no one pins, longest unused first: the disk cache or the save has them, or the generator makes them;
2. open changed chunks no one pins: packed;
3. packed chunks whose copy is on disk;
4. packed chunks not on disk yet: written, then dropped.

**Never:** a pinned chunk, or a changed one with no copy on disk. At the ceiling the farthest simulated chunks are
frozen, and no new ones start. If the disk is full, simulations stop and the player is told; the
cache stops long before that, to leave room for the scratch file and saves.

## Who gets the cores

Bevy's pools know no priority, and a running job can't be stopped: a build of 64 ms or more would hold up a tick of
50 ms. So world jobs get **one queue of our own on the 4 threads** builds use now. While something is simulated, one
thread takes only short jobs (tick, opening a chunk); else it builds too. The cost is up to a quarter of the building.

Order, a waiting job slowly rising:

1. the tick, and chunks it must open
2. the player's edits
3. chunks missing in sight
4. blurry chunks in sight, and simulated ground's meshes
5. builds out of sight, packing, saving (one at a time; packing and writing go second when memory is at its ceiling)

- **Tick:** 20 a second, off the frame, one at a time. On one thread, 30 ms of each 50, that is 850 to 3,000 moving
  bricks. A late tick is not caught up: the simulation slows, the frame doesn't.
- **On the frame:** put finished ticks in place (1 ms), finished meshes (3 ms, as now). That
  also limits uploading; Bevy's own limit can open holes.
- **When it is busy, given up in this order:** packing ahead, building ahead, far simulations every tick (then every
  2nd, every 4th; towards a chunk that skips a tick, the border is a wall), fresh meshes of simulated ground, the
  tick's speed. Never an edit or a changed chunk.

## How it fits what is there

| Now | Then |
|---|---|
| `Terrain`, the window | a box of pinned chunks; moving it moves pins |
| `EditStore` | the same calls, over the store. Builds look up chunks instead of walking all bricks |
| `ChunkSaves`, `regions` | the packed state and the disk state; a save is read chunk by chunk, not all into memory |
| `Words` | the same bits, kept in the chunk's record, so they outlive samples and mesh |
| LOD, `swap` | a build pins what it reads; `swap` changes as in `chunk-records.md` |
| the kept meshes of `experiment/chunk-speed` | stay beside the store. They need: node and version in, mesh out; forget a node; a cap in bytes |

A chunk's **version** goes up with every change, so meshes, packed copies and saves know when they are out of date.

## Building it

0. **Experiment, for the riskiest part: does a tick stay on time while builds fill every core?** A small program, no
   game: real builds on 4 threads beside a stand-in tick of 1,000 dummy bricks, with and without the kept thread.
   Good: 99% of ticks done within 50 ms, and at most a quarter fewer chunks. If not: cut builds into short steps.
   In the same run, the packed size of 100 real chunks: it decides the memory numbers.
1. The store in `atlas-world`: bricks, pins, versions, packing. Tests only.
2. `EditStore` over it: its tests and the saves' pass as they are.
3. The memory limit and the scratch file: a test changes more than fits and reads it all back.
4. The queue, for builds alone: chunks a second no lower than before.
5. The window as pins, once the rest is trusted, since digging hangs on it.
6. The tick with a test rule only we can turn on, the new save version, the coarse copies.

Parts 1 to 3 pay without any simulation: long digging no longer eats memory.

## What the player notices

- **Decided** (the user, 2026-12-25): what moves, like a fluid, freezes when the player is far away, and goes on from
  there when they come back. It does not catch up.
- **Default, not confirmed:** when the computer can't keep up, far things move jerkily first, and only then everything
  slows down. The user was told, and has neither agreed nor objected.
