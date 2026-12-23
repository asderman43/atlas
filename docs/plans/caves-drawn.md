---
status: open
updated: 2026-12-22
---

# Ticket: caves out of sight are still drawn

Opened 2026-12-12. Status: open. GitHub: asderman43/atlas#3.

## What is seen

Wire mode (F7) looking down at the ground shows the cave systems under it
drawn in full (the user's shot at
`ATLAS_VIEW=-12981,24,-16031,-12980,18,-16023`). The debug page there:
1182 k triangles in view (all level 0, 94 nodes), 307 k of them hidden;
322 parts hidden, all behind rock, 0 by the cave walk.

Wire mode draws everything submitted (it has no depth prepass), so it
shows what the GPU is sent, not what is visible. In normal mode the caves
fail the depth test before shading: they cost vertex work and memory,
not fragments (`docs/research/frame-pacing.md`: the GPU is fragment-bound).

## Why they are drawn

- **The cave walk hides nothing here.** It works on whole open spaces per
  node (`docs/culling.md`), and caves open to the surface: in 80–86 % of
  chunks one space touches all six faces, so the walk keeps 97–98 % of
  triangles (measured 2026-12-12).
- **The rock test is conservative.** A part is hidden only if rock blocks
  it from every eye the motion box allows, and only parts in the 68°
  cone are tested (`occluder.rs`). Here it hid 322 parts.
- **The window is always built in full**, caves included (edits need it),
  and the cave LOD (`docs/design/cave-lod.md`) keeps only buried, unreached
  level-0 nodes as stand-ins outside it.

## Options

1. **A depth-tested wire mode**, so the debug view shows what is
   actually seen (cheap; changes nothing in the game).
2. **Finer visibility than a space per node**: portals at cave openings,
   or per-piece occlusion. A portal walk was tried and reverted
   (`gpu-fragment-bound` notes): triangles are cheap here.
3. **GPU occlusion culling** (hierarchical Z from the last frame).
   Bevy's experimental one (`ATLAS_GPU_CULL=1`) was slower on this
   laptop.
4. **Leave it**: measure first whether the hidden cave triangles cost
   frame time (`ATLAS_EXP` / `perf.py` with caves on and off,
   `ATLAS_ALL_CAVES`), since depth rejects them early.

## Found since (2026-12-22)

- Chunks are drawn whole by rule, so the caves under any chunk in sight show in
  wire mode; that is not the culling failing.
- After digging into a cave, whole cave systems out of sight were drawn too.
  Fixed, and in hills: `docs/culling.md`, "Mouths and openings in sight".

## To decide

Whether the cost is memory and vertex work worth cutting (the resource
goal), or only how the debug view looks.
