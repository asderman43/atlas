---
status: current
updated: 2026-12-25
---

# Packing chunk samples without loss

Adds to [chunk-memory](../chunk-memory.md). Nothing was run. "rep." is reported, "est." estimated.

## Answer

- Split density from material. Keep a uniform 12^3 plane as one value. LZ4 the rest (`lz4_flex`).
- Unpack: **50 to 150 us** a chunk. Size: **15 to 45 KB** (both est.). Today's zlib: about 1.3 ms to unpack, up to 14 ms to pack (est. from [1]).
- zstd would likely be smaller and about 3 times slower to unpack. Only real chunks can settle ratio.
- GPU codecs do not fit.

## Options

"us" is for one thread on 512 KiB raw, converted from the rates (all est.). Our data compresses far better than the test data, so real times should be lower.

| Option | Published pack / unpack (rep.) | us pack / unpack | Rust crate, licence | Part read; edit |
|---|---|---|---|---|
| LZ4 | 780 / 5,060 MB/s, ratio 2.1, i7-9700K, Silesia [1] | 670 / 105 | `lz4_flex` 1.0.0 (2026-12-25 [2]), safe Rust, MIT, dictionaries [3][4] | per block; repack block |
| zstd -1 | 510 / 1,550, ratio 2.9, same machine and data [5] | 1,030 / 340 | `zstd` 0.14.6 (2026-12), C, BSD [6]. `ruzstd` 0.9.1, Rust, MIT, decodes 1.4 to 3.5x slower [7] | per block; repack |
| zstd + trained dictionary | for ~1 KB records; figures only as charts [5] | not found | as above | each brick alone |
| zlib -6 (today) | 36 / 413 [1] | 14,600 / 1,270 | `flate2` | no; all |
| Huffman only (Huff0) | 600 / 1,350 at best, i7-5600U, 32 KB blocks [8] | 870 / 390 | inside zstd | per block |
| rANS, SSE4.1 | decode 520 to 550 MB/s, i7-2600K [9] | - / 960 | public domain C | per block |
| Bit shuffle + LZ4 | 749 / 1,181 MiB/s, i7-3770, int pairs [10] | 670 / 420 | own code, or Blosc2 | per block |
| Blosc2 | range reads (`getitem`) [11]; no speed opened | not found | `blosc2` 0.2.4, C [12]; library BSD [13] | yes; repack |
| Palette + packed bits | BitPacker8x 7 / 6.5 G ints/s, i5-8250U [14] | 40 / 40 | `bitpacking` 0.9.3, MIT [15], **u32 only** [16] | yes; may repack |
| FastLanes packing | no figures in the Rust repo [17] | not found | `fastlanes` 0.8.3, Apache-2.0 [18]; u8, u16, single-value read in blocks of 1,024 [19] | yes; repack block |
| Pcodec | unpack 1.4 to 5.5 GiB/s, Xeon 8488C, table columns [20] | - / 90 to 350 | `pco` 1.1.0 [21], Apache-2.0, u8 and u16 [22] | no; wants over 1k numbers a page [22] |
| zfp reversible | lossless; 8 and 16 bit are first widened to 32 [23] | not found | C | 4^3 blocks |
| SZ3 | README offers error-bounded (lossy) modes only [24] | - | C++ | - |
| Runs up a column | Roblox: 0.07 B per non-empty voxel [25] | under 500 | own | by column |

**GPU.** DietGPU is CUDA, MIT, archived June 2026, and suggests batches of 512 KiB or more [26]. nvCOMP is NVIDIA's GPU library [27]. Neither page mentions Vulkan or wgpu. We need samples on the CPU anyway.

**rANS and FSE** alone are slower than LZ4 and find no runs. Use them only through zstd.

## What fits our data

- **Most densities are 0 or 255** (80 to 94%, est. [chunk-memory](../chunk-memory.md)). Any LZ codec takes these almost free. The band samples decide the size.
- **The band is noisy to LZ4.** A ramp of slope 64 rarely repeats exactly. Predicting from a neighbour (delta, or 3D Lorenzo) leaves small numbers. An entropy coder (zstd) gains from that; LZ4 may not. Undoing it is a few adds a sample: 50 to 200 us (est.).
- **Material** is uniform or a few values in most bricks. A palette of 4 takes 432 B instead of 1,728, and the dithered band compresses no better than its random bits. Palettes help *open* bricks; packed, LZ4 covers most of it (est.).
- **Buffers are X-major** (`crates/voxel/src/buffer.rs`), so column runs are not contiguous. LZ4 still matches the previous row.
- **Band only, with a mask,** is what OpenVDB does: it drops inactive values, then uses zlib or Blosc [28]. Here: 2 bits a sample (air, rock, band) plus the band bytes. AVX2 has no byte expand, so unpacking needs a table shuffle (est.).
- **`Words` as predictor.** It is exact for solid (density > 127). "Solid means 255, else 0" zeroes every clamped sample. But LZ4 already gets those nearly free, `Words` covers 64^3 while the store holds 60^3, and the codec would depend on a second structure. It could replace half the band mask. Low priority.
- **Difference from the generator** needs generating again: 56 ms with trees at level 0 (*measured here*, [chunk-memory](../chunk-memory.md)). Useless in memory. On disk it shrinks saves, but a changed generator would break them. Not advised.
- **Trees and DAGs:** nothing new.

