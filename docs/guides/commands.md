---
status: current
updated: 2026-12-25
code: [src/dev/config.rs, scripts, examples]
verified: 151c54146113
---

# Commands

Written for Linux, the main development machine. On Windows, cargo commands work as they are; set variables first (`$env:ATLAS_VIEW = "..."` in PowerShell) or use Git Bash. Linux only: the Wayland/X11 lines, `setup_tracy.sh`, and memory cages (`systemd-run`).

## Build, run, test

```bash
cargo run                                        # demo world (noclip camera: WASD fly, Space up, Ctrl down, Shift fast, wheel speed, click to look (Esc frees; E/R/Q then aim at the crosshair); E dig/fell, R build (1-8 pick its material), Q torch, C culling, F3/F4 the culling frozen to fly round and its lines, F7 draw mode, F8 record, F1 debug view, ` console: `help` lists its commands)
cargo run --features dev                         # same, with Bevy dynamic linking (faster incremental links; never ship it)
cargo run --release --features profile           # logs each system's mean ms every 5 s, and the slowest systems of updates over ATLAS_PROFILE_MS (25); render_system includes the GPU wait
cargo run --release --features tracy             # Tracy (docs/guides/perf-tooling.md): every system, render and GPU pass, the game's spans (`dev::span!`: node build phases, edit remesh, cull pass, window build, saves), recorder events as messages, counters as plots; tracy_memory adds every allocation; perf counts allocations per frame in recordings
cargo test                                       # all tests, every crate
cargo test -p atlas-world                        # one crate (the pure crates build without Bevy: fast)
python scripts/check_changed.py                  # the checks your uncommitted changes call for: tests of the changed crates and those over them, a check of the game, the docs. `--base dev`: since the branch left dev; `--list`: only say what would run
cargo test chunks_mesh_seamlessly                # one test, by name substring
cargo test -p atlas-world lod::                  # one module's tests
cargo clippy --workspace --all-targets
python scripts/check_docs.py                     # doc links, front matter, index, names in docs/memory; `--verified <doc>` stamps a doc just compared with its code, `--base origin/dev` as CI runs it
git config core.hooksPath .githooks              # once per clone: the git hooks
python3 -I scripts/transvoxel_tables.py Transvoxel.cpp crates/mesh/src/transvoxel/tables.rs   # regenerate the transition tables (the script says where to get the input)
target/release/atlas ...                         # started directly, it finds the repo's assets through `main.rs` `asset_path` (Bevy alone looked beside the binary and drew no terrain)
WAYLAND_DISPLAY= cargo run --release             # under GNOME/Wayland a window the compositor isn't showing runs at 1 fps; X11 gives real frame rates
```

## Benches and picture checks

```bash
cargo run --release --example isosurface_bench   # timings (flying-edges mesher on test maps and window chunks, the whole window on every core, generator, LOD, window move, culling); release only, since dev builds this crate at opt-level 1; `-- --json=path` writes the timings (not the culling's); `-- culling` (the culling on 21 scenes against the truth; `scene=hills,mountain method=words lines=256 side=1024 why=1`) / `-- foliage` / `-- bands` (one chunk meshed in bands on a pool) / `-- build` (a node build's mesh and masks) run that part alone
cargo run --release --example pops -- dir/f 150 60-1300   # one-frame pops in a ATLAS_FRAMES run (chunks blinking out): worst frames by share of pixels changed and changed back
cargo run --release --example image_diff -- a.png b.png 8 50-1280 [158,196,240]   # (with the sky's colour: holes too) pixels differing by > 8, rows 50..1280 only (leaves out the HUD): culling must change nothing
cargo run --release --example world_map -- map.ppm 1000 8   # top-down map of the generator, window outlined in red
cargo run --release --example texture_sheet -- sheet.ppm  # every texture layer tiled 3×3: repeating motifs show at a glance
```

## Scripted runs

```bash
ATLAS_SCREENSHOT=/tmp/x.png ATLAS_VIEW=60,100,85,22,48,30 cargo run   # screenshot after 6 s (ATLAS_SCREENSHOT_SECS) and exit
ATLAS_DIG="160,21,145,6" ...                # dig spheres (world coordinates, anywhere) before starting, to see exposed ground
ATLAS_FLY=60,25[,vy] ...                    # camera and focus glide (units/s; vy climbs, to cross height bands) so the window follows; logs frames over 50 ms
ATLAS_FRAMES=30 ATLAS_MOVE=0.05,0,0,0,0,0 ...   # with SCREENSHOT+VIEW: 30 consecutive frames (x_000.png...), camera moving per frame: for flicker/stepping checks
ATLAS_PRESS="F6@2,F9@3,W@4-8" ...           # scripted key presses (F1 F3 F4 F5 F6 F7 F8 F9 C E R Q W A S D Space Shift 1-8) at those seconds; from-to holds; E/R/Q aim at the screen centre
ATLAS_CMD="trees off;culling off" ...       # dev console commands (`dev/console.rs`: trees, culling, shadows, debug, draw, tp, speed, where, probe), run once the world is ready (`shadows` needs `ATLAS_EXP=lit`)
ATLAS_CMD="freeze at x y z;freeze chunks;draw off" ...   # the culling frozen at an eye (`src/visibility/probe.rs`, F4), its lines (chunks, sight, all, none), and no meshes
ATLAS_DRAW=faces|wire ...                   # start in a debug draw mode (F7 cycles normal → faces → wire → off, no meshes): faces = every drawn triangle of terrain/trees/cards a flat colour hashed from its ID (primitive index + provoking vertex or node); wire = only the edges of drawn triangles, the faces not drawn (`render/draw.rs`)
ATLAS_DEBUG=1 ...                           # start with the F1 debug page open (view to reproduce, frame and GPU pass times with GPU_TIMES); the user's screenshots carry it
```

## Saves

```bash
ATLAS_SAVE=/tmp/w.bvs / ATLAS_FRESH=1 ...   # slot 1's file (default saves/world.bvs; slots 2-4 add -2..-4; F6 slot, F5 save, F9 load; exit saves, start loads slot 1); FRESH ignores saves; screenshot runs ignore saves unless SAVE is set
scripts/reset_world.sh [--all]               # delete the saved world (slot 1, or every slot and the .unloaded copies) so the next start generates it; follows ATLAS_SAVE; refuses while the game runs
```

## Comparing features on and off

```bash
ATLAS_GPU_CULL=1 ...                        # Bevy's experimental GPU occlusion culling on the camera (slower here; for comparison); screenshot runs log the frame time
ATLAS_ALL=1 ...                             # build and keep every chunk, in sight or not, to compare (with ATLAS_CMD="culling off" to draw them all)
ATLAS_NO_CARDS=1 ...                        # far trees as meshes, not impostor cards (docs/design/far-trees.md)
ATLAS_TREE_FADE=20 ...                      # tree crossfade seconds (default 0.4): long, to see the dither
ATLAS_EXP=sightlog ...                      # log every pass of the culling's lines, and what is wanted and not built yet (docs/memory/culling.md)
ATLAS_EXP=lit ...                           # the old lighting (it is off: docs/memory/rendering.md)
ATLAS_EXP=noshadows,notrees ...             # GPU cost experiments: fullshadows (3 cascades, 2048 map) and noshadows (both only with lit), noprepass notrees nopatches (open seams), terrain shader flatterrain nonoise stone1 tri1 plaintap
```

## Measuring

```bash
scripts/setup_tracy.sh                           # once: the official Tracy 0.14.0 Linux release into tools/bin (must match Bevy 0.16's tracy-client); then tools/bin/tracy-capture -o x.tracy -f -s 30 & (before the game), tools/bin/tracy-csvexport x.tracy (-u zones, -m messages, -p plots, -g GPU), tools/bin/tracy x.tracy (GUI)
ATLAS_NOVSYNC=1 ...                         # present without vsync: real frame cost even when the screen is blanked (also 1 fps otherwise)
ATLAS_GPU_TIMES=1 ...                       # GPU time per render pass, logged at a screenshot run's shot (vary ±30% run to run on this laptop GPU: compare the best of 3)
ATLAS_FRAME_LOG=/tmp/f.csv ...              # every frame to a CSV: frame, t_s, frame_ms (real, uncapped), building (node builds in flight), playing, then the streaming work, top_systems, gpu_passes
ATLAS_RECORD=dir ...                        # record the whole run (F8 records in any run, to recordings/<UTC date-time>/): frames.csv (the frame log's columns + memory, camera, counts, work in flight, keys), events.csv (window moves, saves/loads, remesh batches, keys, camera jumps), hitches.txt, meta.txt, threads.csv (run and runqueue wait per thread, 250 ms); frames also carry getrusage CPU/switches/faults (os_ms is the main thread's interval: frame_ms is the render thread's) and an nvidia-smi sidecar's GPU use, clocks, temperature, throttle reasons; `dev/record.rs`, `dev::record::event` adds an event; with --features profile the slowest systems too; ATLAS_RECORD_HITCH_MS (33) sets what a hitch is
ATLAS_REPLAY=dir ...                        # play a recording back (`dev/replay.rs`): its camera path, E/R holds and action keys, on a fresh world, window built where it starts; exits at its end; with ATLAS_RECORD the replay is recorded too (F8 recordings miss what came before them)
scripts/record_report.py dir                # a recording's report: percentiles, bursts, memory trend, what hitch frames share (lift), systems in them, CPU, GPU and thread-pool sections, worst frames with events; writes dir/report.txt and an HTML chart page (dir/report.html)
ATLAS_DEFAULT_POOLS=1 ...                   # Bevy's default thread pools (async compute at most 4) instead of main.rs's (async 60%, IO 2, compute the rest), to compare
ATLAS_FPS_CAP=0 ...                         # frame-rate cap (sleep at frame end; default 80, `dev::config::FPS_CAP`, the user's choice): with GPU headroom the hitch bursts stop (docs/research/frame-pacing.md); 0 runs flat out
ATLAS_ASYNC_THREADS=8 ...                   # async compute pool size (default 60% of threads; IO 2, compute the rest)
ATLAS_FRAME_LATENCY=1 ...                   # frames the GPU may queue (wgpu desired_maximum_frame_latency, 1-3; Bevy's default 2)
scripts/perf.py run [--setup a --setup b:VAR=1+features=x+bin=path] [--replay DIR] [--tracy]   # runs under fixed conditions (X11, novsync, no cap, fresh, cage, GPU cooled), alternating, recorded to bench/<label>/; medians + bootstrap intervals vs the first setup (summary.txt/.json); `compare bench/x [--json]` again
scripts/perf.py bench --setup before:rev=HEAD~1 --setup after   # the microbenchmarks per build, compared (rev= builds a commit in bench/.trees into bench/.target, never target/: cargo would take the other checkout's artifacts as this tree's)
scripts/tracy_report.py x.tracy [--json]     # a capture frame by frame: extract wait (main waits for render), render_system (GPU wait), spans, GPU passes, what ran in each hitch frame
scripts/fps_bench.py --setup a:VAR=1 --setup b   # 5 flights per setup (25 s, 60 u/s), alternating; throttled runs redone; table + hitch bursts; logs in bench/<label>/ (gitignored); --analyze DIR, --hitches CSV
scripts/gpu_summary.py bench/x/*.csv         # GPU time per pass from frame logs taken with ATLAS_GPU_TIMES
```
