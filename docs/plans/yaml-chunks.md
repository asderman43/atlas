---
status: agreed
updated: 2026-12-27
---

# Plan: chunk size, voxel size and LOD levels from YAML

The user, 2026-12-27: "do chunk size, voxel resolution, number of LOD levels all configurable, however a big question is that
would these in anyway affect performance if constant or yaml file".

## Now

- Built on `feature/yaml-world`: `assets/world/chunks.yaml`. Not pushed, no PR yet; not measured: speed at each size.

## The answer

**Yes, for the chunk size; so the file is read when the game is compiled.** It becomes constants (`crates/voxel/build.rs`,
`src/size.rs`): no cost while playing. After an edit, `cargo run` builds again by itself, about a minute for the workspace's crates.

Measured, a size known at compile time against one read at run time:

| Part | Runtime takes |
|---|---|
| rows of bits (masks) | 1.37 to 1.44 times as long |
| slopes | 1.8 to 2.0 times |
| cut cells | 1.1 times |

The number of levels alone would cost almost nothing at run time; it is in the same file because the array sizes, the far plane
and the smallest count that will do hang on the other two.

The generator's values (`generation.yaml`) are read at the start, and that is nearly free: samples take 2.3 % longer than with
constants in the code, a whole chunk 1.6 % (best of 5 runs each, alternating, `chunk_speed -- time`).

## The settings

| Name | Takes | Default |
|---|---|---|
| `chunk_size` | 32, 64: rows that fill whole registers | 64 |
| `voxel_size` | 0.25, 0.5, 1, 2: powers of two, so places on the lattice are exact | 1 |
| `levels` | 4 to 8; too few for the other two is an error when building | 7 |

- **The defaults give the same world and meshes, bit for bit** (the digest of `chunk_speed`).
- **The land is the same at every voxel size:** the generator works in world units, and its surface lies at the same height.
- What is bound to a distance (shadows, cards, far chunks, grass) keeps it: `level_as_wide`.
- **A saved world opens only with its own sizes.** The slot is held, neither loaded nor saved over.

## What each does to the picture

The same view (`--view "60,100,85,22,48,30"`), release build; 1 unit = 1 m. Same world, finer or coarser.

| Sizes (chunk, voxel, levels) | Terrain triangles in view | Terrain parts drawn |
|---|---|---|
| 64, 1, 7 (default) | 321 k | 754 |
| 64, 1, 5 | 307 k | 1205 |
| 64, 0.25, 8 | 954 k | 1088 |
| 64, 0.5, 8 | 528 k | 1013 |
| 64, 2, 6 | 180 k | 682 |
| 32, 1, 8 | 99 k | 1009 |

- **A chunk's level goes by its distance in chunk widths** (`lod::SPLIT`). So chunks of 32 are not "the same, in smaller pieces":
  detail falls off at half the distance. For the same detail raise `SPLIT` as well, which takes several times the chunks (not measured).
- **Small voxels are fine only near by**, for the same reason.
- Fewer levels leave the far land in finer chunks: more to draw, nothing gained.
- Chunks of small voxels have more slivers that the culling's lines can miss (`docs/memory/culling.md`): seen once in the
  tests, at 32 and 0.5, four columns of samples 75 units off.

## Left out

- Split distance, builds at once, shadow levels as settings: nobody asked, and they are one constant each.
- Reading a world saved with other sizes: its regions would have to be sampled anew.
- 128: a row is one 64-bit word.
