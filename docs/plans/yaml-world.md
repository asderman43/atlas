---
status: agreed
updated: 2026-12-27
---

# Plan: generation, textures and materials from YAML

The user, 2026-12-27: textures, materials and "most importantly" generation configurable with YAML files, "without human
input": the choices below are ours. Chunk size and LOD are a plan of their own, [yaml-chunks](yaml-chunks.md).

## Now

- Building on `feature/yaml-world`.

## What there was

- `materials.yaml` had a folder and units per material; all else about a material was in code.
- About 40 constants in `crates/world/src/generator.rs`, and more numbers inside `shape.rs`, `caves.rs`, `forest.rs`.

## Choices

1. **`assets/world/generation.yaml`, in git**, beside the textures: it is part of the game, not a player's setting. Another
   file for one run: `--generation FILE`. Read at the start; no change while playing.
2. **One table in `crates/world` (`generator/params.rs`)**: a row gives a value its place in `Params`, default, range and
   help. The file, its checks and the code all use it. The crate doesn't read YAML; the game does.
3. **The defaults are the old constants**, so the world is the same, bit for bit.
4. **A mistake never stops the game:** a warning with the line, and the default for that value.
5. **A world keeps its seed.** The file's seed is for a new world. Without this rule a changed seed would move the player's
   world aside at the next start.
6. **Other values change a world that exists too**, away from where one has been: saved chunks stay, with a step at their
   edge, as with any change of the generator.
7. **Far chunks on disk are kept per set of values:** a fingerprint of them is part of the key.
8. **Materials take a table each** (`texture`, `units`, `tint`, `brightness`, `height`, `facets`, `patches`). The short
   form `stone: marble, 64` stays: the texture maker writes it.
9. **Tint, brightness and height are worked into the texture when it is made**, so they cost nothing on a frame.

## Left out

- **New materials.** There are eight because a vertex has room for eight weights.
- **The start's own valley** (within 600 units), which the tests are built on.
- **What proofs rest on:** the bottom of the deep caves, the top of the world, the size of stalactites.
- **A copy of the values in each world's folder.** Then editing the file would do nothing to the world one is looking at.

## Checks

- `chunk_speed -- digest` before and after: the same. `chunk_speed -- time`: no slower than its own noise.
- A test with values far from the defaults: the quick way of filling gives what the plain way gives.
- A test that the shipped files are read without a warning and name every value.
- A picture before and after: no pixel differs.
