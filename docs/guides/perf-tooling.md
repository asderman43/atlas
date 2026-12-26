---
status: current
updated: 2026-12-26
code: [crates/perf, scripts/perf.py, scripts/tracy_report.py, scripts/record_report.py, src/dev/record.rs, src/dev/replay.rs]
---

# Performance tooling

Agreed with the user on 2026-12-12. The goal: performance can be measured and
bottlenecks found **unattended and reproducibly** (Claude runs it and reads
the results), and **in normal play** (the user presses F8 when something
stutters). Nothing here changes what the game does; the instrumented builds
are separate Cargo features.

## Pieces

| Piece | Where | Build | What it answers |
|---|---|---|---|
| Recorder | `src/dev/record.rs` | every build; F8 or `--record dir` | *When* frames hitch and *what the game was doing*: frame rows (memory, camera, streaming work, work in flight, keys), events, hitch reports. |
| Report | `scripts/record_report.py` | Python, stdlib | Percentiles, bursts, memory trend, what hitch frames share (lift), worst frames with events, an HTML chart page. |
| Tracy | `--features tracy` | Bevy's `trace_tracy` + `tracy-client` | *Where the time went*: a timeline of every thread, every system, render pass and GPU pass, the game's own task spans, frame marks, the recorder's events as messages, its counters as plots. |
| Tracy memory | `--features tracy_memory` | the above, mimalloc wrapped in `ProfiledAllocator` | Every allocation and free, by zone. Slower. |
| Tracy tools | `scripts/setup_tracy.sh` → `tools/bin/` | the official Linux release of Tracy 0.15.0, downloaded and checked against GitHub's digest (nothing compiled) | `tracy-capture` records without a GUI; `tracy-csvexport` turns a capture into CSV (zones, `-u` each zone, `-m` messages, `-p` plots, `-g` GPU zones), which scripts read; `tracy` is the GUI for the user. |
| OS and GPU counters | `crates/perf` (pure) | read by the recorder | Context switches (involuntary: the CPU was contended), page faults (major: swapping), CPU time per thread, allocations per frame (`--features perf`), and from an `nvidia-smi` sidecar GPU use, VRAM, clocks, temperature, throttle reasons. |
| Replay | `crates/perf` format, `src/dev/` hooks | every build | A recording's camera path and key presses played back, so a real session becomes a repeatable scenario. |
| Runner | `scripts/perf.py` | Python | Scenarios (a flight, or a replay) run under fixed conditions; setups and builds compared with statistics; JSON for Claude, text for the user. |
| Tracy analyser | `scripts/tracy_report.py` | Python | A capture frame by frame: which thread waited for which, what ran in each hitch frame, GPU passes. |
| Microbenchmarks | `examples/isosurface_bench.rs --json=path`, `perf.py bench` | release | Mesher, generator, LOD, culling without the GPU's noise; builds and commits compared. |

Two columns of a recording mean something else since Bevy 0.20, so don't compare them with
older ones: `entities` counts Bevy's own too (resources are entities), and `meshes` counts every
mesh in use (one on the GPU only used to leave the list once it was uploaded; now it stays, emptied).

## Spans

The game marks its own work with `dev::span!("name")` (compiled only with
`profile` or `tracy`): the phases of a node build (generate, mesh, outlines,
foliage, sky light, occlusion, packing), edit remeshes, the window build,
chunk compression, the culling pass, a save's compression and writing. The
pure crates stay without `tracing`; the spans are where the game calls them.

## Running conditions (`scripts/perf.py`)

Every run: X11 (`WAYLAND_DISPLAY=`), no vsync, no frame cap, a fresh world
(`--fresh`), a fixed window size, in a 3 GB memory cage, warm-up frames
left out. Setups alternate run by run; before each run the GPU cools below a
set temperature; runs that were throttled (frames near 1 s, clocks dropped)
are redone. Each build is copied to its own binary, so a comparison measures
exactly those. A comparison reports medians with a bootstrap interval and
says when a difference is within noise (the laptop's GPU varies ±30% run to
run).

Benchmark runs open a game window and use the GPU for minutes: Claude keeps
them short unless the user has said the machine is free.

## Steps

1. Tracy features, task spans, Tracy messages and plots, `tools/` setup,
   `crates/perf` with the counting allocator.
2. OS and GPU counters in the recorder (done, below).
3. Replay, `scripts/perf.py`, a Tracy capture analyser
   (`scripts/tracy_report.py`) (done, below).
4. Microbenchmark JSON, `perf.py bench` (done, below).

## Replay (step 3)

`--replay dir` plays a recording back (`src/dev/replay.rs`, the format
`atlas_perf::replay`): the recording's `frames.csv` itself, read by its
header. Recordings carry `cam_yaw`, `cam_pitch` and `held` (E and R, which
act while held) for it. The replay starts a fresh world (it implies
`--fresh`: no load, no save) with the start-up window where the path
starts, sets the camera from the path each frame (interpolated between the
recorded frames, yaw the short way round; the noclip camera is off), holds
E and R as recorded and presses Q, C, F1, F5, F6, F9 and 1-8 when they were
pressed, through the same scripted-key system as `--press`. Movement
keys aren't replayed (the path is), nor F8. At the path's end the game
exits (a screenshot run ends it instead).

