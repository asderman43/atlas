---
status: current
updated: 2026-12-25
---

# What to keep of a chunk, so it needn't be generated again

## Question

What can atlas keep in memory so a chunk that comes back is not generated again? Is
unpacking really faster than generating? Could one format serve meshing, culling and
saves? Nothing was run for this note.

## Answer

- **Unpacking is far faster.** Any codec below should unpack a 512 KiB buffer in under
  2 ms (*estimated* from reported speeds), against 56 ms of samples and trees at level 0
  ([1], *measured here*). The split between the two is not measured.
- **Few chunks come back on a straight flight:** at most about 1 build in 5 (*estimated*).
  Ground never seen gets nothing from any cache.
- **Keep the mesh before the samples.** A kept GPU mesh saves the whole 64 ms and needs no
  unpacking.
- **No one format serves all three.** One codec can serve a sample cache and saves.

## Does a chunk come back?

Selection is by distance alone (`SPLIT` 1, `MERGE` 1.25, `crates/world/src/lod.rs`).

- **Level 0, straight on:** never. It is new ahead and gone behind.
- **Levels 1 and up:** yes. A parent is split ahead of you and wanted again behind, when its
  children merge. A split brings about 4 new children with surface and, later, 1 parent
  again, hence 1 in 5. Fewer in fact, as only what lines get to is built. The gap is about
  7 s at level 1 and 40 s at level 3 at 40 units a second (all *estimated*).
- **Such rebuilds cause no hole** (the children stay until the parent is in) and rank below
  what is before the camera (`Sight::rank`). Removing them may do little for pop-in.
- **Hidden and seen again** (behind a hill, up and down, turning back): the mesh is dropped
  and built afresh (`stream_terrain`), with a gap until it lands. How often: unknown.

## The options

A buffer is 64³ = 262,144 samples of `u16` (density low byte, material high byte): 512 KiB
raw. The density is **clamped**: 0 or 255 beyond 2 samples from the surface
(`crates/voxel/src/lib.rs`, `RAMP` 64). So about 80 to 94% of a surface chunk's densities
are one of two values (*estimated* from a band 4 samples thick). Coarse levels too, since
the distance is divided by the step.

All sizes are *estimated* per 64³ chunk. Times come from reported speeds on other data:
LZ4 780 MB/s in, 5,060 out; zstd -1 512 and 1,570; zlib -6 36 and 413 (i7-9700K, one
thread, Silesia corpus) [2]. Times without a source are guesses.

| Option | Bytes a chunk | Pack / unpack | Read packed? | An edit costs | Note |
|---|---|---|---|---|---|
| Raw buffers, last N (LRU) | 512 KB | copy, under 0.1 ms | yes | a write | 256 MB holds 500 |
| Byte planes + LZ4 | 20 to 60 KB | under 1 ms / 0.1 ms | no | repack | 256 MB holds some 6,000 |
| Byte planes + zstd -1 | 15 to 40 KB | 1 / 0.35 ms | no | repack | new C dependency |
| Byte planes + zlib (as saves) | 15 to 40 KB | up to 14 / 1.3 ms | no | repack | our backend is `miniz_oxide` [3], not the C zlib timed |
| Runs up each column | 50 to 150 KB | under 1 ms each | by column | redo a column | caves add runs |
| 8³ bricks, uniform ones a value | 64 to 200 KB | under 1 ms each | yes | redo a brick | about 1 KB a mixed brick |
| Palette, packed bits | 40 to 150 KB | about 1 ms | yes | may repack a brick | density has up to 256 values: little gain where it matters |
| Sparse 64-tree | as bricks | about 1 ms | yes | node allocator [4] | published: 0.19 to 0.62 B a voxel, ids or bare occupancy [4] |
| DAG, shared blocks | not estimated | build in ms | yes | copy on write | binary geometry only [5] |
| Coarser or delta density | 10 to 30% under LZ4's | adds a pass | no | repack | coarser is lossy: vertices move, seams can open |
| Keep the GPU mesh | 100 to 300 KB | none / none | drawn | drop it | saves mesh and patches too |
| Mesh in RAM, `meshoptimizer` | mesh ÷ 2 to 4 | decode 3 to 6 GB/s [6] | no | rebuild | needs a CPU copy and a new upload |
| Meshlets (Bevy 0.16) | - | "very slow" to convert [7] | - | - | not for run time |

