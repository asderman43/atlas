---
status: current
updated: 2026-12-25
---

# Packing chunks and meshes, fast

**Question.** What are the fastest ways to pack and unpack a chunk's samples, and its mesh, for disk and memory? Adds to
[chunk-memory](chunk-memory.md). All options, with every source: [samples](chunk-compression-notes/samples.md),
[meshes](chunk-compression-notes/meshes.md).

Nothing was run. *Reported* figures are for other data on other machines, all sizes and times for atlas are *estimated*. No
published figures were found for data like ours (8-bit distances, cut off near the surface).

**Decided since** (2026-12-25, `docs/plans/chunk-records.md`): only changed chunks and metadata go to disk, no meshes. What this
note says of meshes on disk is for a fallback; the smaller vertex still saves graphics memory.

## Answer

- **Samples:** LZ4 for each brick, density and material apart. 15 to 45 KB instead of 512, some 0.1 ms to unpack. Today's
  zlib takes about 1.3 ms, and up to 14 to pack.
- **Meshes:** make the vertex smaller first, then meshoptimizer's codecs. 30 to 50 KB instead of about 200, under 0.1 ms to unpack.
- **Unpacking is no longer the question.** Both are far below the 8 ms of meshing (*measured here*) and the 56 ms of
  making samples and trees (*measured here*). What decides is how often a chunk comes back, and how small it gets.
- **The graphics card doesn't help.** Its codecs need CUDA or DirectX, or aren't in wgpu 24, and we need the samples on the processor.

## Samples

| | Published, one thread | A chunk, 512 KiB raw: pack / unpack | In Rust | Read a part; an edit |
|---|---|---|---|---|
| **LZ4** | 780 / 5,060 MB/s, ratio 2.1, i7-9700K, mixed files [1] | 0.7 / 0.1 ms | `lz4_flex` 1.0, no unsafe code, MIT; as fast as the C one in its own test, 5,045 against 5,003 MiB/s, Zen 5 [2] | a brick; pack it again |
| zstd, level 1 | 512 / 1,570, ratio 2.9, same test [1] | 1.0 / 0.35 | `zstd` 0.14, wraps C, BSD | a brick, better with a trained dictionary |
| zlib, today | 36 / 413 [1] | 14 / 1.3 | `flate2` | no; all of it |
| Shuffled bits, then LZ4 | 749 / 1,181 MiB/s, i7-3770, whole numbers [3] | 0.7 / 0.4 | our own code | a brick |
| Packed bits, palettes | 7 / 6.5 billion numbers a second, i5-8250U [4] | under 0.1 each | `bitpacking` 0.9, 32-bit numbers only, MIT | one sample |
| Pcodec | - / 1.4 to 5.5 GiB/s, Xeon, table columns [5] | - / 0.1 to 0.35 | `pco` 1.1, Apache-2.0 | no: wants 1,000 numbers or more |
| zfp, SZ3 | made for lossy fields; zfp's lossless mode widens to 32 bits first | - | C, C++ | no |

**Why LZ4 fits.** Some 80 to 94% of densities are 0 or 255, and most materials run on: any such codec takes those almost free.
What is left is the band near the surface, and it hardly repeats. There a **guess from the neighbour below** leaves small
numbers, which zstd can use and LZ4 mostly can't. Hence zstd is the one to beat LZ4 *in size*, not in speed.

**Left out, and why.** *Only the band, with a mask:* LZ4 already gets nearly all of that. *Guessing from `Words`:* the same, and it ties
two structures together. *Only the difference from the generator:* small, but unpacking means generating, 56 ms, and a changed
generator would spoil a save. *Trees and shared blocks:* nothing new. *Palettes* are for open bricks, where a single sample is read.

**Recommended, one form for memory and disk:** 125 bricks of 12³; in each the density, the material, and in changed bricks the
changed bits. A part that is all alike is one byte; every other part is its own LZ4 block, found by a small table.
Pack 0.2 to 0.6 ms, unpack 0.05 to 0.15, an edit packs one or two parts again, 0.01 ms. A build that only needs a neighbour's border
unpacks only those bricks.

