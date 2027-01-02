---
status: current
updated: 2027-01-02
code: [crates/perf, scripts/perf.py, crates/world/src/lanes.rs, examples]
---

# Making it faster and smaller

For whoever writes, reviews or optimizes hot code. Tools: [perf-tooling](perf-tooling.md),
[commands](commands.md). What was tried before: `docs/research/`, above all
[mesh-speed](../research/mesh-speed.md), [culling-speed](../research/culling-speed.md),
[chunk-speed](../research/chunk-speed.md) and [chunk-memory](../research/chunk-memory.md). Read the one
for your area first: dropped ideas are in there too.

## What counts as hot

Code that runs for every sample, vertex, chunk or frame. Elsewhere plain code wins, and a
faster way is a finding against it, not for it.

## The order that pays

Going by the notes above, most gain came from the top of this list.

1. **Don't do it.** Light where it is even, a list built to be welded again, a chunk nobody sees.
2. **Do it once.** Cache per footprint or per chunk; say what makes the cache stale.
3. **Do it elsewhere.** A task, the card, the disk.
4. **Touch less memory.** Bits for samples, bytes for floats, fields read together stored together.
   Know the size of the working set and which cache it fits. The Windows machine: i5-9400F, six
   cores, AVX2, 32 KB L1 and 256 KB L2 a core, 9 MB L3 for all; GTX 1060. A level-0 buffer is 34³ samples.
5. **Go through it in order.** Rows, not single fetches. Random reads are for hash tables that
   were needed.
6. **Eight at a time.** `Lanes` and `on_lanes!` in `crates/world/src/lanes.rs`, or `std::arch` as in
   `crates/mesh/src/chunk`. Always with the plain twin and a test that both give the same. No
   closures inside: they are not compiled for AVX2.
7. **No branches nobody can guess** in the inner loop; find how many there are first, then loop.
8. **On more cores.** Last, as it takes cores from other chunks. Share out chunks, not pieces
   of one. Whole chunks are independent; that is the good kind of parallel. Nothing shared is written.

On the card: fewer numbers from vertex to pixel, fewer samples a pixel, less drawn over again.

## Measuring

- **Release only.** Same machine, old and new in turn, several runs, the median and the spread.
  Never compare with a number from another machine.
- **First the whole, by parts.** Time the phases and add them up; if they don't make the whole,
  something isn't counted. Then work on the largest.
- **The same output, proved:** a digest before and after (`chunk_speed -- digest`, `mesh_speed`), or
  `image_diff` for pictures. If the output may change, the user is shown what changes.
- **Memory has five numbers:** the process's peak, what stands still, allocations a frame, video
  memory, bytes on disk. Say which one you mean. `--features perf` counts allocations.
- **With what:** chunks by `chunk_speed`, `mesh_speed`, `isosurface_bench`; a flight by `--record` and
  `scripts/record_report.py`; the card by `--gpu-times`; a dig by
  `--press "E@8-12" --record DIR`. For a stutter compare the worst frames, not the median. `scripts/perf.py` does it all with statistics, but only
  on Linux: it needs `systemd-run` and X11.
- **Runs go in a cage** where the system has one (`docs/memory/lod-streaming.md`, "Memory"), and one
  game at a time.

## "A hundred times faster", and proving the ceiling

The aim is 100×, to force another way of thinking rather than a tidier loop. Most work ends
below it: meshing was asked for 100 and reached 11 to 15 for a chunk, 4 to 5 with its seams. Then the note must say why, in these four parts, each marked as what it is:

1. **Measured floor.** The least any way must do with this input and output: read each input byte
   once, write each output byte once. Time only that (`mesh_speed -- floor` is the example).
2. **Share of the whole.** If the part is a fraction *p* of the time, the whole can't get more than
   1 / (1 − *p*) times faster. Past that, work on something else.
3. **What is left, by part,** with cycles an item and what the processor or card needs for it:
   memory bandwidth, divisions, latency, cores.
4. **What would break the ceiling:** other output, another format, another question. Give each its
   price. This is often the real answer.

Say *proven* only for a floor that holds for every method. "I found nothing better" is
*estimated*. For memory the same: the fewest bits that can hold the information, measured by
what a strong compressor leaves of it, against what we use.

**Stop** at the goal agreed, at three methods in a row that bring nothing, or when the part no longer
matters for the whole.
