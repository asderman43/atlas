---
status: agreed
updated: 2026-12-27
---

# Plan: generation, textures and materials from YAML

The user, 2026-12-27: textures, materials and "most importantly" generation configurable with YAML files, "without human
input": the choices below are ours. Chunk size and LOD are a plan of their own, [yaml-chunks](yaml-chunks.md).

## Now

- Built on `feature/yaml-world`, reviewed by an agent, its findings fixed. Not pushed, no PR yet.
- [yaml-chunks](yaml-chunks.md) is built on the same branch.
- [world-lab](world-lab.md) is merged in: the tool that shows a change of these files at once, and noise layers.
- Next: the PR into `dev` (`finish-feature`).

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
7. **Far chunks on disk are kept per set of values:** a fingerprint of them is part of the key. Only the last set's stay: a run with another file makes them anew, and so does the next without.
8. **Materials take a table each** (`texture`, `units`, `tint`, `brightness`, `height`, `patches`). The short
   form `stone: marble, 64` stays: the texture maker writes it.
9. **Tint, brightness and height are worked into the texture when it is made**, so they cost nothing on a frame.

## Left out

- **`facets`** (which materials are flat-shaded): was in the plan. Nothing lights the terrain, so it would show nothing.
- **Region files of the oldest format (v1)** are compared with the world as it is made now when first loaded: with values
  changed before that, what differs counts as an edit. No terrain is lost.
- **What the shader adds:** strata, badlands' colours, ores, the heights where rock turns pale and snow
  holds on steeper ground, the biomes' grass colours. Still in code.
- **New materials.** There are eight because a vertex has room for eight weights.
- **The start's own valley** (within 600 units), which the tests are built on.
- **What proofs rest on:** the bottom of the deep caves, the top of the world, the size of stalactites.
- **A copy of the values in each world's folder.** Then editing the file would do nothing to the world one is looking at.

## What the checks gave

- Digest `abfa2cf5c714ca82` (592 chunks) before and after the move to the table. The fix below makes it
  `fd4b66c0e31be682`: two more level 0 chunks are worked out instead of skipped; every mesh and tree is the same.
- **Rough cliffs left holes** where chunks with rock in them were taken for air: seen with `cliff_roughness: 8`, found by the
  review, fixed in `Bounds` (`bounds_hold_on_the_roughest_cliffs`).
- A world saved with seed 21 starts as it was with the file at 7, and is saved with 21 again.
- **A chunk takes 1 to 2% longer**, more than the timings' own noise: level 0 3.12 to 3.16 ms, level 4 4.28 to 4.38
  (three runs each, in turn). Values read from memory where the compiler had them before.
- Pictures of the start and of a mountain: no pixel differs but in the frame rate's number.
- 12 random worlds at every test run (600 once): the quick way gives the plain way's.

## Checks

- `chunk_speed -- digest` before and after: the same. `chunk_speed -- time`: no slower than its own noise.
- A test with values far from the defaults: the quick way of filling gives what the plain way gives.
- A test that the shipped files are read without a warning and name every value.
- A picture before and after: no pixel differs.
