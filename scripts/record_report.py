#!/usr/bin/env python3
"""Report on a recording (ATLAS_RECORD=dir, or F8 in the game: src/dev/record.rs).

    scripts/record_report.py recordings/2026-12-12_14-03-09
    scripts/record_report.py DIR --hitch-ms 25 --top 30
    scripts/record_report.py DIR --no-html

Prints (and writes to DIR/report.txt): frame-time percentiles, hitches and
hitch bursts, memory over time and its growth (leaks), what hitch frames
have in common (window moves, saves, edit remeshes, installs...) against
ordinary frames, the systems that took the time in them (recorded with
--features profile), the process's CPU use, context switches and page
faults (getrusage), the GPU's state (nvidia-smi: use, clocks, temperature,
why clocks were held back), the threads' running and runqueue-wait time
(threads.csv) in hitches against the rest, and the worst frames with the
events around them.
Writes DIR/report.html: frame time, memory, streaming work, CPU and GPU
against time, events marked; wheel zooms, drag pans, hover shows a frame.
Standard library only.
"""

import argparse
import bisect
import csv
import json
import re
import statistics
import sys
from collections import defaultdict
from pathlib import Path

TEXT = ("top_systems", "gpu_passes", "keys", "gpu_reasons")
SKIP = 20  # frames after the world is playing: still settling


def load_frames(path):
    rows = []
    for r in csv.DictReader(open(path)):
        for k, v in r.items():
            if k not in TEXT:
                try:
                    r[k] = float(v)
                except (TypeError, ValueError):
                    r[k] = float("nan")
        rows.append(r)
    return rows


def load_events(path):
    if not path.exists():
        return []
    out = []
    for r in csv.DictReader(open(path)):
        r["frame"] = int(r["frame"])
        r["t_s"] = float(r["t_s"])
        out.append(r)
    return out


def load_threads(path):
    if not path.exists():
        return []
    out = []
    for r in csv.DictReader(open(path)):
        try:
            out.append({"t": float(r["t_s"]), "span": float(r["span_ms"]), "name": thread_group(r["name"]),
                        "run": float(r["run_ms"]), "wait": float(r["wait_ms"])})
        except (KeyError, ValueError):
            pass
    return out


def thread_group(name):
    """Pool threads by pool: Linux keeps 15 bytes of a name ("Async Compute T", "IO Task Pool (0")."""
    name = re.sub(r"\s*\(\d*\)?$", "", name).strip() or "?"
    return POOLS.get(name, name)


POOLS = {"Async Compute T": "async compute pool", "Compute Task Po": "compute pool", "IO Task Pool": "io pool",
         "atlas": "main (atlas)"}


def has(rows, col):
    return any(r.get(col) == r.get(col) for r in rows)


REASONS = {0x1: "idle", 0x2: "app clocks", 0x4: "power cap", 0x8: "hw slowdown", 0x10: "sync boost",
           0x20: "sw thermal", 0x40: "hw thermal", 0x80: "power brake", 0x100: "display clocks"}
# Held back by heat or a hardware/power-brake signal: a degraded run. The
# power cap (0x4) is the laptop GPU's normal limit under load: not a fault.
THROTTLE = 0x8 | 0x20 | 0x40 | 0x80
POWER_CAP = 0x4


def reasons(r):
    v = r.get("gpu_reasons")
    try:
        return int(v, 16) if isinstance(v, str) and v else 0
    except ValueError:
        return 0


def quantile(sorted_values, f):
    return sorted_values[min(len(sorted_values) - 1, int(f * len(sorted_values)))]


def slope_per_min(ts, ys):
    """Least-squares slope, units per minute."""
    if len(ts) < 2:
        return 0.0
    mt, my = statistics.fmean(ts), statistics.fmean(ys)
    var = sum((t - mt) ** 2 for t in ts)
    if var == 0:
        return 0.0
    return 60 * sum((t - mt) * (y - my) for t, y in zip(ts, ys)) / var


def parse_systems(top):
    """'12.3 a::b; 4.5 c' -> [(12.3, 'a::b'), (4.5, 'c')]"""
    out = []
    for part in (top or "").split(";"):
        part = part.strip()
        if not part:
            continue
        ms, _, name = part.partition(" ")
        try:
            out.append((float(ms), name))
        except ValueError:
            pass
    return out


