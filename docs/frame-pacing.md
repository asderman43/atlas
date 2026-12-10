# Frame pacing: the hitch bursts and the road to 120 fps

Measured 2026-12-10 on the dev laptop: i5-13500H, RTX 3050 Laptop (6 GB,
~43 W cap) rendering, PRIME to the Intel GPU's 3072×1920 **120 Hz** panel,
window 2560×1440 (1280×720 at scale 2). Benchmark: `scripts/fps_bench.py`
(5 flights of 25 s at 60 u/s, alternating setups; throttled flights redone),
logs in `bench/` (gitignored). GPU times: `ATLAS_GPU_TIMES=1`,
`scripts/gpu_summary.py`.

## The bursts (6–13 frames of 40–55 ms)

Not the streaming. Ruled out, each by measurement:

- Installing chunks, despawning, the build queue's sort, the window move:
  `stream_terrain`'s own main-thread time stays under 1 ms in every hitch
  frame (frame-log columns `select_ms`, `install_ms`, `queue_ms`,
  `swap_ms`, `window_ms`). With the camera **still**, nothing installs after
  start-up and the bursts come anyway.
- Tree crossfades (`ATLAS_TREE_FADE` 0.01 and 2: bursts unchanged), the
  culling (off: unchanged), GPU clocks (`nvidia-smi`: no dip), VRAM
  (440–770 MB of 6 GB), Wayland vs X11 (both burst), split meshing (only
  edit remeshes use it; flights make no edits). Avian isn't a dependency.

What they are: in a burst `render_system` (submit + GPU wait) takes
37–44 ms and the GPU's `main_opaque_pass_3d` jumps from ~7 to ~40 ms,
decaying over ~20 frames, while the shadow passes and the prepass, drawing
the same geometry, stay flat. They happen only while the GPU runs flat out:
the panel's 120 Hz is beyond this GPU (85–110 fps), so vsync never holds it
back and it sits at 100%. **With headroom they stop**: a 60 fps cap
(`ATLAS_FPS_CAP=60`) gave 0 bursts in 5 of 5 flights (uncapped: 5 bursts);
so did the 120 fps setups below that leave the GPU ~2 ms spare.

## Where the GPU time goes (uncapped flight, medians)

| pass | ms |
|---|---|
| main opaque | 6.5–7 |
| shadow cascades 0/1/2 | 0.3 / 1.2 / 1.3–1.9 |
| depth prepass | 0.9–1.8 |
| total | ~9.3 (p95 ~14) |

- Pixels: at a quarter of the pixels the main pass is 2.1 ms (from 6.5).
  The terrain texturing is ~3 ms of it (`ATLAS_EXP=flatterrain`: main 3.4).
- Geometry: the p95 frames are low flights over forest with **9.2 M
  triangles in view**, 8 M of them level-0 terrain (230 nodes), drawn by the
  prepass, the main pass and the shadow cascades. At a quarter of the pixels
  p95 is still 9.5 ms.
- The depth prepass pays for itself several times (without it: 15 ms).
- Trees: ~0.3 ms. Constant noise / plain taps / one stone scale: within the
  run-to-run noise (±1 ms; the GPU's clock under its power cap).

## Levers, measured (2 flights each, `ATLAS_EXP` / test binaries)

| setup | fps | GPU median / p95 |
|---|---|---|
| today | 80–88 | 9.3–11.4 / 14–15.6 |
| `SPLIT` 1.0 (level 0 to ~120 units, from ~180–225) | 90–92 | 9.5 / 13.1 |
| cheap shadows (2×2 filter, 1024 map, 2 cascades) | 96–98 | 8.9 / 12.3 |
| both | 107.5 | 7.6 / 10.2 |
| both + one triplanar projection | 111–112 | 7.2 / 9.5 |
| that at 56% of the pixels (1920×1080) | **119.5** (vsync) | **4.3 / 6.6** |

The last: p50 8.33, p95 8.8, p99 11.9 ms, worst 21–28 ms, no frame over
33 ms, no bursts. Every lever changes the look, so which to take is a design
decision (not taken yet).
