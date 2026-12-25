---
status: current
updated: 2026-12-25
---

# Memory limit and core sharing for a streaming world

## Question

How do streaming engines keep a memory limit and share a few cores between a fixed tick, chunk building, packing, saving and uploading, without blocking the frame? Nothing was run. Builds on [chunk-memory](chunk-memory.md), [lod-loading](lod-loading.md) (upload limit) and [frame-pacing](frame-pacing.md).

## Answer

- Bevy's pools have no priorities. Keep our own priority queue and hand the pool only a few jobs.
- The compute pool has 2 threads here (*estimated* from the code). Long jobs on it can stall systems.
- Budget with a soft target and a hard ceiling, never evict what is in use, and coarsen under pressure.
- A late fixed tick is caught up, up to 250 ms a frame. Choose a lower cap or drop time.
- Our saves rename a temporary file but never sync it.

## Bevy 0.16.1 pools and ticks

- **No priority.** `spawn` passes the future to `async-executor` and takes no priority ([task_pool.rs][tp]).
- **Order is roughly spawn order, not promised.** Woken tasks join one first-in first-out queue. A worker takes one and moves half the rest to its own queue; idle workers steal from others, from a random start ([async-executor 1.13.3][ae]).
- **A yield goes to the back** of that queue, behind everything waiting (inferred from [the same code][ae]).
- **Threads.** On 6: IO 1, async compute 4, compute 2 (the minimum) ([pool plugin](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_app/src/task_pool_plugin.rs), `task_pools`; *estimated* by hand).
- **Systems need compute workers.** The schedule's scope does not run pool tasks itself ([`scope_with_executor(false, ..)`](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_ecs/src/schedule/executor/multi_threaded.rs#L221)). So if long tasks hold both workers, `Send` systems wait (inferred).
- **`ComputeTaskPool::scope` can take strangers.** It runs any queued pool task while it waits, so a long one can delay its return ([docs and code][tp]). Atlas's edit remesh uses it.
- **Catch-up.** `FixedUpdate` runs `while` a whole timestep is owed ([fixed.rs](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_time/src/fixed.rs#L245)). `Time<Virtual>` drops anything over `max_delta`, default 250 ms ([virt.rs](https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_time/src/virt.rs)). At the default 64 Hz that is up to 16 ticks in a frame (*estimated*). `discard_overstep` can drop owed time.

## Priorities without preemption

A running job cannot be interrupted, so an urgent one waits for a free thread.

- **godot_voxel** runs its own threads. They take the highest priority, re-sort periodically, drop cancelled tasks, run at most one "serial" task at a time, and set postponed tasks aside. It reserves no thread ([task runner](https://github.com/Zylann/godot_voxel/blob/master/util/tasks/threaded_task_runner.cpp)).
- For atlas (inferred): few slots, so order is chosen late; steps short enough to bound the wait; a cap on background jobs (pack, save), which leaves room for urgent ones; age added to priority against starvation. I found no source for the last two.
- Async tasks share a thread only at `await`. `build_mesh` has none ([lod-loading](lod-loading.md)).

## Eviction under a byte budget

| Policy | How | Cost |
|---|---|---|
| LRU, used-this-frame protected | CesiumJS | a list; blind to rebuild cost |
| Clock sweep | PostgreSQL | a counter each; rough recency |
| GreedyDual-Size | keep by cost ÷ size plus age | a priority queue; needs measured costs |

- **CesiumJS** unloads least recent first while over `cacheBytes`, never tiles used this frame ([cache](https://github.com/CesiumGS/cesium/blob/main/packages/engine/Source/Scene/Cesium3DTilesetCache.js)). What the view needs may overflow by `maximumCacheOverflowBytes`. Past that, it raises the allowed screen error by 2% steps, and holds it until the view moves ([tileset](https://github.com/CesiumGS/cesium/blob/main/packages/engine/Source/Scene/Cesium3DTileset.js)).
- **Unreal** fits textures to a pool by lowering quality. Hidden ones lose detail first; forced-loaded, landscape and already-missing ones are kept longest ([overview](https://dev.epicgames.com/documentation/en-us/unreal-engine/texture-streaming-overview-for-unreal-engine)).
- **PostgreSQL** never reuses a pinned page. A dirty victim is written first. A background writer cleans pages ahead so that users seldom wait ([README](https://github.com/postgres/postgres/blob/master/src/backend/storage/buffer/README), [settings](https://www.postgresql.org/docs/current/runtime-config-resource.html)). Big scans use a small ring, so they don't flush the cache.
- **GreedyDual-Size:** H = L + cost ÷ size, set on each use. Evict the lowest H and set L to it ([Cao and Irani 1997](https://www.usenix.org/legacy/publications/library/proceedings/usits97/full_papers/cao/cao_html/node8.html)). It was tested on web proxies, not games.

## Tick overload

- **Spiral of death:** each late frame asks for more steps, which makes the next later. Keep steps well under real time, or cap them and let the game slow ([Fiedler](https://gafferongames.com/post/fix_your_timestep/)).
- **Factorio** runs in slow motion when a tick passes 16.7 ms ([wiki](https://wiki.factorio.com/Tutorial:Diagnosing_performance_issues)).
- **Minecraft** (community wiki, *second-hand*) slows past 50 ms a tick, resets its schedule when 2 s behind, and caps scheduled block ticks at 65,536 a tick in Java ([Tick](https://minecraft.wiki/w/Tick)).

## Crash-safe saving

- **LMDB** never overwrites pages in use (copy on write), so it needs no log or recovery ([lmdb.h](https://github.com/LMDB/lmdb/blob/mdb.master/libraries/liblmdb/lmdb.h)).
- **SQLite** flushes at key points, since systems buffer and reorder writes ([atomic commit](https://www.sqlite.org/atomiccommit.html)). In WAL mode with `synchronous=NORMAL`, commits don't sync: no corruption, but power loss may undo recent ones ([WAL](https://www.sqlite.org/wal.html)).
- **Minecraft region files** hold chunks in 4 KiB sectors and rewrite them singly ([wiki](https://minecraft.wiki/w/Region_file_format), *second-hand*).
- **Rust on Windows:** `rename` replaces an existing file, using `MoveFileExW` with a fallback ([std docs](https://doc.rust-lang.org/std/fs/fn.rename.html), [source](https://github.com/rust-lang/rust/blob/master/library/std/src/sys/fs/windows.rs)). The source passes no write-through flag. [Microsoft's page](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw) promises no atomicity.
- **Atlas** uses `std::fs::write` then `rename` (`save.rs`, `regions/files.rs`); no `sync_all` anywhere. Dropping a file also ignores close errors ([File](https://doc.rust-lang.org/std/fs/struct.File.html)). So a killed process should leave old or new, but power loss may leave neither (inferred). `sync_all` before the rename, off the frame, costs a disk flush a file (not measured).

## What fits atlas

1. **One queue of our own** for builds, packing and saves, with slots near the 4 async threads. Builds already work this way with 6.
2. **Keep long work off the compute pool.** The sight pass is the one to time first.
3. **Tick:** set `max_delta` to a few ticks, so overload slows the game. If the simulation has many cells, cap cells a tick.
4. **Memory:** LRU with drawn and unsaved entries pinned, a low mark to evict to and a ceiling. Consider GreedyDual-Size only if rebuild cost per byte varies much. Write unsaved chunks ahead of need, as PostgreSQL does.
5. **Saves:** add `sync_all`.

## Not found or not opened

- Naughty Dog's fibre talk: the [slides](http://www.swedishcoding.com/wp-content/uploads/2015/03/parallelizing_the_naughty_dog_engine_using_fibers.pdf) downloaded but could not be read here. Nothing rests on them.
- Official LMDB site: did not open; the header was read instead.
- Minecraft's own code and Factorio's tick scheduler: not read.
- How long a save's flush, a sight pass or a queued system wait takes in atlas: not measured.
- Godot, Cesium, PostgreSQL, LMDB and Rust links follow main branches and may move.

[tp]: https://github.com/bevyengine/bevy/blob/v0.16.1/crates/bevy_tasks/src/task_pool.rs
[ae]: https://github.com/smol-rs/async-executor/blob/v1.13.3/src/lib.rs