def hints(r, hitch_ms):
    h = []
    if r.get("window_moved") == 1:
        h.append(f"window swapped ({r['window_ms']:.1f} ms)")
    elif r.get("window_moving") == 1:
        h.append("window building")
    if r.get("saving") == 1:
        h.append("saving")
    if r.get("remeshing") == 1:
        h.append("edit remesh")
    if r.get("installed", 0) > 0:
        h.append(f"{int(r['installed'])} installed ({int(r['installed_tris']) // 1000} k tris, {r['install_ms']:.1f} ms)")
    if r.get("despawned", 0) > 20:
        h.append(f"{int(r['despawned'])} despawned")
    if r.get("cull_changes", 0) > 50:
        h.append(f"{int(r['cull_changes'])} culling changes")
    stream = r.get("select_ms", 0) + r.get("queue_ms", 0) + r.get("swap_ms", 0)
    if stream > 2:
        h.append(f"streaming {stream:.1f} ms")
    if r.get("invol_cs", 0) > 200:
        h.append(f"{int(r['invol_cs'])} involuntary switches")
    if r.get("major_faults", 0) > 0:
        h.append(f"{int(r['major_faults'])} major faults")
    if reasons(r) & THROTTLE:
        h.append("GPU throttled: " + ", ".join(n for b, n in REASONS.items() if reasons(r) & b & THROTTLE))
    if r.get("keys"):
        h.append("keys " + r["keys"])
    return h


STRIDE = 60  # a level-0 chunk's side in world units (CHUNK_UNITS, world/terrain.rs)


def when(p, play, hitches, events):
    """When hitches happen: periodic in time, in distance flown, at chunk
    crossings, near window moves; each against all frames as a baseline."""
    p("")
    p("== When hitches happen ==")
    ts = [r["t_s"] for r in hitches]
    gaps = sorted(b - a for a, b in zip(ts, ts[1:]))
    p(f"seconds between hitches: median {statistics.median(gaps):.2f}, p10 {quantile(gaps, .1):.2f}, p90 {quantile(gaps, .9):.2f}"
      + (f"  (fairly regular: p90/p10 = {quantile(gaps, .9) / max(quantile(gaps, .1), 1e-6):.1f})" if quantile(gaps, .9) < 3 * quantile(gaps, .1) else "  (irregular)"))
    # Distance flown between hitches.
    dist, total, last = {}, 0.0, None
    for r in play:
        pos = (r["cam_x"], r["cam_y"], r["cam_z"])
        if last and all(v == v for v in pos + last):
            total += sum((a - b) ** 2 for a, b in zip(pos, last)) ** 0.5
        last = pos
        dist[r["frame"]] = total
    dd = sorted(dist[b["frame"]] - dist[a["frame"]] for a, b in zip(hitches, hitches[1:]))
    if total > 50:
        p(f"units flown between hitches: median {statistics.median(dd):.0f}, p10 {quantile(dd, .1):.0f}, p90 {quantile(dd, .9):.0f} (chunk stride {STRIDE}; {total:.0f} units in all)")
        # Where in its chunk the camera is: hitches at crossings bunch near 0 / 60.
        def edge(r):
            return min(min(v % STRIDE, STRIDE - v % STRIDE) for v in (r["cam_x"], r["cam_z"]) if v == v)
        near = lambda rows: sum(edge(r) < 3 for r in rows) / len(rows)
        p(f"camera within 3 units of a chunk face (x or z): {100 * near(hitches):.0f}% of hitches, {100 * near(play):.0f}% of all frames")
    win = sorted(e["t_s"] for e in events if e["kind"] == "window")
    if win:
        def since(t):
            i = bisect.bisect_right(win, t) - 1
            return t - win[i] if i >= 0 else float("inf")
        within = lambda rows, s: sum(since(r["t_s"]) <= s for r in rows) / len(rows)
        p(f"within 0.5 s after a window event: {100 * within(hitches, .5):.0f}% of hitches, {100 * within(play, .5):.0f}% of all frames; "
          f"within 0.1 s: {100 * within(hitches, .1):.0f}% vs {100 * within(play, .1):.0f}%")


