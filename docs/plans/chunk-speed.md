---
status: agreed
updated: 2026-12-26
branch: experiment/chunk-speed
---

# Experiment: how fast can chunks be made and shown

## Now

- Built on `feature/culling-metadata` (`c7250e7`) by the user's order of 2026-12-25: "make it a 100x
  faster, if they hit a ceil prove why it cannot go any faster, also tell it to do not rewrite tests".
- Done: the generator written once and run eight columns at a time, the same world bit for bit; build
  order; nothing under the ground made in a split chunk's place unless a line gets there; a moved
  window copies what it held. Numbers, and what was dropped: `docs/research/chunk-speed.md`.
- Not reached: a hundred times for a build. The meshing of `experiment/mesh-speed` isn't in here;
  together they should make a finest-level chunk in 8 to 9 ms (added up, not run).
- Next: the user says whether this goes on. To bring together: `src/terrain/stream.rs` was also
  changed on `feature/object-visibility` and `experiment/mesh-speed`; here in `queue_builds`,
  `out_of_sight`, `coarser_samples` and `IN_FLIGHT` alone.

## The question

How much faster can a chunk be built, and how much sooner can it be drawn once it is needed? The two
apart. The world stays as it is; more rules will be added to the generator, so one must be easy to add
and not cost every sample. Tests are not rewritten. No memory model is built here
(`chunk-storage.md` on `feature/culling-metadata`'s side is that).

## Measured

- **Build**: `chunk_speed`, digest first, then ms by step and level.
- **Late**: the same flight through old and new by turns, `ATLAS_CHUNK_LOG` against what is really in
  sight (`chunk_speed -- late`).

## Stop

At a hundred times, or after three methods in a row that bring nothing.
