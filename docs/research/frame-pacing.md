---
status: current
updated: 2026-12-12
---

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

## Taken, and what is left (2026-12-10, later)

Kept: cheap shadows (fps 85.5 → 101.8) and `SPLIT` 1.0 (→ 111.3, start-up
1.59 → 1.13 s), and window moves generating on 3 threads instead of 16
fresh ones (`MOVE_THREADS`): beside the async pool's 10 busy builders they
took the main and render threads' cores, a frame of 17–25 ms at the start
of nearly every move, every 2 s at 60 u/s (frames > 16.7 ms 77 → 50 at the
same settings). A render scale (0.75, then a dynamic one holding the GPU to
a 5.5 ms budget) reached 119–120 fps with no bursts, p99 9–12 ms, but was
taken out at the user's request: the game draws at native resolution.

At native (`bench/native-final`): ~112 fps, p50 8.4 ms, p99 16–19 ms, one
burst a flight. The bursts are the GPU running flat out: in the heaviest
views (dense forest, 15–18.5 s into the bench flight) the timed passes add
up to 7–8.4 ms of the 8.33 ms frame, the GPU sits at its 43 W power cap,
and then the main opaque pass alone balloons (4 → 24 ms) for ~10 frames.
Standing still there are none (p99 8.8 ms). What would end them without
fewer pixels: `ATLAS_FPS_CAP=60` (0 bursts in 5/5), or ~2 ms less GPU work
in those views (the terrain texturing is ~2.2 ms of the main pass there;
trees, one triplanar projection and the snow/dry-grass noise skips
measured 0–0.25 ms each).

## Pool sizes, measured again (2026-12-12, native resolution, all fixes in)

`scripts/fps_bench.py`, 5 alternating flights each (`bench/pools-2026-12-12`):

| async compute pool | start-up (median) | fps (mean) | p99 worst run | bursts |
|---|---|---|---|---|
| Bevy's default (4) | 1.58 s | 113.5 | 16.2 ms | 4 of 5 flights |
| 8 | 1.15 s | 113.8 | 23.3 ms | 4 of 5 |
| 10 (kept) | 1.02 s | 113.7 | 17.3 ms | 5 of 5 |

Flying is the same with any of them; the one burst a flight comes at the
same place in every setup (the heavy forest view, 12.4–13.5 s), the GPU
burst above, not the pools. The pools only change how fast the world
streams in: 10 is the fastest, so it stays.

## The cap: 80 fps by default (2026-12-12, the user's choice)

`dev::config::FPS_CAP`; `ATLAS_FPS_CAP=0` runs flat out. 5 alternating
flights each (`bench/cap80-2026-12-12`):

| | fps | p50 | p99 (worst run) | worst frame | frames > 33 ms | bursts |
|---|---|---|---|---|---|---|
| cap 80 | 80.0 | 12.5 ms | 23.1 ms | 24.7 ms | 0 | 0 |
| no cap | 112.9 | 8.4 ms | 27.1 ms | 46.4 ms | 51 | 9 |

The capped p99 is ~1.5% of frames at ~23 ms, each followed by a short one:
80 is not a divisor of the panel's 120 Hz, so with vsync a frame shows for
one refresh or two in turn. 60 would pace evenly.

## Noise from a table: tried, slower (2026-12-12)

The shader's texturing costs ~2.5 ms of the main pass (`flatterrain`: main
2.65 ms from 5.1; `bench/noise-2026-12-12`). `nonoise` doesn't measure the
noise: held at 0.5 it puts every stone pixel mid-blend, both stone scales
sampled, and is slower (5.9–6.4 ms). Value noise as one filtered read of a
256² table of the same hashes (sampled at i + quintic(f) + ½, so the
bilinear weights are the quintic ones) looked the same but made the main
pass slower: 5.75–5.95 ms against the hashes' 5.16–5.18
(`bench/noisetable-2026-12-12`, 3 flights; one hash flight cut short). The
shader is bound by its texture reads, not its arithmetic: the hashes stay.
