---
status: current
updated: 2026-12-25
---

# Keeping a chunk's mesh packed

## Answer

- Shrink the vertex from 24 to 8 bytes. It saves graphics memory too.
- Store it with meshoptimizer's codecs, on the CPU: 30 to 50 KB, 20 to 100 us to unpack (*estimated*).
- That beats meshing again (8 ms, *measured here*, without seams, packing or light).
- Do not decompress on the GPU. Nothing ready fits wgpu 24.

## The vertex

From `terrain_mesh` and `flying_edges.rs`:

| Bytes | Holds | Needed |
|---|---|---|
| 0-11 | position, 3 × f32 | base sample 18 bits, axis 2, place on edge 8 |
| 12-14 | normal (zero if flat) | 16 bits, octahedral |
| 15 | sky light, sign = flat | 8 bits |
| 16-23 | 8 material weights | 3 bits: the mesher writes one-hot |

That is 55 bits, so 8 bytes. With the samples at hand, none of it is needed: position follows from the edge's densities, normal from the gradient, material from the solid end, light from a flood fill, indices from solid bits and materials.

- An 8-bit place moves a vertex at most 1/510 cell. Both chunks round alike.
- **Seam patches are not all on lattice edges** (`transition.rs` clips polygons). They need another layout.
- Packed positions need our own depth and shadow shader. Whether Bevy 0.16 accepts a mesh without `POSITION` is not checked.

200 KB is about 5,600 vertices and 11,000 triangles: 133 KB vertices, 67 KB indices. At 8 bytes, 111 KB (*estimated*).

## Options

us a chunk of 200 KB are *estimated*.

| Option | As published | us | Crate, licence, note |
|---|---|---|---|
| meshopt codecs | vertex 2-4x over quantised data, index 1 B/triangle at best, 3-6 GB/s "modern desktop", machine not named [1] | 20-100 | `meshopt` 0.7.0, MIT/Apache [2], builds C++ 1.3, MIT [3] |
| + zstd | i7-8650U, 5.4 MB mesh: codec 1.42 MB, 1.9 ms; with zstd 0.65 MB, 3.7 ms (2019) [4] | 140 | C library |
| + LZ4 | alone 2.1x, 5,060 MB/s, i7-9700K, Silesia [5] | +10 | `lz4_flex` 1.0.0, MIT [6] |
| meshopt filters | lossy, 5-10 GB/s [1] | small | our quantising does this |
| Draco | same mesh: 0.70 MB, 169 ms [4] | 6,000 | `draco-core` 2.7.0, pure Rust, Apache-2.0, young [7]. Lossy, too slow |
| Edge + place byte only | 4 B a vertex | rebuild | normals, light need samples. Saves 22 KB: no |
| Bevy meshlets | quantised, octahedral, LZ4 [8]; Vulkan/Metal, no MSAA, 64-bit atomics, preprocessing [9] | - | no place for our weights, light |
| Mesh shader decoding | AMD: decompress and draw 15.5 M triangles, 0.59 ms, RX 7900 XTX [10] | - | none listed in wgpu 24 [11]; in wgpu 30 [12] |
| Meshlet codec, compute | 150+ GB/s, RTX 5070 [13] | - | Slang; meshlet topology, not vertices |
| DGF (AMD) | HLSL decoder [14] | - | made for future hardware |
| Mesh again | 8 ms (*measured here*) | 8,000+ | needs samples, face samples, light |
| Extract on GPU | 256³ in 27-38 ms, RTX 3080 [15] | 500, scaled by volume | compute works; needs our own draw path |

**An edit** rebuilds and repacks the whole mesh in every case.

## GPU decompression

- **GDeflate:** Deflate's ratio, HLSL decompressor [16], Apache-2.0 [17]. As a plain compute shader it needs porting to WGSL or SPIR-V passthrough. Not tried.
- **Vulkan:** `VK_EXT_memory_decompression` is ratified [18]. wgpu 24 does not list it [11]. `as_hal` exists [19], but the extension must be enabled when the device is made (*inferred*).
- **DirectStorage:** D3D12. The `direct-storage` 0.7.1 crate (MIT/Apache) wraps Microsoft's proprietary library [20]. Joining it to wgpu is unsafe work. A 1.4 preview adds GPU Zstd [21].
- **Gain:** none worth it. The CPU needs under 0.1 ms (*estimated*).

## Recommended