**To try beside it:** (a) the guess from below, then zstd level 1 over the whole chunk: perhaps a third to a half smaller, 0.5 to 1 ms
to unpack, for disk only; (b) zstd with a trained dictionary for each brick. Its dictionary would have to be kept for ever.

## Meshes

**A smaller vertex comes first.** It has 24 bytes now; what they say fits in 8: which edge of the grid (20 bits), where on it (8),
the normal (16), light (8), one of 8 materials (3) and flat or not (1). The mesher writes a single material a vertex (checked). That also saves
the graphics card's memory: ground from some 130 to 75 MB. The place moves by at most 1/510 of a cell, alike in both chunks
that share an edge. **Not free:** it needs our own shaders for depth and shadows too, and seam patches, whose corners don't all lie on
edges, keep the old form.

| | Published | A chunk of 200 KB: unpack | In Rust |
|---|---|---|---|
| **meshoptimizer** | 3 to 6 GB/s, machine not named; vertices 2 to 4 times smaller, 1 to 1.2 bytes a triangle [6] | 0.02 to 0.1 ms | `meshopt` 0.7, builds C++, MIT or Apache |
| the same, then zstd | 5.4 MB mesh: 1.42 MB in 1.9 ms, with zstd 0.65 MB in 3.7, i7-8650U, 2019 [7] | 0.15 | and C |
| Draco | the same mesh: 0.70 MB in 169 ms [7] | 6 | `draco-core`; lossy |
| GDeflate, DirectStorage | DirectX 12; the Vulkan extension isn't listed in wgpu 24 [8] | - | unsafe work beside wgpu |
| Bevy 0.16's meshlets | slow to make, no room for our weights and light | - | built in |
| **Mesh again** | - | **8 ms** and more (*measured here*), without seams and light | what we have |

**Recommended:** the 8-byte vertex; order the triangles for the card's cache; meshoptimizer's two codecs; unpack on a worker, upload as
now. An edit makes the whole mesh again. **To try beside it:** (a) the 8-byte vertex with LZ4 alone, 60 to 80 KB, no C++;
(b) today's 24 bytes with meshoptimizer and zstd, 60 to 100 KB, no new shaders. (b) is the quickest to have.

## Where it doesn't pay

Say 1 chunk in 5 comes back (*estimated*). Then a copy pays only if making it again takes 5 times what writing and reading cost.

- **Samples of land only looked at:** not once samples and trees take under about 5 ms. The mesh would still have to be made.
- **Meshes:** not once a whole build takes under 2 to 5 ms. Meshing alone takes longer today, so a faster generator doesn't rule them out.
- **A mesh in memory, packed:** no. If there is room, keep it on the card, where it needs no work at all.
- **Changed chunks** always pay: nothing can make them again.

## The benchmark that decides

A part of `isosurface_bench`, one thread, some 100 real chunks (plain, deep, mountain, cave, dug), levels 0 and 3, about a minute:

1. Samples: {whole chunk, each part} x {as is, guess from below} x {LZ4, zstd 1}, zstd with a dictionary trained on other
   chunks, and today's zlib. Print bytes (middle, worst), pack, and unpack **into the mesher's buffer**.
   *Choose* the smallest under 0.5 ms; keep the parts apart if that costs at most 20% more bytes.
2. Meshes: {24, 8 bytes} x {meshoptimizer, the same and zstd, LZ4}: bytes, pack, unpack until the `Mesh` is there, against meshing
   again with seams and light. The 8-byte form needs no shader for this.
3. Cold reads of 500 chunks from each of the two disks, one by one and by region.

## Sources

Opened and checked for this note: 1 [LZ4](https://github.com/lz4/lz4), 2 [lz4_flex](https://github.com/PSeitz/lz4_flex),
6 [meshoptimizer](https://github.com/zeux/meshoptimizer), 7 [its author's table](https://gist.github.com/zeux/b48678a44944187c16f55ad6cca45e78),
8 [wgpu 24 `Features`](https://docs.rs/wgpu/24.0.0/wgpu/struct.Features.html). Read by the agents only:
3 [bitshuffle](https://ar5iv.labs.arxiv.org/html/1503.00638), 4 [bitpacking](https://docs.rs/crate/bitpacking/latest),
5 [Pcodec](https://arxiv.org/html/2502.06112); the rest is in the two notes, with what could not be opened.