def analyse(dir_, hitch_ms, top_n):
    frames = load_frames(dir_ / "frames.csv")
    events = load_events(dir_ / "events.csv")
    out = []
    p = out.append
    if not frames:
        return "no frames recorded", frames, events
    i0 = next((i for i, r in enumerate(frames) if r["playing"] == 1), None)
    if i0 is None:
        p(f"{len(frames)} frames, none playing (still loading)")
        play = []
    else:
        play = frames[i0 + SKIP:] or frames[i0:]
        p(f"recording: {len(frames)} frames over {frames[-1]['t_s'] - frames[0]['t_s']:.1f} s; playing from frame {int(frames[i0]['frame'])} ({frames[i0]['t_s']:.1f} s); first {SKIP} playing frames left out")
    if play:
        ms = [r["frame_ms"] for r in play]
        s = sorted(ms)
        p("")
        p("== Frame time ==")
        p(f"{len(ms)} frames, {1000 * len(ms) / sum(ms):.1f} fps average")
        p(f"p50 {quantile(s, .5):.2f}  p95 {quantile(s, .95):.2f}  p99 {quantile(s, .99):.2f}  p99.9 {quantile(s, .999):.2f}  worst {s[-1]:.1f} ms")
        over = lambda x: sum(v > x for v in ms)
        p(f"over {hitch_ms:g} ms: {over(hitch_ms)}   over 50: {over(50)}   over 100: {over(100)}   over 250: {over(250)}")
        bursts, run, longest = [], 0, 0
        for i, v in enumerate(ms + [0.0]):
            if v > hitch_ms:
                run += 1
            else:
                if run >= 3:
                    bursts.append((i - run, run))
                longest = max(longest, run)
                run = 0
        p(f"hitch bursts (3+ in a row): {len(bursts)}, longest run {longest}")
        for start, n in bursts[:10]:
            r = play[start]
            p(f"  from frame {int(r['frame'])} at {r['t_s']:.2f} s: {n} frames, {sum(ms[start:start + n]):.0f} ms")
        # Spikes against the frames round them: a 30 ms frame among 12s is felt.
        spikes = 0
        for i in range(len(ms)):
            around = ms[max(0, i - 30):i] + ms[i + 1:i + 31]
            if around and ms[i] > 2.5 * statistics.median(around) and ms[i] > 16:
                spikes += 1
        p(f"spikes (over 2.5x the median of the 60 frames round them, and over 16 ms): {spikes}")
        if sum(r["frame_ms"] > 500 for r in play) > len(play) * 0.3:
            p("NOTE: most frames take ~1 s: the compositor throttled a window it wasn't showing. Record with the window visible, WAYLAND_DISPLAY= (X11) or ATLAS_NOVSYNC=1.")

        p("")
        p("== Memory ==")
        mem = [(r["t_s"], r["rss_mb"]) for r in play if r["rss_mb"] == r["rss_mb"]]
        if mem:
            ts, ys = zip(*mem)
            rate = slope_per_min(ts, ys)
            p(f"resident {ys[0]:.0f} MB -> {ys[-1]:.0f} MB (lowest {min(ys):.0f}, highest {max(ys):.0f}; process peak {play[-1]['peak_rss_mb']:.0f})")
            p(f"trend {rate:+.1f} MB/min over {ts[-1] - ts[0]:.0f} s" + ("   <- growing: a leak, or caches still filling (column cache ~14 MB, ready saves up to 256 MB)" if rate > 10 and ts[-1] - ts[0] > 60 else ""))
            jumps, last = [], -1e9
            for i in range(10, len(play)):
                d = play[i]["rss_mb"] - play[i - 10]["rss_mb"]
                if d > 100 and play[i]["t_s"] - last > 1:
                    jumps.append((play[i]["t_s"], d, play[i]))
                    last = play[i]["t_s"]
            for t, d, r in jumps[:8]:
                p(f"  +{d:.0f} MB in 10 frames at {t:.1f} s ({', '.join(hints(r, hitch_ms)) or 'nothing marked'})")
        for col, name in (("entities", "entities"), ("meshes", "mesh assets"), ("images", "image assets"), ("edit_bricks", "edit bricks"), ("ready_mb", "ready save MB"), ("nodes_drawn", "nodes drawn"), ("triangles_k", "triangles (k)")):
            a, b = play[0][col], play[-1][col]
            hi = max(r[col] for r in play)
            p(f"{name:16} {a:10.0f} -> {b:10.0f}   (highest {hi:.0f}; {slope_per_min([r['t_s'] for r in play], [r[col] for r in play]):+.1f}/min)")

        hitches = [r for r in play if r["frame_ms"] > hitch_ms]
        cores = 1
        meta = dir_ / "meta.txt"
        if meta.exists():
            for line in meta.read_text().splitlines():
                if line.startswith("threads "):
                    cores = int(line.split()[1])
        os_rows = [r for r in play if r.get("cpu_ms") == r.get("cpu_ms")]
        if os_rows:
            p("")
            p("== CPU (whole process, getrusage) ==")
            wall = lambda r: r["os_ms"] if r.get("os_ms") == r.get("os_ms") else r["frame_ms"]
            secs = sum(map(wall, os_rows)) / 1000
            cpu = sum(r["cpu_ms"] for r in os_rows) / 1000
            sys_ = sum(r["sys_ms"] for r in os_rows) / 1000
            p(f"{cpu / secs:.1f} of {cores} cores busy on average ({100 * cpu / secs / cores:.0f}%), {100 * sys_ / max(cpu, 1e-9):.0f}% of it in the kernel")
            for name, sel in (("hitch frames", [r for r in os_rows if r["frame_ms"] > hitch_ms]), ("other frames", [r for r in os_rows if r["frame_ms"] <= hitch_ms])):
                if sel:
                    s_ = sum(map(wall, sel)) / 1000
                    p(f"  {name:13} {sum(r['cpu_ms'] for r in sel) / 1000 / s_:5.1f} cores, {sum(r['invol_cs'] for r in sel) / s_:7.0f} involuntary / {sum(r['vol_cs'] for r in sel) / s_:7.0f} voluntary switches/s, {sum(r['minor_faults'] for r in sel) / s_:7.0f} minor faults/s")
            majors = sum(r["major_faults"] for r in os_rows)
            p(f"major page faults (read from disk): {majors:.0f}" + ("   <- swapping or cold file pages" if majors > 50 else ""))
            if has(play, "allocs"):
                a = [r["allocs"] for r in play if r["allocs"] == r["allocs"]]
                p(f"allocations per frame: median {statistics.median(a):.0f}, p99 {quantile(sorted(a), .99):.0f}, most {max(a):.0f}; heap {play[-1]['heap_mb']:.0f} MB live at the end")
        gpu_rows = [r for r in play if r.get("gpu_util") == r.get("gpu_util")]
        if gpu_rows:
            p("")
            p("== GPU (nvidia-smi, sampled every 200 ms) ==")
            col = lambda k: sorted(r[k] for r in gpu_rows)
            u, c, t, w, v = col("gpu_util"), col("gpu_mhz"), col("gpu_c"), col("gpu_w"), col("vram_mb")
            p(f"busy % median {quantile(u, .5):.0f} (p95 {quantile(u, .95):.0f}); clock MHz median {quantile(c, .5):.0f}, lowest {c[0]:.0f}, highest {c[-1]:.0f}")
            p(f"temperature {t[0]:.0f}-{t[-1]:.0f} °C, power {w[0]:.0f}-{w[-1]:.0f} W, VRAM {v[0]:.0f}-{v[-1]:.0f} MB")
            seen = defaultdict(int)
            for r in gpu_rows:
                for b, n in REASONS.items():
                    if reasons(r) & b:
                        seen[n] += 1
            p("clocks held back by: " + (", ".join(f"{n} {100 * k / len(gpu_rows):.0f}% of frames" for n, k in sorted(seen.items(), key=lambda kv: -kv[1])) or "nothing"))
            if any(seen.get(REASONS[b]) for b in REASONS if b & THROTTLE):
                p("  <- thermal throttling or a slowdown signal: timings from this run are slower than the GPU can do; let it cool and rerun")
            elif seen.get("power cap"):
                p("  (the power cap is the laptop GPU's normal limit under load, not throttling)")

        threads = load_threads(dir_ / "threads.csv")
        if threads and play:
            p("")
            p("== Threads (run and runqueue wait, per thread pool) ==")
            hitch_t = sorted(r["t_s"] for r in hitches)
            def in_hitch(s):
                lo, hi = s["t"] - s["span"] / 1000, s["t"]
                return any(lo <= t <= hi for t in hitch_t)
            groups = defaultdict(lambda: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, set()])  # run, wait, span (hitch); run, wait, span (rest)
            spans = {}
            for s in threads:
                g = groups[s["name"]]
                k = 0 if in_hitch(s) else 3
                g[k] += s["run"]
                g[k + 1] += s["wait"]
                spans[(s["t"], k)] = s["span"]
            span_h = sum(v for (t, k), v in spans.items() if k == 0)
            span_r = sum(v for (t, k), v in spans.items() if k == 3)
            p("cores busy = run time / wall time, summed over a pool's threads; wait = runnable but no core free")
            p(f"{'':20} {'busy':>7} {'wait':>7}" + (f"   in hitches: {'busy':>7} {'wait':>7}" if span_h else ""))
            for name, g in sorted(groups.items(), key=lambda kv: -(kv[1][0] + kv[1][3]))[:10]:
                rb = g[3] / span_r if span_r else float("nan")
                rw = g[4] / span_r if span_r else float("nan")
                hb = g[0] / span_h if span_h else float("nan")
                hw = g[1] / span_h if span_h else float("nan")
                mark = "   <-" if span_h and hw > 0.2 and hw > 2 * rw else ""
                p(f"{name:20} {rb:7.2f} {rw:7.2f}" + (f"               {hb:7.2f} {hw:7.2f}{mark}" if span_h else ""))

        if len(hitches) >= 3:
            when(p, play, hitches, events)
        p("")
        p(f"== What the {len(hitches)} hitch frames have in common ==")
        if hitches:
            tests = [
                ("window swapped this frame", lambda r: r["window_moved"] == 1),
                ("window being built", lambda r: r["window_moving"] == 1),
                ("save in flight", lambda r: r["saving"] == 1),
                ("edit remesh in flight", lambda r: r["remeshing"] == 1),
                ("nodes installed", lambda r: r["installed"] > 0),
                ("over 50 k triangles installed", lambda r: r["installed_tris"] > 50_000),
                ("over 20 entities despawned", lambda r: r["despawned"] > 20),
                ("culling changed parts", lambda r: r["cull_changes"] > 0),
                ("8+ builds in flight", lambda r: r["building"] >= 8),
                ("camera over 40 u/s", lambda r: r["speed"] > 40),
                ("a key pressed", lambda r: bool(r["keys"])),
            ]
            if os_rows:
                inv = sorted(r["invol_cs"] for r in os_rows)
                p90 = quantile(inv, .9)
                tests += [
                    ("CPU over 80% of cores", lambda r: r.get("cpu_ms", 0) > 0.8 * cores * r.get("os_ms", r["frame_ms"])),
                    (f"involuntary switches > {p90:.0f}", lambda r: r.get("invol_cs", 0) > p90),
                    ("major page faults", lambda r: r.get("major_faults", 0) > 0),
                ]
            if has(play, "allocs"):
                al = quantile(sorted(r["allocs"] for r in play if r["allocs"] == r["allocs"]), .9)
                tests.append((f"allocations > {al:.0f}", lambda r: r.get("allocs", 0) > al))
            if gpu_rows:
                med = statistics.median(r["gpu_mhz"] for r in gpu_rows)
                tests += [
                    ("GPU over 95% busy", lambda r: r.get("gpu_util", 0) > 95),
                    (f"GPU clock under {0.8 * med:.0f} MHz", lambda r: r.get("gpu_mhz", med) < 0.8 * med),
                    ("GPU at its power cap", lambda r: bool(reasons(r) & POWER_CAP)),
                    ("GPU throttled (thermal etc.)", lambda r: bool(reasons(r) & THROTTLE)),
                ]
            p(f"{'':32} {'hitches':>8} {'all':>8} {'lift':>6}")
            for name, f in tests:
                a = sum(map(f, hitches)) / len(hitches)
                b = sum(map(f, play)) / len(play)
                lift = a / b if b else float("inf") if a else 1.0
                mark = "   <-" if a >= 0.3 and lift >= 2 else ""
                p(f"{name:32} {100 * a:7.0f}% {100 * b:7.0f}% {lift:6.1f}{mark}")
            totals, counts = defaultdict(float), defaultdict(int)
            for r in hitches:
                for ms_, name in parse_systems(r["top_systems"]):
                    totals[name] += ms_
                    counts[name] += 1
            p("")
            if totals:
                p("systems taking the time in hitch frames (total ms, frames among the top 5):")
                for name, t in sorted(totals.items(), key=lambda kv: -kv[1])[:12]:
                    p(f"  {t:9.1f} ms  {counts[name]:5}x  {name}")
                if any("render_system" in n for n in totals):
                    p("  (render_system includes waiting for the GPU and vsync)")
                timed = statistics.fmean(sum(m for m, _ in parse_systems(r["top_systems"])) for r in hitches)
                whole = statistics.fmean(r["frame_ms"] for r in hitches)
                if timed < 0.25 * whole:
                    p(f"  the top systems account for {timed:.1f} of {whole:.1f} ms a hitch frame on average: the time goes outside")
                    p("  the timed systems (between them waiting on busy task pools, in the render world's untimed work, or the OS)")
            else:
                p("systems: not recorded (run with --features profile to name them)")

        p("")
        p(f"== Worst {top_n} frames ==")
        for r in sorted(play, key=lambda r: -r["frame_ms"])[:top_n]:
            t = r["t_s"]
            p(f"frame {int(r['frame']):>7} at {t:8.2f} s  {r['frame_ms']:7.1f} ms   {', '.join(hints(r, hitch_ms)) or '-'}")
            syst = parse_systems(r["top_systems"])[:3]
            if syst:
                p("    systems: " + "; ".join(f"{m:.1f} {n}" for m, n in syst))
            near = [e for e in events if abs(e["t_s"] - t) < 0.5 and e["kind"] != "keys"]
            for e in near[:6]:
                p(f"    {e['t_s'] - t:+.2f} s  {e['kind']}: {e['detail']}")
    if events:
        p("")
        p("== Events ==")
        kinds = defaultdict(int)
        for e in events:
            kinds[e["kind"]] += 1
        p(", ".join(f"{k} {n}" for k, n in sorted(kinds.items())))
        frame_ms = {int(r["frame"]): r["frame_ms"] for r in frames}
        slow = [(e, frame_ms.get(e["frame"], 0)) for e in events if e["kind"] in ("window", "save", "load", "remesh")]
        slow = [x for x in slow if x[1] > hitch_ms]
        if slow:
            p(f"events in frames over {hitch_ms:g} ms:")
            for e, ms_ in slow[:15]:
                p(f"  frame {e['frame']:>7} ({ms_:.1f} ms)  {e['kind']}: {e['detail']}")
    return "\n".join(out), frames, events


