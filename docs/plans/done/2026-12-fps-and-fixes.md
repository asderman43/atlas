---
status: done
updated: 2026-12-12
---

# Plan: frame rate and fixes (2026-12-06)

Work list for a goal run. Each step: measure first (F1 page with
`ATLAS_GPU_TIMES=1`, best of 3), change, measure again, screenshot
before/after, tests + clippy, commit. Culling must stay conservative
(`image_diff` on/off).

## Where the time goes (measured)

View `ATLAS_VIEW=3200,200,1980,3260,120,2060` (the user's screenshot,
window chunk [52, 32]), 2560×1440, no vsync:

- frame 15.6 ms; `render_system` 13–15 ms of it, which is the wait for the
  GPU. Every game system is under 0.5 ms: **the frame is GPU-bound**.
- GPU 9.5 ms in timed passes: main opaque 4.6–7.0, shadow cascades
  1+2+3 = 0.7+1.35+1.3, prepass 0.9, transparent 0.7.
- Triangles: 6.2 M at this view, 0.4 M of them culled. The user's own
  screenshot shows 16.6 M, 1.0 M culled.

So the cost is triangle count, which every pass pays: prepass, opaque and
four shadow cascades.

## Steps, in order

1. **Measure triangles by LOD level and distance.** Add to F1: triangles
   per level, drawn vs. culled, and shadow-caster triangles. Find which
   levels carry the 16 M. (Expected: levels 1–3 at `SPLIT` 1.5 are dense
   for their distance.)
2. **Shadows.** `CascadeShadowConfigBuilder { num_cascades: 4, first 40,
   maximum_distance: 700 }`. Try 3 cascades and 400–500 max distance.
   Make nodes beyond the last cascade, and coarse levels, `NotShadowCaster`.
   Target: shadow passes 3.3 → ≤ 1.5 ms. Compare screenshots for shadow
   changes at mid range.
3. **Fewer triangles far away.** Try `SPLIT` 1.5 → 1.25 (and `MERGE` to
   match), measured against the look at 300–1500 units. Then, if still
   heavy: simplify coarse-level meshes (merge coplanar flat-shaded
   triangles, or mesh levels ≥ 2 with a larger snap; the snap lattice went with dual
   marching cubes on 2026-12-07). Target: ≤ 5 M
   triangles in the user's view.
4. **Cheaper prepass/opaque per triangle.** Check whether far nodes are
   drawn with the full terrain shader (height-blend, anti-tiling: 8
   texture lookups); a cheaper far path (one variant, no height blend
   beyond ~400 units) cuts fragment cost on big views.
5. **Frame pacing.** With vsync, check whether 70 fps on a high-refresh
   screen is the GPU or the present mode (`AutoVsync` vs `Mailbox`).

## Not in scope without asking

New features or design changes (see CLAUDE.md "Design first"). The F2–F4,
F7, F8, F10–F12 pages wait for the user's binds. (F8 now records a run,
`dev/record.rs`.)

## Status (2026-12-06, end of the goal run)

Done:

- F1 shows triangles and nodes per LOD level, in view and resident, and
  GPU pass times with `ATLAS_GPU_TIMES=1`.
- Terrain shader: the stone scale and any material whose blend weight is
  provably zero aren't sampled (image identical within run-to-run noise):
  main opaque pass 6.9 → 4.3 ms over rock (interleaved runs).
- Shadows: 3 cascades to 450 instead of 4 to 700: 3.15 → 2.1 ms, no
  visible change (fog has taken over by 450). Later 2 cascades by default,
  3 with `ATLAS_EXP=fullshadows` (`loading.rs`, `docs/research/frame-pacing.md`).
- Timed GPU passes over that view: 9.07 → 7.67 ms (best of 3 each).
- The window opened on workspace 1 (removed 2026-12-09).

Measured, not changed:

- Frame times in scripted runs are capped near 60 Hz because GNOME
  throttles windows it isn't showing (they open on workspace 1). Compare
  GPU pass times.
- The laptop's NVIDIA surface offers only Fifo and Immediate (no Mailbox).
  At 120 Hz with vsync, a frame over 8.3 ms waits for the next refresh:
  the 70 fps seen is that. `ATLAS_NOVSYNC=1` (Immediate) runs uncapped;
  under GNOME's compositor it shouldn't tear.
- Level 0 dominates the triangles: in the rocky canyon there 172 level-0
  nodes hold 9.3 M (54 k each; caves and cliffs), 5.4 M in view. Cutting
  it means coarser terrain near the camera (smaller `SPLIT`, or the ring of
  level-0 nodes round the window drawn coarser): a look decision for the
  user.
- The first save of a slot blocks the frame ~80–90 ms (all chunks written);
  later saves write only changed chunks. (Since then saving runs off the
  frame, `persist::start_save`.)
- Without texturing the opaque pass is 1.6 ms (lighting and shadows); the
  remaining texturing (~2.7 ms over rock) is the anti-tiled triplanar
  samples themselves.