1. Two `u32` a vertex. First: x, y, z (6 bits each), axis 2, place 8, material 3, flat 1. Second: normal 2 bytes, light 1, spare 1.
2. Keep 16-bit indices. Order for the vertex cache, then meshopt's index and vertex codecs. Patches keep their layout, same codec.
3. Load: decode on a worker, make the `Mesh`, upload as now.

*Estimated:* 111 KB on the card (ground without patches); 30 to 50 KB stored; unpack 20 to 100 us; read 0.1 to 0.5 ms; pack 1 ms or less.

At most two others:
- **8 bytes + `lz4_flex`:** no C++; 60 to 80 KB, 25 us.
- **24 bytes + meshopt + zstd:** no shader work; 60 to 100 KB, 150 us.

In memory, a mesh kept on the card still wins: no work at all.

## When it stops paying

Storing pays if `returns × (make − load) > pack and write`. With 1 return in 5, load 0.3 ms and pack 1 ms (*estimated*), making must take over **5 ms**; with 0.3 ms to pack, about 2 ms. "Make" is the whole build (64 ms) if samples are gone, else meshing, seams, light and packing.

## The benchmark that would decide

Release, on the i5-9400F, real meshes (plain, mountain, cave; levels 0 and 3). Per pipeline: bytes, pack, unpack, `Mesh` build. Cold reads of 500 files from SATA and NVMe. Meshing, seams, light and pack on the same chunks. For the 8-byte shader: same screenshot, frame time, graphics memory.

## Not found

- Codec figures for terrain or 8-byte vertices; the machine behind the README's GB/s; measured LZ4 after meshopt.
- A compute decoder for the vertex codec.
- DGF bytes per triangle and SDK licence name (its PDF would not render). NVIDIA cluster formats: not opened.
- The last part of wgpu 24's feature page.
- Real atlas vertex counts, the graphics card.

## Sources

1. [meshoptimizer README](https://github.com/zeux/meshoptimizer)
2. [`meshopt` Cargo.toml](https://raw.githubusercontent.com/gwihlidal/meshopt-rs/master/Cargo.toml), [crates.io](https://crates.io/api/v1/crates/meshopt)
3. [bundled header](https://docs.rs/crate/meshopt/0.7.0/source/vendor/src/meshoptimizer.h); [1.2 notes](https://github.com/zeux/meshoptimizer/releases/tag/v1.2): vertex decoding since 20-45% faster
4. [Kapoulkine, codec/zstd/Draco table](https://gist.github.com/zeux/b48678a44944187c16f55ad6cca45e78)
5. [LZ4 README](https://raw.githubusercontent.com/lz4/lz4/dev/README.md)
6. [`lz4_flex`](https://crates.io/api/v1/crates/lz4_flex)
7. [`draco-core`](https://docs.rs/crate/draco-core/latest)
8. [Bevy 0.16 meshlet asset](https://raw.githubusercontent.com/bevyengine/bevy/v0.16.0/crates/bevy_pbr/src/meshlet/asset.rs)
9. [`MeshletPlugin`](https://docs.rs/bevy/0.16.0/bevy/pbr/experimental/meshlet/struct.MeshletPlugin.html)
10. [Kuth et al. 2024, abstract](https://arxiv.org/abs/2404.06359)
11. [wgpu 24 `Features`](https://docs.rs/wgpu/24.0.0/wgpu/struct.Features.html)
12. [wgpu changelog](https://raw.githubusercontent.com/gfx-rs/wgpu/trunk/CHANGELOG.md)
13. [meshoptimizer 1.1 notes](https://github.com/zeux/meshoptimizer/releases/tag/v1.1)
14. [DGF SDK](https://gpuopen.com/dgf/)
15. [Usher 2024, WebGPU marching cubes](https://www.willusher.io/graphics/2024/04/22/webgpu-marching-cubes/)
16. [GDeflate README](https://raw.githubusercontent.com/microsoft/DirectStorage/main/GDeflate/README.md)
17. [GDeflate release post](https://devblogs.microsoft.com/directx/directstorage-gdeflate-reference-implementation-now-available/)
18. [`VK_EXT_memory_decompression`](https://docs.vulkan.org/refpages/latest/refpages/source/VK_EXT_memory_decompression.html)
19. [wgpu 24 `Device`](https://docs.rs/wgpu/24.0.0/wgpu/struct.Device.html)
20. [`direct-storage`](https://docs.rs/crate/direct-storage/latest)
21. [DirectStorage 1.4 preview](https://devblogs.microsoft.com/directx/?p=13133)
