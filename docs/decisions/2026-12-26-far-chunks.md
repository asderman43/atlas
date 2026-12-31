---
status: current
updated: 2026-12-26
code: [src/visibility/far.rs, crates/world/src/lod.rs, crates/world/src/far, src/terrain/stream/far.rs]
now: ../memory/culling.md
---

# Far chunks: to 5 km, without the culling

## Context

The user asked to see to 5 km, and past about 1 km to have something precomputed instead of the culling.
There the lines of sight would save only a few cheap draws. Plan: [far-chunks](../plans/far-chunks.md).

## Choice

- Level 4 and up is "far". To the fan it is open air. All of it is built and none hidden; Bevy's camera test
  and depth do the rest. Nothing is precomputed.
- `VIEW` 3400 to 5000, the fog's end 3200 to 4800, the climate map's texel 16 to 32 units.
- How levels are picked and how seams close stay as they were.
- A far chunk is generated once, then read from `cache/far/` in the world's folder ([saves](../memory/saves.md)). Only land
  nobody has changed; the key is the seed and a hash of the sources that decide a chunk.

## What it replaced

The fan's lines decided what was built and drawn at every distance, and the view ended at 3.4 km. For far chunks only, the disk copy sets aside "meshes on disk: no, of no chunk"
([chunk-records](../plans/chunk-records.md)).

## Tried and dropped

- **One wholly under the ground is never drawn** (the plan's one precomputed fact). Built, and dropped the same
  day: ravines and cave mouths run down into most of those chunks. A view from a peak (3891,420,2824 looking
  to 2900,250,1800) had 1839 pixels of holes. The ground's height alone can't tell.
- **Tables of what is seen from where** (not built; from a throwaway program). On low ground 14 to 15 of the 25
  columns ahead are seen, in mountains or from 150 up nearly all. A few draws saved, for a table a cell, made
  again after digging.
- **No copy on disk** (first left out, the user agreed: far chunks don't come late). The user then asked for it:
  "generated once then its saved". Built.

## Measured

Windows machine, 1920x1080, release. Before: 629c9d8, 3.4 km. After: 5 km.

| | before | after |
|---|---|---|
| ground meshes at start: ground, hill, peak, MB | 55, 104, 217 | 102, 133, 273 |
| card, depth prepass and opaque pass, ground, ms | 1.09, 1.73 | 1.96, 2.26 |
| the same, hill | 1.79, 1.81 | 2.27, 2.03 |
| the same, peak | 2.89, 1.75 | 2.07, 2.12 |
| late chunks in a flight (100 units/s, 24 s, one run) | 34 of 384 | 32 of 391 |
| frame in that flight, middle and 99 %, ms (held at 60 a second) | 16.7, 17.4 | 16.7, 17.3 |

- Pictures from the ground, a hill and a peak against everything built with the culling off: 0 pixels differ.
- The picture lacked the same in both flights (flown at 1280x720).
- Flicker across the 1 km edge (`pops`, 80 frames at 960x540): 1.65 % of the picture in the worst frame, 1.63 % before.
- **The plan's "no slower" isn't met on the graphics card:** roughly 0.3 to 0.6 ms more. Rough: two runs each,
  by turns, the least, and the card's clock varies. At 3.4 km without the lines (with the dropped rule) the
  peak was no slower, three runs by turns.

## The view distance, a setting

The same day the user missed mountains 6 to 8 km off, and asked for it to be configurable: `--view-distance`, 2 to 12 km, 8 by
default. The fog, the climate map and the far plane follow. How levels are picked is the same. Release, 1920x1080, two runs each by turns:

| | 5 km | 8 km | 12 km |
|---|---|---|---|
| ground meshes at start, MB: plain (-2433,81,-850) / peak | 131 / 273 | 149 / 286 | 158 / 297 |
| card, depth prepass and opaque pass, plain, ms | 1.26, 1.02 | 1.58, 1.60 | 1.30, 1.29 |
| the same, peak | 2.47, 1.82 | 2.06, 2.10 | 1.96, 2.16 |

The card's times differ by no more than they do from run to run. At 8 km the plain's picture is the same as with everything built.

## Measured: the disk copy

Release, a data folder of its own.

- 112 files, 28 MB at the start view; 118 files, 32 MB at the peak.
- Second start: no file rewritten, the picture the same to the pixel.
- Until the terrain is ready, first / second start, two runs each: ground 2.5, 2.4 / 2.5, 2.8 s; peak 8.2,
  8.2 / 8.1, 8.1 s. **A start isn't sooner:** near chunks take the time.