**What carries over.** The closest published case is Roblox's smooth terrain (material and
8-bit occupancy, 2 bytes a voxel) [8]: runs give 0.07 B per non-empty voxel on disk, runs and
LZ4 0.05 (*reported*). Our ramp is wider, so expect more. The DAG and 64-tree figures are for
binary or block data and **do not** carry over: mixed bricks of densities rarely repeat.
`godot_voxel` keeps a uniform channel as one value [9] and wraps blocks in LZ4 [10].

**Materials** mostly run well up a column. Deep stone's dithered band won't.

**Trees** are a short list per node (`Vec<Tree>`, *estimated* a few KB). Keeping it costs
almost nothing, with or without samples.

## One format for meshing, culling and saves?

- **Culling** keeps one bit a sample for every chunk, about 2.7 KB
  (`crates/visibility/src/words.rs`). It is derived from samples in 80 to 110 us
  ([11], *measured here*). It cannot give samples back, having no density or material.
- **Saves** hold 60³ owned samples and an edit mask (`regions/codec.rs`). A cache needs the
  64³: from 60³ the apron must come from neighbours or the generator.

So: share the codec (two byte planes and a compressor), not the container. A faster codec
for saves is a `VERSION` bump.

**Staleness.** The generator is pure, so only edits and felled trees can spoil an entry.
Drop entries whose samples an edit reaches (`TerrainLod::edited`), and all on a load.

## What fits atlas

Keeping meshes of nodes that left, within a byte cap, fits: it covers parents seen again
and chunks hidden for a moment. Keeping every split parent costs at most about a third more
mesh, some 40 MB on 130 MB of ground ([11]; *estimated*). A raw LRU is simplest but holds a
twelfth as much as LZ4, too little for 40 s gaps (*estimated*).

## Measure first

1. **Samples against trees.** `cargo run --release --example isosurface_bench` times
   `node generate` alone and, under `foliage`, `place` alone.
2. **Returns.** Log each build start (`record::event`): key, and whether new, seen before
   and merged, seen before and hidden, or stale. Fly straight, then a hilly loop. Run the log
   through a pretend LRU of several sizes. Small code change.
3. **Real sizes.** In the bench, compress real buffers (plain, deep, mountain) and print
   size, pack time, unpack time, and the share of 0 and 255.

## To try

1. **Keep the meshes of nodes that left.** Gain: up to 20% of straight-flight builds
   (*estimated*), more among hills (unknown). Could break: stale after an edit or felling,
   seam patches, culling's bookkeeping (`node_gone`, `node_built`), video memory. Cheapest
   proof: measurement 2; no mesh need be kept.
2. **Keep tree lists.** Gain: the tree share, on returns only. Could break: felled trees.
   Cheapest proof: measurement 1.
3. **LZ4 sample cache**, only if returns outrun the mesh cap and samples dominate. Gain:
   nearly all of generation on a hit; mesh, patches' coarse faces and light are still made.
   Could break: memory, stale edits, a new crate (`lz4_flex`, safe Rust [12]). Cheapest
   proof: measurement 3.

## Not found

No published figures for smooth density chunks, and no measured size of an atlas chunk. The
HashDAG paper would not open. The graphics card's free memory is unknown.

## Sources

1. `object-visibility.md` on the unmerged branch
   `experiment/object-visibility` (L0: 64,277 us with mesh, 56,428 without).
2. [LZ4 README, benchmarks](https://github.com/lz4/lz4)
3. [flate2 README](https://github.com/rust-lang/flate2-rs)
4. [A guide to fast voxel ray tracing using sparse 64-trees](https://dubiousconst282.github.io/2024/10/03/voxel-ray-tracing/)
5. [Kämpe et al. 2013, sparse voxel DAGs](https://www.cse.chalmers.se/~uffe/HighResolutionSparseVoxelDAGs.pdf)
6. [meshoptimizer README](https://github.com/zeux/meshoptimizer)
7. [Bevy 0.16 `MeshletMesh`](https://docs.rs/bevy/0.16.0/bevy/pbr/experimental/meshlet/struct.MeshletMesh.html)
8. [Kapoulkine 2017, voxel terrain storage](https://zeux.io/2017/03/27/voxel-terrain-storage/)
9. [godot_voxel block format](https://voxel-tools.readthedocs.io/en/latest/specs/block_format_v4/)
10. [godot_voxel compressed container](https://voxel-tools.readthedocs.io/en/latest/specs/compressed_container/)
11. `docs/research/culling-metadata.md`
12. [lz4_flex README](https://github.com/PSeitz/lz4_flex)