## Recommended

1. Per chunk, 125 bricks of 12^3, each with a density plane and a material plane.
2. A uniform plane is one byte.
3. Each other plane is its own LZ4 block, behind a small offset table.
4. Disk gets the same blocks.

| | Estimate |
|---|---|
| Packed chunk, with a surface | 15 to 45 KB |
| Pack | 0.2 to 0.6 ms |
| Unpack into a linear buffer | 50 to 150 us (LZ4 on 50 to 200 KB of mixed planes, then fills and row copies) |
| Edit | one or two planes repacked, under 10 us |

A build can unpack only its neighbours' border bricks. Separate small blocks cost some ratio; how much is unknown.

**Also try:**

- **A, smaller:** y-delta or Lorenzo on density, then zstd -1 over the whole chunk. Likely 30 to 50% smaller, 0.5 to 1 ms to unpack (est.). Best candidate for disk.
- **B, small and separate:** recommended layout with zstd -1 and a trained dictionary. A save must then keep its dictionary for ever.

## The benchmark that decides

One thread, release, on the i5-9400F. About 100 real chunks: plain, deep, mountain, cave, dug.

Cross: {whole chunk, per plane} x {raw, y-delta, Lorenzo} x {`lz4_flex`, zstd -1, zstd -1 with dictionary}. Add today's zlib, band only, and the `Words` predictor. Train the dictionary on other chunks.

Print median and worst bytes, pack us, and unpack us **into the mesher's buffer**.

Choose the smallest that unpacks under 0.5 ms. Keep per-plane blocks if they are at most 20% bigger.

## Not found, or not opened

- No published figures for clamped 8-bit distance chunks.
- FastLanes paper: the PDF text would not extract [29].
- Pcodec compression speed, and any u8 or u16 speed.
- htscodecs speeds; the CRAM 3.1 paper was behind a browser check.
- nvCOMP's requirements and licence.
- zstd dictionary numbers; zfp and Blosc2 speeds on bytes.

## Sources

1. https://github.com/lz4/lz4
2. https://docs.rs/crate/lz4_flex/latest
3. https://github.com/PSeitz/lz4_flex
4. https://docs.rs/lz4_flex/latest/lz4_flex/block/index.html
5. https://github.com/facebook/zstd
6. https://docs.rs/crate/zstd/latest
7. https://docs.rs/crate/ruzstd/latest
8. https://github.com/Cyan4973/FiniteStateEntropy
9. https://github.com/rygorous/ryg_rans
10. https://ar5iv.labs.arxiv.org/html/1503.00638
11. https://www.blosc.org/c-blosc2/reference/context.html
12. https://docs.rs/crate/blosc2/latest
13. https://github.com/Blosc/c-blosc2
14. https://docs.rs/crate/bitpacking/latest
15. https://github.com/quickwit-oss/bitpacking
16. https://docs.rs/bitpacking/latest/bitpacking/trait.BitPacker.html
17. https://github.com/spiraldb/fastlanes
18. https://docs.rs/crate/fastlanes/latest
19. https://docs.rs/fastlanes/0.7.2/fastlanes/trait.BitPacking.html
20. https://arxiv.org/html/2502.06112
21. https://docs.rs/crate/pco/latest
22. https://github.com/pcodec/pcodec
23. https://zfp.readthedocs.io/en/latest/faq.html
24. https://github.com/szcompressor/SZ3
25. https://zeux.io/2017/03/27/voxel-terrain-storage/ (as read for chunk-memory; not reopened)
26. https://github.com/facebookresearch/dietgpu
27. https://github.com/NVIDIA/nvcomp
28. https://github.com/AcademySoftwareFoundation/openvdb/blob/master/openvdb/openvdb/io/Compression.h
29. https://www.vldb.org/pvldb/vol16/p2132-afroozeh.pdf