Checked: a scripted session (fly, climb, dig 1.5 s, torch, build, pick a
material) replayed with a recording of its own: the camera within 0.7
units of the original at the same time (one frame's motion), the same keys
at the same times, E/R held the same 168 frames, the same 9 edit bricks;
the last screenshots differ in 0.5% of pixels (streaming state).

A recording started with F8 mid-session holds only what came after: edits
made before it aren't in the replay's fresh world, and the window starts
where the recording did, without the session's history.

## Runner (step 3): `scripts/perf.py`

```bash
scripts/perf.py run                                              # 5 flights of the current code
scripts/perf.py run --label x --setup base --setup b:ATLAS_EXP=noshadows
scripts/perf.py run --setup old:bin=bench/old-atlas --setup new  # two builds
scripts/perf.py run --setup plain --setup p:features=perf        # built with features
scripts/perf.py run --replay recordings/<dir> --runs 3           # a recorded session
scripts/perf.py run --setup t:features=tracy --tracy --runs 1    # + a Tracy capture and its breakdown
scripts/perf.py compare bench/x [--json]                         # summarise again
```

Each setup's binary is built or copied into `bench/<label>/bin/` before the
first run. Runs follow the running conditions above (X11, no vsync, no
frame cap unless `--cap`, fresh world, 6 GB cage, cooled to `--cool` °C),
alternate between setups, and are recorded (`bench/<label>/<setup>-<n>/`,
each with its `report.txt`); a run the compositor or GPU heat throttled is
done again. The summary (`summary.txt`, `summary.json`) gives each setup the
median over its runs of fps, p50/p95/p99/p99.9, worst, frames over 33 ms,
hitch bursts, start-up, CPU cores busy, GPU busy, clock and temperature,
allocations, memory, and against the first setup the difference of medians
with a 95% bootstrap interval over runs: better / worse / within noise.
Runs are the unit (frames in a run aren't independent); under 3 runs it
says the intervals are rough. `fps_bench.py` stays for its old logs.

First use (2 runs each, 10 s): shadows off against on: +15% fps, p50 −14%
(both outside the noise), p99 and worst within noise.

## Tracy analyser (step 3): `scripts/tracy_report.py`

`scripts/tracy_report.py capture.tracy` (perf.py `--tracy` runs it into
`<run>.tracy.txt`) reads the capture through `tracy-csvexport`
(tab-separated: zone names hold commas, which it doesn't quote). Frames are
the main thread's `update` zones, counted from 20 after the recorder's
`state: Playing` message. It prints frame-time percentiles, how much of a
frame the main thread spends in extract (waiting there for the render
thread: pipelined rendering), the render thread's frame and its
`render_system` (submit + wait for the GPU), the busiest zones, the game's
spans (count, mean, p95, max), the GPU passes, and for each hitch frame the
main thread's update and extract, what ran on the main, render and pool
threads, the GPU passes and the messages round it; then the zones hitch
frames have much more of than ordinary ones. `--json` for scripts.

First finding (two 8 s flights, no frame cap): every hitch frame (28-39 ms
against p50 6.9) is the GPU: `main_opaque_pass_3d` takes 32-74 ms in them
against a 4.4 ms mean; the render thread waits in `present_frames`, the main
thread in extract; no CPU work stands out. Not yet investigated.

## Microbenchmarks (step 4): `perf.py bench`

`isosurface_bench --json=path` writes every timing it prints (mesher on test
maps and window chunks, the window's generation and meshing, node generation
and meshing by level, LOD selection, the whole view, culling, the window
move; a section's alone with `culling`, `bands`, `foliage`) as
`{"metrics": {name: ms}}`. `scripts/perf.py bench --setup a --setup b`
builds it per setup, runs the builds alternately (`--runs`, 5) and compares
every timing as `run` does: faster / slower / within noise against the
first setup. No GPU, no window: CPU work only, quick (~7 s a run).

Setups can name a commit: `--setup before:rev=HEAD~1 --setup after` (in
`run` too). The commit is checked out in a worktree under `bench/.trees`
and built into `bench/.target`, never into this tree's `target/`: cargo
hashes workspace crates by their path *in the workspace*, so another
checkout's build lands on the same artifacts, and this tree's older sources
then pass for fresh (found the hard way: a `cargo run` here would have run
the other commit's code). The first commit build compiles Bevy in
`bench/.target` (minutes, a few GB); later ones only the workspace. The
worktree's sources are touched before each build, and the binary is taken
from cargo's artifact messages.

A/A check (HEAD built as a commit against the same code in this tree, 3
runs each): 34 of 35 timings within noise, one "slower" (+5.2%): with ~35
timings at 95%, one or two cross by chance, and the summary says so. Trust a
change that repeats, or related timings moving together. Run to run the
timings vary a few percent (up to ~9% on node generation).

## Tracy versions

The tools must speak the game's protocol exactly. Bevy 0.20
links `tracy-client` 0.19 → `tracy-client-sys` 0.31 → Tracy **0.15.0**
(protocol 83); tools set up for Bevy 0.16 (Tracy 0.14.0) can't connect, so run
`scripts/setup_tracy.sh` again. A newer GUI opens older capture files, but can't connect live to an older
client. After a Bevy upgrade, change `VERSION` and `SHA256` in
`scripts/setup_tracy.sh`, and `tracy-client` in `Cargo.toml`.

Systems have names in a trace only with Bevy's `debug` feature. `trace_tracy` brings
it; plain `trace` doesn't, so our `profile` feature asks for both.

## Using it

```bash
scripts/setup_tracy.sh                                   # once: tools/bin/
tools/bin/tracy-capture -o run.tracy -f -s 30 &          # waits for the game, records 30 s
cargo run --release --features tracy                     # connects on start
tools/bin/tracy run.tracy                                # the GUI (or start it first: live)
tools/bin/tracy-csvexport run.tracy                      # per zone: total, count, mean, min, max
```

With `kernel.perf_event_paranoid` at 1 or less (`sudo sysctl
kernel.perf_event_paranoid=1`; it goes back to 4 at a reboot), Tracy also
samples call stacks and records context switches: the GUI shows the hot
functions inside a zone and when threads were off the CPU.

The first capture (a 17.7 s flight with a save and a dig, 1.5 M zones, 73 MB)
showed the node build's phases: buffer (generation) 12 ms mean, skirts and
occlusion 5.3 ms each, packing 4.6 ms, mesh 2.8 ms, sky light 1.5 ms; level-0
builds 39 ms mean; the culling pass 7.3 ms; edit remeshes 13.7 ms.

## OS and GPU counters (step 2)

Every recording (`--record`, F8) now also carries, per frame in
`frames.csv`:

- `os_ms, cpu_ms, sys_ms, vol_cs, invol_cs, minor_faults, major_faults`:
  `getrusage(RUSAGE_SELF)` deltas between this frame's read and the last
  (`atlas_perf::os::usage`). `os_ms` is that interval on the main thread:
  `frame_ms` is `Time<Real>`'s delta, which with pipelined rendering comes
  from the render thread's presents and jitters against it (pairs of ~2 ms
  and ~23 ms frames under the 80 fps cap), so CPU use is `cpu_ms / os_ms`.
  Involuntary switches mean a thread was runnable and lost its core; major
  faults are pages read from disk (swap).
- `allocs, frees, alloc_mb, heap_mb` with `--features perf`.
- `gpu_util, vram_mb, gpu_c, gpu_mhz, gpu_mem_mhz, gpu_w, gpu_pstate,
  gpu_reasons`: the last sample of an `nvidia-smi` sidecar
  (`atlas_perf::gpu::GpuMonitor`, every 200 ms, killed when the recording
  stops). `gpu_reasons` is NVML's clock-event mask: idle, app clocks, power
  cap, hw slowdown, sw/hw thermal, power brake, display clocks. Empty
  columns when there is no NVIDIA GPU.

`threads.csv` holds, every 250 ms, each thread's running time, time waiting
runnable (runqueue) and timeslices from `/proc/self/task/*/schedstat`
(`atlas_perf::os::ThreadSampler`, a thread of its own). Linux keeps 15 bytes
of a name: "Async Compute T", "Compute Task Po", "IO Task Pool (0"; the
report groups them by pool. Hitch blocks in `hitches.txt` get a CPU line and
a GPU line (with the reasons named).

`scripts/record_report.py` adds a CPU section (cores busy, kernel share,
switches and faults per second in hitch and other frames, allocations per
frame), a GPU section (busy, clocks, temperature, power, VRAM, what held the
clocks back; it warns on thermal or power throttling: rerun cooled), a
threads section (cores busy and runqueue wait per pool, overall and in the
samples overlapping hitches; a pool waiting for cores in hitches is
marked), lift tests for high CPU, involuntary switches, major faults, many
allocations, GPU busy, GPU clock dropped and throttling, and charts of CPU
cores busy, GPU busy and temperature, and GPU clock.

A 12 s flight (60 u/s, `--features perf`, 80 fps cap): 4.2 of 16 cores busy
(async compute pool 3.6 of them, compute pool 0.4, main 0.2), runqueue wait
near 0: the CPU is not contended. ~27 000 voluntary switches/s (pool threads
parking and waking), ~3 900 allocations per frame (p99 26 000). GPU 72% busy
(p95 86) at ~1690 MHz, 54-66 °C, 17-44 W, at its power cap in 86% of frames
(the laptop GPU's normal limit under load; the report treats only thermal,
hardware-slowdown and power-brake reasons as throttling).

**Trap:** a binary started directly (`target/release/atlas`) used to look
for `assets/` beside itself and draw no terrain at all (sky only), with
nothing but a "Path not found" warning; `lib.rs` `asset_path` now falls
back to the repository's `assets`. The first numbers above were taken that
way and were wrong (GPU 34% busy at 990 MHz).
