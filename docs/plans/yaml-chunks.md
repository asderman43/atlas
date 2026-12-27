---
status: proposed
updated: 2026-12-27
---

# Plan: chunk size and LOD from YAML

The user, 2026-12-27: "make chunks configurable size, LODs etc easily using yaml files". **Not built.** Generation and
materials come first ([yaml-world](yaml-world.md)); this uses the same kind of table.

## What there is

| Value | Now | Where | To make it a setting |
|---|---|---|---|
| levels | 7 | `lod::LEVELS` | sizes arrays in `visibility/grid.rs`, compared in `fan/eight/cross.rs` |
| split distance, hysteresis | 1.0, 1.25 | `lod::SPLIT`, `MERGE` | easy: `select` alone reads them |
| view distance | 8 km | `--view-distance` | is one |
| first far level | 4 | `src/visibility/far.rs` | easy |
| shadows, trees' shadows | 3, 2 | `src/terrain/stream.rs` | easy |
| builds at once, ms a frame to put in place | 12, 3 | `src/terrain/stream.rs` | easy |
| window | 4 × 2 × 4 chunks | `generator::WINDOW_CHUNKS` | in the save file, which refuses another |
| when the window moves | 90 units, 16 up | `lod::FOLLOW`, `BAND_MARGIN` | easy, but bound to the window's size |
| chunk size | 64 samples, 60 owned | `terrain::CHUNK`, `STRIDE` | hard, below |

**Why the chunk size is hard.** A row of samples is one 64-bit word: masks, mesher, sky light, caps and the culling's `Words`
all count on it, and their AVX2 code is written for exactly 64 (`mesh/src/chunk/mod.rs` `N`, `masks.rs` `rows_of_64`,
`visibility/src/words.rs`, `fan/eight/wide.rs`). So 64 is also the largest. Region files hold chunks of 60³, and so do the
far cache's meshes.

## The design

`assets/world/lod.yaml`, read once at the start into a `Layout` that is passed on, never a global.

1. **The easy ones** (a small task): split, hysteresis, first far level, shadow levels, builds at once, install budget.
   `Layout` goes into `TerrainLod`; `select` takes it as it takes `view`.
2. **Levels, 4 to 8.** Arrays stay sized for the most (8), and the count becomes a value.
3. **The window.** 2 to 8 chunks a side, 1 to 4 high; `FOLLOW` from its size. The save records it only to refuse another.
   Chunks are saved by themselves, so a world can be loaded into another window; that check goes, and a test takes its place.
4. **Chunk size: 32 or 64, nothing between.** 32 is the only other size whose rows fit whole registers. Buffers of 32 own 28.
   - The slow, plain code already takes any size up to 64. So first 32 runs on that alone, and is **measured**.
   - Only if it is worth having is the AVX2 code written for 32, by a const parameter (`<const N: usize>`), so that
     64 loses nothing.
   - Regions stay 60³ on disk. A world of another chunk size reads them through the edit store, which is by sample.

**Recommended:** 1 to 3, then the measurement of 4 before anything more. An eighth of the samples a chunk means about nine times
as many chunks: more draws and more seams for the same land, against quicker remeshing after a dig (*estimated*).

## Checks

- The digest of `chunk_speed` is the same with the default file.
- `leaves_sharing_a_face_are_at_most_a_level_apart` and the swap tests over a few layouts.
- A world saved with one window loads with another, every edit in its place.
- Flights with each layout: late chunks, frame times, memory.

## Risks

- **Wrong values are slow, not broken:** split 3 draws many times the triangles. The ranges keep to what was tried.
- **`LEVELS` and the view distance hang together:** too few levels with 12 km means thousands of nodes. Checked together.

## Open

- Is a chunk of 32 wanted for the look or feel of something, or only to be able to try it?