HTML = """<!DOCTYPE html>
<html><head><meta charset="utf-8"><title>Recording: __TITLE__</title>
<style>
body{font:13px system-ui,sans-serif;margin:16px;background:#fafafa;color:#222}
h1{font-size:16px;margin:0 0 4px} .hint{color:#666;margin-bottom:8px}
canvas{display:block;background:#fff;border:1px solid #ddd;margin:6px 0;width:100%}
#tip{position:fixed;pointer-events:none;background:#222;color:#eee;padding:6px 8px;border-radius:4px;font:12px ui-monospace,monospace;white-space:pre;display:none;max-width:70ch}
pre{background:#fff;border:1px solid #ddd;padding:10px;overflow:auto;font-size:12px}
button{margin-right:6px}
</style></head><body>
<h1>Recording: __TITLE__</h1>
<div class="hint">Wheel: zoom time. Drag: pan. Hover: the frame. Hitch line at __HITCH__ ms. Events: window (blue), save/load (green), remesh (orange), camera jump (purple), keys (grey). <button id="reset">Whole run</button><button id="worst">Worst frame</button></div>
<div id="charts"></div>
<pre>__REPORT__</pre>
<div id="tip"></div>
<script>
const F = __FRAMES__, E = __EVENTS__, HITCH = __HITCH__;
const T = F.map(r => r.t_s);
const charts = [
  {title: "frame ms", series: [["frame_ms", "#c0392b"]], line: HITCH, log: true},
  {title: "memory MB (resident)", series: [["rss_mb", "#2c3e50"]], fit: true},
  {title: "builds in flight / queued", series: [["building", "#8e44ad"], ["queue", "#bbb"]]},
  {title: "installed k triangles / culling changes", series: [["installed_k", "#16a085"], ["cull_changes", "#f39c12"]]},
  {title: "entities", series: [["entities", "#7f8c8d"]], fit: true},
  {title: "camera speed u/s", series: [["speed", "#2980b9"]]},
  {title: "CPU cores busy (process) / involuntary switches per frame ÷ 10", series: [["cpu_cores", "#d35400"], ["invol_10", "#bbb"]]},
  {title: "GPU busy % / temperature °C", series: [["gpu_util", "#27ae60"], ["gpu_c", "#c0392b"]]},
  {title: "GPU clock MHz", series: [["gpu_mhz", "#2c3e50"]], fit: true},
].filter(c => c.series.some(([k]) => F.some(r => r[k] != null || k === "cpu_cores" && r.cpu_ms != null || k === "invol_10" && r.invol_cs != null)));
F.forEach(r => { r.installed_k = r.installed_tris / 1000; r.cpu_cores = r.cpu_ms == null ? NaN : r.cpu_ms / (r.os_ms || r.frame_ms); r.invol_10 = r.invol_cs == null ? NaN : r.invol_cs / 10; for (const k of ["gpu_util", "gpu_c", "gpu_mhz"]) if (r[k] == null) r[k] = NaN; });
const colour = {window: "#2980b9", save: "#27ae60", load: "#27ae60", remesh: "#e67e22", keys: "#aaa", state: "#000", camera: "#8e44ad"};
let x0 = T[0], x1 = T[T.length - 1];
const root = document.getElementById("charts"), tip = document.getElementById("tip");
const H = 150, PAD = 46;
charts.forEach(c => { c.cv = document.createElement("canvas"); root.appendChild(c.cv); });
function first(t) { let lo = 0, hi = T.length - 1; while (lo < hi) { const m = (lo + hi) >> 1; if (T[m] < t) lo = m + 1; else hi = m; } return lo; }
function draw() {
  const w = root.clientWidth;
  const a = Math.max(0, first(x0) - 1), b = Math.min(T.length - 1, first(x1) + 1);
  for (const c of charts) {
    const cv = c.cv, dpr = window.devicePixelRatio || 1;
    cv.width = w * dpr; cv.height = H * dpr; cv.style.height = H + "px";
    const g = cv.getContext("2d"); g.scale(dpr, dpr); g.clearRect(0, 0, w, H);
    let lo = Infinity, hi = -Infinity;
    for (let i = a; i <= b; i++) for (const [k] of c.series) { const v = F[i][k]; if (v === v) { lo = Math.min(lo, v); hi = Math.max(hi, v); } }
    if (c.line) hi = Math.max(hi, c.line * 1.2);
    if (!(hi > lo)) { hi = lo + 1; }
    if (!c.log && !c.fit) lo = Math.min(lo, 0);
    if (c.fit) { const m = (hi - lo) * 0.05 || 1; lo -= m; hi += m; }
    const tf = c.log ? v => Math.log(Math.max(v, 1)) : v => v;
    const L = tf(c.log ? Math.max(lo, 1) : lo), U = tf(hi);
    const X = t => PAD + (t - x0) / (x1 - x0) * (w - PAD - 8), Y = v => H - 16 - (tf(v) - L) / (U - L) * (H - 30);
    c.X = X;
    for (const e of E) { if (e.t_s < x0 || e.t_s > x1) continue; g.strokeStyle = colour[e.kind] || "#999"; g.globalAlpha = e.kind === "keys" ? .35 : .6; g.beginPath(); g.moveTo(X(e.t_s), 14); g.lineTo(X(e.t_s), H - 16); g.stroke(); }
    g.globalAlpha = 1;
    if (c.line) { g.strokeStyle = "#e74c3c"; g.setLineDash([4, 4]); g.beginPath(); g.moveTo(PAD, Y(c.line)); g.lineTo(w - 8, Y(c.line)); g.stroke(); g.setLineDash([]); }
    for (const [k, col] of c.series) {
      g.strokeStyle = col; g.lineWidth = 1.2; g.beginPath();
      for (let i = a; i <= b; i++) { const v = F[i][k]; if (v !== v) continue; const x = X(T[i]), y = Y(v); i === a ? g.moveTo(x, y) : g.lineTo(x, y); }
      g.stroke();
    }
    g.fillStyle = "#333"; g.fillText(c.title, PAD, 11);
    g.fillStyle = "#888"; g.fillText(hi.toFixed(hi < 10 ? 1 : 0), 2, 22); g.fillText((c.log ? Math.max(lo, 1) : lo).toFixed(0), 2, H - 16);
    g.fillText(x0.toFixed(1) + " s", PAD, H - 3); g.fillText(x1.toFixed(1) + " s", w - 60, H - 3);
  }
}
let drag = null;
root.addEventListener("wheel", ev => {
  ev.preventDefault();
  const c = charts[0], w = root.clientWidth, f = Math.exp(ev.deltaY * 0.0015);
  const t = x0 + (ev.offsetX - PAD) / (w - PAD - 8) * (x1 - x0);
  x0 = t - (t - x0) * f; x1 = t + (x1 - t) * f;
  x0 = Math.max(x0, T[0] - 1); x1 = Math.min(x1, T[T.length - 1] + 1); if (x1 - x0 < 0.05) x1 = x0 + 0.05; draw();
}, {passive: false});
root.addEventListener("mousedown", ev => drag = {x: ev.clientX, a: x0, b: x1});
window.addEventListener("mouseup", () => drag = null);
window.addEventListener("mousemove", ev => {
  if (drag) { const dt = (ev.clientX - drag.x) / (root.clientWidth - PAD - 8) * (drag.b - drag.a); x0 = drag.a - dt; x1 = drag.b - dt; draw(); tip.style.display = "none"; return; }
  if (!(ev.target instanceof HTMLCanvasElement)) { tip.style.display = "none"; return; }
  const w = root.clientWidth, t = x0 + (ev.offsetX - PAD) / (w - PAD - 8) * (x1 - x0);
  let i = first(t); if (i > 0 && Math.abs(T[i - 1] - t) < Math.abs(T[i] - t)) i--;
  const r = F[i];
  const ev_ = E.filter(e => Math.abs(e.t_s - r.t_s) < Math.max(0.05, (x1 - x0) / 200)).map(e => `  ${e.kind}: ${e.detail}`).join("\\n");
  tip.textContent = `frame ${r.frame} at ${r.t_s.toFixed(3)} s: ${r.frame_ms.toFixed(1)} ms\\n` +
    `building ${r.building}, queued ${r.queue}, installed ${r.installed} (${(r.installed_tris / 1000).toFixed(0)} k tris), despawned ${r.despawned}\\n` +
    `window ${r.window_moved ? "swapped" : r.window_moving ? "building" : "-"}, save ${r.saving ? "yes" : "-"}, remesh ${r.remeshing ? "yes" : "-"}\\n` +
    `memory ${r.rss_mb.toFixed(0)} MB, entities ${r.entities}, speed ${r.speed.toFixed(0)} u/s, keys ${r.keys || "-"}\\n` +
    (r.cpu_ms != null ? `cpu ${r.cpu_ms.toFixed(1)} ms (${r.cpu_cores.toFixed(1)} cores), switches ${r.invol_cs} invol / ${r.vol_cs} vol, faults ${r.minor_faults}/${r.major_faults}${r.allocs != null ? ", allocs " + r.allocs : ""}\\n` : "") +
    (r.gpu_util === r.gpu_util ? `gpu ${r.gpu_util}% busy, ${r.gpu_mhz} MHz, ${r.gpu_c} °C, ${r.gpu_w} W, P${r.gpu_pstate}${r.gpu_reasons && r.gpu_reasons !== "0x0" ? ", reasons " + r.gpu_reasons : ""}\\n` : "") +
    (r.top_systems ? "systems: " + r.top_systems.split("; ").slice(0, 4).join("\\n         ") + "\\n" : "") +
    (r.gpu_passes ? "gpu: " + r.gpu_passes + "\\n" : "") + (ev_ ? "events:\\n" + ev_ : "");
  tip.style.display = "block";
  tip.style.left = Math.min(ev.clientX + 14, window.innerWidth - tip.offsetWidth - 8) + "px";
  tip.style.top = Math.min(ev.clientY + 14, window.innerHeight - tip.offsetHeight - 8) + "px";
});
document.getElementById("reset").onclick = () => { x0 = T[0]; x1 = T[T.length - 1]; draw(); };
document.getElementById("worst").onclick = () => { let k = 0; F.forEach((r, i) => { if (r.playing && r.frame_ms > F[k].frame_ms) k = i; }); x0 = T[k] - 1; x1 = T[k] + 1; draw(); };
window.addEventListener("resize", draw);
draw();
</script></body></html>
"""


