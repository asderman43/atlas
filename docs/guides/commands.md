---
status: current
updated: 2026-12-31
code: [src/settings, src/dev/config.rs, scripts, examples]
---

# Commands

Written for Linux, the main development machine. On Windows, cargo commands work as they are; in PowerShell put lists in quotes (`--view "1,2,3,4,5,6"`), since it takes commas apart. Linux only: the Wayland/X11 lines, `setup_tracy.sh`, and memory cages (`systemd-run`).

## Build, run, test

```bash
cargo run                                        # demo world (noclip camera: WASD fly, Space up, Ctrl down, Shift fast, wheel speed, click to look (Esc frees; E/R/Q then aim at the crosshair); E dig/fell, R build (1-8 pick its material), Q torch, C culling, F3/F4 the culling frozen to fly round and its lines, F7 draw mode, F8 record, F1 debug view, ` console: `help` lists its commands)
cargo run --features dev                         # same, with Bevy dynamic linking (faster incremental links; never ship it)
cargo run --release --features profile           # logs each system's mean ms every 5 s, and the slowest systems of updates over --profile-ms (25); render_system includes the GPU wait
cargo run --release --features tracy             # Tracy (docs/guides/perf-tooling.md): every system, render and GPU pass, the game's spans (`dev::span!`: node build phases, edit remesh, cull pass, window build, saves), recorder events as messages, counters as plots; tracy_memory adds every allocation; perf counts allocations per frame in recordings
python3 scripts/shared_build.py                  # a git worktree builds in the main checkout's target/ (docs/guides/shared-build.md); --status, --off
cargo test                                       # all tests, every crate
cargo test -p atlas-world                        # one crate (the pure crates build without Bevy: fast)
python scripts/check_changed.py                  # the checks your uncommitted changes call for: tests of the changed crates and those over them, a check of the game, the docs. `--base dev`: since the branch left dev; `--list`: only say what would run
cargo test chunks_mesh_seamlessly                # one test, by name substring
cargo test -p atlas-world lod::                  # one module's tests
target/release/atlas ...                         # started directly, it finds the repo's assets through `lib.rs` `asset_path` (Bevy alone looked beside the binary and drew no terrain)
WAYLAND_DISPLAY= cargo run --release             # under GNOME/Wayland a window the compositor isn't showing runs at 1 fps; X11 gives real frame rates
```

## Launch options

`cargo run -- --help` lists them all. A launch option goes before the old variable, that before the
files in `data/config/` (`graphics.yaml`, `controls.yaml`, `game.yaml`: written at the first start with
every option of theirs, its default and a comment), those before the default. In a file `fps-cap` is
`fps_cap`. Below, `atlas` stands for `cargo run --` or the built game.

An unknown option or a bad value ends the game with a message; in a file it is a warning and the
default. A file that is no YAML is left as it is, and all of it takes the defaults.

The variables still work, for scripts and for builds from before the options (`scripts/perf.py`,
`scripts/fps_bench.py`); each one set is logged with what to use instead.

| Launch option | Variable before |
|---|---|
| `--vsync off` | `ATLAS_NOVSYNC=1` |
| `--fps-cap N` | `ATLAS_FPS_CAP` |
| `--frame-latency N` | `ATLAS_FRAME_LATENCY` |
| `--tree-fade SECONDS` | `ATLAS_TREE_FADE` |
| `--build-threads N` | `ATLAS_ASYNC_THREADS` |
| `--save PATH` | `ATLAS_SAVE` |
| `--fresh` | `ATLAS_FRESH=1` |
| `--screenshot FILE` | `ATLAS_SCREENSHOT` |
| `--screenshot-after SECONDS` | `ATLAS_SCREENSHOT_SECS` |
| `--screenshot-frames N` | `ATLAS_FRAMES` |
| `--screenshot-move X,Y,Z,FX,FY,FZ` | `ATLAS_MOVE` |
| `--view X,Y,Z,FX,FY,FZ` | `ATLAS_VIEW` |
| `--fly VX,VZ[,VY]` | `ATLAS_FLY` |
| `--press KEY@S,...` | `ATLAS_PRESS` |
| `--dig X,Y,Z,R;...` | `ATLAS_DIG` |
| `--command TEXT;...` | `ATLAS_CMD` |
| `--replay DIR` | `ATLAS_REPLAY` |
| `--debug` | `ATLAS_DEBUG=1` |
| `--draw MODE` | `ATLAS_DRAW` |
| `--record DIR` | `ATLAS_RECORD` |
| `--hitch-ms MS` | `ATLAS_RECORD_HITCH_MS` |
| `--frame-log FILE` | `ATLAS_FRAME_LOG` |
| `--gpu-times` | `ATLAS_GPU_TIMES=1` |
| `--profile-ms MS` | `ATLAS_PROFILE_MS` |
| `--tree-cards off` | `ATLAS_NO_CARDS=1` |
| `--all-chunks` | `ATLAS_ALL=1` |
| `--gpu-culling` | `ATLAS_GPU_CULL=1` |
| `--default-pools` | `ATLAS_DEFAULT_POOLS=1` |
| `--experiment NAME,...` | `ATLAS_EXP` |

New, without a variable: `--view-distance KM` (2 to 12, 8 by default; `view_distance` in `data/config/graphics.yaml`), `--texture-quality high|low` (11 MB or 3 of video memory), `--window WxH`
(a frameless window of so many pixels, for pictures and timings that compare), `--generation FILE` (how the world is made, instead of `assets/world/generation.yaml`), `--data DIR` (where saves and config are, default `data`), `--fov`,
`--mouse-sensitivity`, `--fly-speed`, `--fast-factor`, and a key for each action (`--key-dig F`).
Scripted keys and recordings go by the default keys, whatever is bound.

## Benches and picture checks

```bash
cargo run --release --example isosurface_bench   # timings (flying-edges mesher on test maps and window chunks, the whole window on every core, generator, LOD, culling); release only, since dev builds this crate at opt-level 1; `-- --json=path` writes every timing; `-- culling` (the culling on 21 scenes against the truth; `scene=hills,mountain method=words lines=256 side=1024 why=1`) / `-- foliage` / `-- bands` (one chunk meshed in bands on a pool) run that part alone
cargo run --release -p atlas-mesh --example mesh_speed   # meshing real chunks, the way of `c7250e7` against today's: times, and that the meshes are the same; `-- steps`, `-- floor`; without Bevy
cargo run --release -p atlas-mesh --example seams   # ways to close the seams between levels, timed on real chunks, and how well two levels' samples agree
cargo run --release --example pops -- dir/f 150 60-1300   # one-frame pops in a --screenshot-frames run (chunks blinking out): worst frames by share of pixels changed and changed back
cargo run --release --example chunk_speed        # a chunk's build: digest of samples, trees and meshes, then ms by phase and level; `-- flight`, `-- late` (of a `--chunk-log`): how late chunks come in a flight
cargo run --release --example image_diff -- a.png b.png 8 50-1280 [158,196,240]   # (with the sky's colour: holes too) pixels differing by > 8, rows 50..1280 only (leaves out the HUD): culling must change nothing
cargo run --release -p atlas-lab                # the world lab: a window for seeds, settings, layers, biomes and materials (below)
cargo run --release --example world_map -- map.ppm 1000 8   # top-down map of the generator, window outlined in red
cargo run --release --example texture_sheet -- sheet.ppm  # the fallback textures made in code, each layer tiled 3×3
cargo run --release --example make_textures -- assets/textures/terrain [grass]   # draws the terrain's own textures again, over the files there (all, or those named)
uv run --project tools texture_maker [picture]   # a terrain texture from a photo, by questions, shown before it is saved (tools/texture_maker/README.md); in tools/: uv run texture_maker
uv run --project tools python -m unittest discover -s tools   # the Python tools' tests
```

## The world lab

`cargo run --release -p atlas-lab [-- FILE]` opens `assets/world/generation.yaml`, or another file, in a window that runs the
game's generator (`crates/lab`). Nothing is written until you press Save; a file changed on disk is read again by itself,
unless you have changes of your own. The game then takes it with `--generation FILE`.

- **Left:** every value of the file, and the noise layers. A name in yellow differs from the file; ⟲ is the default.
  A layer's **curve** starts from a preset button; drag its points, double click for a new one, right click to take one
  out. Behind it: how much of the map has each noise value, and how steep the layer is there. **Alone** shows that layer
  only, everywhere, on flat land without hills or mountains; it is never saved.
- **Before (B):** hold B, or the button at the top, for the map and cut of the values in the file at the same place.
- **True scale** (by the cut): a unit up as long as one across.
- **Middle:** the map. Drag to move, wheel to zoom, drag with the right button for the line of the cut under it.
- **Right:** which biomes can meet and which do (click a pair to go to such a place), the square of heat and moisture
  (click to go to such a climate), and the materials, saved to `materials.yaml` by a button of their own.

For a picture without a hand: `-- --shot x.png --pair savanna,desert`, with `--page`, `--show`, `--at X,Z`, `--scale`,
`--seed`, `--size WxH`, `--alone NAME`, `--before`, `--true-scale` (`-- --help` lists them).

## Scripted runs

```bash
atlas --screenshot /tmp/x.png --view 60,100,85,22,48,30 # screenshot after 6 s (--screenshot-after) and exit
atlas --dig "160,21,145,6"                  # dig spheres (world coordinates, anywhere) before starting, to see exposed ground
atlas --fly 60,25[,vy]                      # camera and focus glide (units/s; vy climbs, to cross height bands) so the window follows; logs frames over 50 ms
atlas --screenshot-frames 30 --screenshot-move 0.05,0,0,0,0,0 # with --screenshot and --view: 30 consecutive frames (x_000.png...), camera moving per frame: for flicker/stepping checks
atlas --press "F6@2,F9@3,W@4-8"             # scripted key presses (F1 F3 F4 F5 F6 F7 F8 F9 C E R Q W A S D Space Shift 1-8) at those seconds; from-to holds; E/R/Q aim at the screen centre
atlas --command "trees off;culling off"     # dev console commands (`dev/console.rs`: trees, culling, shadows, debug, draw, tp, speed, where, probe), run once the world is ready
atlas --command "freeze at x y z;freeze chunks;draw off" # the culling frozen at an eye (`src/visibility/probe.rs`, F4), its lines (chunks, sight, all, none), and no meshes
atlas --draw faces|wire                     # start in a debug draw mode (F7 cycles normal → faces → wire): faces = every drawn triangle of terrain/trees/cards a flat colour hashed from its ID (primitive index + provoking vertex or node); wire = only the edges of drawn triangles, the faces not drawn (`render/draw.rs`)
atlas --debug                               # start with the F1 debug page open (view to reproduce, frame and GPU pass times with --gpu-times); the user's screenshots carry it
```

## Saves

```bash
atlas --save /tmp/w                         # slot 1's world folder (default data/saves/world; slots 2-4 add -2..-4; F6 slot, F5 save, F9 load; exit saves, start loads slot 1); a file, w.bvs, means the old layout with w.regions/ beside it; screenshot runs ignore saves unless it is given
atlas --fresh                               # a new world: neither loads nor saves on exit
atlas --data /tmp/d                         # saves and config in another folder: a whole other player, who doesn't get the saves from saves/ either (docs/memory/saves.md)
scripts/reset_world.sh [--all]               # delete the saved world (slot 1, or every slot and the .unloaded copies) so the next start generates it; takes the game's --data and --save; never touches the old saves/; refuses while the game runs
```

## Comparing features on and off

```bash
atlas --gpu-culling                         # Bevy's GPU occlusion culling on the camera (slower here; for comparison); screenshot runs log the frame time
atlas --all-chunks                          # build and keep every chunk, in sight or not, to compare (with --command "culling off" to draw them all)
atlas --tree-cards off                      # far trees as meshes, not impostor cards (docs/design/far-trees.md)
atlas --tree-fade 20                        # tree crossfade seconds (default 0.4): long, to see the dither
atlas --experiment sightlog                 # log every pass of the culling's lines, and what is wanted and not built yet (docs/memory/culling.md)
atlas --experiment lit                      # the old lighting (it is off: docs/memory/rendering.md)
atlas --experiment noshadows,notrees        # GPU cost experiments: fullshadows (3 cascades, 2048 map) noshadows noprepass notrees nopatches (open seams), terrain shader (what is left without: `docs/research/terrain-texturing.md`) flatterrain (no texturing) leastterrain (one sample of the triangle's material) oneterrain (one sample) bareterrain (one colour, no fog), bandterrain (red where a texture is blended from two sides); nobc (textures as on a graphics card without BC7); nofarcache (far chunks neither read from `data/cache/far` nor saved)
```

## Measuring

```bash
scripts/setup_tracy.sh                           # once: the official Tracy 0.15.0 Linux release into tools/bin (must match Bevy 0.20's tracy-client); then tools/bin/tracy-capture -o x.tracy -f -s 30 & (before the game), tools/bin/tracy-csvexport x.tracy (-u zones, -m messages, -p plots, -g GPU), tools/bin/tracy x.tracy (GUI)
atlas --vsync off                           # present without vsync: real frame cost even when the screen is blanked (also 1 fps otherwise)
atlas --gpu-times                           # GPU time per render pass, logged at a screenshot run's shot (vary ±30% run to run on this laptop GPU: compare the best of 3)
atlas --frame-log /tmp/f.csv                # every frame to a CSV: frame, t_s, frame_ms (real, uncapped), building (node builds in flight), playing
atlas --chunk-log /tmp/c.txt                # what happens to every chunk, and when (wanted, asked for, built, in place, drawn: `src/terrain/stream/log.rs`); `chunk_speed -- late` reads it
atlas --record dir                          # record the whole run (F8 records in any run, to recordings/<UTC date-time>/): frames.csv (the frame log's columns + memory, camera, counts, work in flight, keys), events.csv (window moves, saves/loads, remesh batches, keys, camera jumps), hitches.txt, meta.txt, threads.csv (run and runqueue wait per thread, 250 ms); frames also carry getrusage CPU/switches/faults (os_ms is the main thread's interval: frame_ms is the render thread's) and an nvidia-smi sidecar's GPU use, clocks, temperature, throttle reasons; `dev/record.rs`, `dev::record::event` adds an event; with --features profile the slowest systems too; --hitch-ms (33) sets what a hitch is
atlas --replay dir                          # play a recording back (`dev/replay.rs`): its camera path, E/R holds and action keys, on a fresh world, window built where it starts; exits at its end; with --record the replay is recorded too (F8 recordings miss what came before them)
scripts/record_report.py dir                # a recording's report: percentiles, bursts, memory trend, what hitch frames share (lift), systems in them, CPU, GPU and thread-pool sections, worst frames with events; writes dir/report.txt and an HTML chart page (dir/report.html)
atlas --default-pools                       # Bevy's own threading instead of main.rs's, to compare: its pools (async compute at most 4; ours async 60%, IO 2, compute the rest), and each schedule's systems spread over threads (ours one thread a schedule: a third faster)
atlas --fps-cap 0                           # frame-rate cap (sleep at frame end; default 80, `dev::config::FPS_CAP`, the user's choice): with GPU headroom the hitch bursts stop (docs/research/frame-pacing.md); 0 runs flat out
atlas --build-threads 8                     # async compute pool size (default 60% of threads; IO 2, compute the rest)
atlas --frame-latency 1                     # frames the GPU may queue (wgpu desired_maximum_frame_latency, 1-3; Bevy's default 2)
scripts/perf.py run [--setup a --setup b:VAR=1+features=x+bin=path] [--replay DIR] [--tracy]   # runs under fixed conditions (X11, novsync, no cap, fresh, cage, GPU cooled), alternating, recorded to bench/<label>/; medians + bootstrap intervals vs the first setup (summary.txt/.json); `compare bench/x [--json]` again
scripts/perf.py bench --setup before:rev=HEAD~1 --setup after   # the microbenchmarks per build, compared (rev= builds a commit in bench/.trees into bench/.target, never target/: cargo would take the other checkout's artifacts as this tree's)
scripts/tracy_report.py x.tracy [--json]     # a capture frame by frame: extract wait (main waits for render), render_system (GPU wait), spans, GPU passes, what ran in each hitch frame
scripts/fps_bench.py --setup a:VAR=1 --setup b   # 5 flights per setup (25 s, 60 u/s), alternating; throttled runs redone; table + hitch bursts; logs in bench/<label>/ (gitignored); --analyze DIR, --hitches CSV
scripts/gpu_summary.py bench/x/*.csv         # GPU time per pass from frame logs taken with --gpu-times
```
