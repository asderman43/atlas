# Performance tooling

Agreed with the user on 2026-12-12. The goal: performance can be measured and
bottlenecks found **unattended and reproducibly** (Claude runs it and reads
the results), and **in normal play** (the user presses F8 when something
stutters). Nothing here changes what the game does; the instrumented builds
are separate Cargo features.

## Pieces

| Piece | Where | Build | What it answers |
|---|---|---|---|
| Recorder | `src/dev/record.rs` | every build; F8 or `ATLAS_RECORD=dir` | *When* frames hitch and *what the game was doing*: frame rows (memory, camera, streaming work, work in flight, keys), events, hitch reports. |
| Report | `scripts/record_report.py` | Python, stdlib | Percentiles, bursts, memory trend, what hitch frames share (lift), worst frames with events, an HTML chart page. |
| Tracy | `--features tracy` | Bevy's `trace_tracy` + `tracy-client` | *Where the time went*: a timeline of every thread, every system, render pass and GPU pass, the game's own task spans, frame marks, the recorder's events as messages, its counters as plots. |
| Tracy memory | `--features tracy_memory` | the above, mimalloc wrapped in `ProfiledAllocator` | Every allocation and free, by zone. Slower. |
| Tracy tools | `scripts/setup_tracy.sh` → `tools/bin/` | the official Linux release of Tracy 0.14.0, downloaded and checked against GitHub's digest (nothing compiled) | `tracy-capture` records without a GUI; `tracy-csvexport` turns a capture into CSV (zones, `-u` each zone, `-m` messages, `-p` plots, `-g` GPU zones), which scripts read; `tracy` is the GUI for the user. |
| OS and GPU counters | `crates/perf` (pure) | read by the recorder | Context switches (involuntary: the CPU was contended), page faults (major: swapping), CPU time per thread, allocations per frame (`--features perf`), and from an `nvidia-smi` sidecar GPU use, VRAM, clocks, temperature, throttle reasons. |
| Replay | `crates/perf` format, `src/dev/` hooks | every build | A recording's camera path and key presses played back, so a real session becomes a repeatable scenario. |
| Runner | `scripts/perf.py` | Python | Scenarios run under fixed conditions; builds compared with statistics; JSON for Claude, HTML for the user. |
| Microbenchmarks | `examples/isosurface_bench.rs --json` | release | Mesher, generator, LOD, culling without the GPU's noise. |

## Spans

The game marks its own work with `dev::span!("name")` (compiled only with
`profile` or `tracy`): the phases of a node build (generate, mesh, skirts,
foliage, sky light, occlusion, packing), edit remeshes, the window build,
chunk compression, the culling pass, a save's compression and writing. The
pure crates stay without `tracing`; the spans are where the game calls them.

## Running conditions (`scripts/perf.py`)

Every run: X11 (`WAYLAND_DISPLAY=`), no vsync, no frame cap, a fresh world
(`ATLAS_FRESH`), a fixed window size, in a 3 GB memory cage, warm-up frames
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
2. OS and GPU counters in the recorder.
3. Replay, `scripts/perf.py`, a Tracy capture analyser (`tracy-csvexport` →
   per-frame thread breakdown of the hitch frames).
4. Microbenchmark JSON in `perf.py compare`.

## Tracy versions

The tools must speak the game's protocol exactly. Bevy 0.16 (also 0.17–0.19)
links `tracy-client` 0.18 → `tracy-client-sys` 0.29 → Tracy **0.14.0**
(protocol 82); Bevy 0.20 moves to `tracy-client` 0.19 → Tracy 0.15 (protocol
83). A newer GUI opens older capture files, but can't connect live to an older
client. After a Bevy upgrade, change `VERSION` and `SHA256` in
`scripts/setup_tracy.sh`.

## Using it

```bash
scripts/setup_tracy.sh                                   # once: tools/bin/
tools/bin/tracy-capture -o run.tracy -f -s 30 &          # waits for the game, records 30 s
cargo run --release --features tracy                     # connects on start
tools/bin/tracy run.tracy                                # the GUI (or start it first: live)
tools/bin/tracy-csvexport run.tracy                      # per zone: total, count, mean, min, max
```

With `kernel.perf_event_paranoid` at 1 or less (`sudo sysctl
kernel.perf_event_paranoid=1`; it is 1 on this machine now), Tracy also
samples call stacks and records context switches: the GUI shows the hot
functions inside a zone and when threads were off the CPU.

The first capture (a 17.7 s flight with a save and a dig, 1.5 M zones, 73 MB)
showed the node build's phases: buffer (generation) 12 ms mean, skirts and
occlusion 5.3 ms each, packing 4.6 ms, mesh 2.8 ms, sky light 1.5 ms; level-0
builds 39 ms mean; the culling pass 7.3 ms; edit remeshes 13.7 ms.