def write_html(path, title, report, frames, events, hitch_ms):
    keep = ("frame", "t_s", "frame_ms", "playing", "building", "queue", "installed", "installed_tris", "despawned", "cull_changes",
            "window_moved", "window_moving", "saving", "remeshing", "rss_mb", "entities", "speed", "keys", "top_systems", "gpu_passes",
            "os_ms", "cpu_ms", "vol_cs", "invol_cs", "minor_faults", "major_faults", "allocs", "gpu_util", "gpu_c", "gpu_mhz", "gpu_w", "gpu_pstate", "gpu_reasons")
    clean = lambda v: None if isinstance(v, float) and v != v else (int(v) if isinstance(v, float) and v.is_integer() else v)
    rows = [{k: clean(r.get(k)) for k in keep} for r in frames]
    for r in rows:
        r["rss_mb"] = r["rss_mb"] if r["rss_mb"] is not None else float("nan")
    data = json.dumps(rows, separators=(",", ":")).replace("NaN", "null")
    esc = lambda s: s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
    html = (HTML.replace("__TITLE__", esc(title)).replace("__HITCH__", f"{hitch_ms:g}")
            .replace("__FRAMES__", data).replace("__EVENTS__", json.dumps(events, separators=(",", ":")))
            .replace("__REPORT__", esc(report)))
    path.write_text(html)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("dir", type=Path)
    ap.add_argument("--hitch-ms", type=float, default=None, help="default: the recording's (ATLAS_RECORD_HITCH_MS, 33)")
    ap.add_argument("--top", type=int, default=15, help="worst frames listed")
    ap.add_argument("--no-html", action="store_true")
    a = ap.parse_args()
    if not (a.dir / "frames.csv").exists():
        sys.exit(f"{a.dir}: no frames.csv (record with ATLAS_RECORD=dir or F8)")
    hitch = a.hitch_ms
    if hitch is None:
        hitch = 33.0
        meta = a.dir / "meta.txt"
        if meta.exists():
            for line in meta.read_text().splitlines():
                if line.startswith("hitch threshold"):
                    hitch = float(line.split()[2])
    report, frames, events = analyse(a.dir, hitch, a.top)
    print(report)
    (a.dir / "report.txt").write_text(report + "\n")
    if not a.no_html and frames:
        write_html(a.dir / "report.html", a.dir.name, report, frames, events, hitch)
        print(f"\nwrote {a.dir / 'report.txt'} and {a.dir / 'report.html'}")


if __name__ == "__main__":
    main()
