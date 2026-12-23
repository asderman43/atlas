#!/usr/bin/env python3
"""Where a Tracy capture's time went, frame by frame (docs/guides/perf-tooling.md).

    scripts/tracy_report.py bench/x/t-1.tracy
    scripts/tracy_report.py run.tracy --hitch-ms 25 --top 10
    scripts/tracy_report.py run.tracy --json > breakdown.json

Reads the capture through tools/bin/tracy-csvexport (each CPU zone, GPU
zones, messages; tab-separated, since zone names hold commas). Frames are
the main thread's `update` zones, start to start. For the whole capture:
frame-time percentiles, the busiest zones, the game's own spans
(`dev::span!`: count, mean, p95, max) and the GPU passes. For each hitch
frame (over --hitch-ms): how long the main thread was busy in it and idle
(waiting for the render thread: pipelined rendering), the render thread's
frame and its wait for the GPU (`render_system`), the systems and spans
that ran in it on the main thread and on the pool threads, the GPU passes,
and the game's events (recorder messages) round it. Then what the hitch
frames share: zones that take much more of a hitch frame than of an
ordinary one.
Standard library only.
"""

import argparse
import bisect
import csv
import io
import json
import statistics
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TOOL = ROOT / "tools/bin/tracy-csvexport"
# Spans and zones that wrap others: left out of "what ran", or they'd
# count everything twice.
WRAPPERS = ("bevy_app", "render thread", "update", "main app", "multithreaded executor", "sub app{", "schedule{", "run_graph{", "system_commands{")
NOISE = ("message = finished frame", "Probed", "perf_event", "tracefs", "sched_", "Setup software", "Failed to setup", "drm_vblank", "  ")
SKIP = 20  # frames after the world is playing: still settling
GAME_SPANS = ("build node", "node: ", "cull pass", "edit remesh", "install node", "window build", "compress left chunks", "save: ")


def export(capture, *flags):
    out = subprocess.run([str(TOOL), "-s", "\t", *flags, str(capture)], capture_output=True, text=True)
    if out.returncode != 0:
        sys.exit(f"tracy-csvexport failed: {out.stderr.strip()}")
    return csv.DictReader(io.StringIO(out.stdout), delimiter="\t")


def short(name):
    """system{name="bevy_render::renderer::render_system"} -> render_system (bevy_render)."""
    if name.startswith(("system{name=", "system_commands{name=")):
        inner = name.split('"')[1] if '"' in name else name
        generic = inner.find("<")
        head = inner[:generic] if generic >= 0 else inner
        parts = head.split("::")
        crate = parts[0]
        label = parts[-1] if parts[-1] != "{{closure}}" else "::".join(parts[-2:])
        if generic >= 0:
            label += "<..>"
        return f"{label} ({crate})" + (" [commands]" if name.startswith("system_commands") else "")
    return name


def pct(values, f):
    s = sorted(values)
    return s[min(len(s) - 1, int(f * len(s)))] if s else float("nan")


def analyse(capture, hitch_ms, top):
    zones = defaultdict(list)  # name -> [(start_ns, dur_ns, thread)]
    for r in export(capture, "-u"):
        try:
            zones[r["name"]].append((int(r["ns_since_start"]), int(r["exec_time_ns"]), r["thread"]))
        except (KeyError, ValueError):
            pass
    gpu = defaultdict(list)
    for r in export(capture, "-g"):
        try:
            gpu[r["name"]].append((int(r["Time from start of program"]), int(r["GPU execution time"])))
        except (KeyError, ValueError):
            pass
    messages = []
    for r in export(capture, "-m"):
        try:
            messages.append((int(r["total_ns"]), r["MessageName"]))
        except (KeyError, ValueError):
            pass
    messages.sort()

    updates = sorted(zones.get("update", []))
    if len(updates) < 3:
        sys.exit("no `update` zones: not a Bevy capture with trace_tracy?")
    main_thread = updates[0][2]
    render = sorted(zones.get("sub app{name=RenderApp}", []))
    render_thread = render[0][2] if render else None
    starts = [u[0] for u in updates]
    frames = [(starts[i], starts[i + 1] - starts[i], updates[i][1]) for i in range(len(starts) - 1)]  # start, length, in update
    # Counted from SKIP frames after the world plays (the recorder's
    # "state: Playing" message), else after the first second.
    playing = next((t for t, m in messages if m == "state: Playing"), None)
    first = bisect.bisect_left(starts, playing) + SKIP if playing is not None else bisect.bisect_left(starts, starts[0] + 1_000_000_000)
    counted = range(min(first, len(frames) - 1), len(frames))
    frame_ms = [frames[i][1] / 1e6 for i in counted]

    # Every zone instance by frame (the frame its start falls in).
    def frame_of(t):
        i = bisect.bisect_right(starts, t) - 1
        return i if 0 <= i < len(frames) else None

    per_frame = defaultdict(lambda: defaultdict(float))  # frame -> (name, where) -> ms
    for name, inst in zones.items():
        if name.startswith(WRAPPERS) and name != "sub app{name=RenderApp}":
            continue
        for t, d, th in inst:
            i = frame_of(t)
            if i is None:
                continue
            where = "main" if th == main_thread else "render" if th == render_thread else "pool"
            per_frame[i][(name, where)] += d / 1e6

    out = {"capture": str(capture), "frames": len(frames)}
    lines = []
    p = lines.append
    s = sorted(frame_ms)
    p(f"capture {capture}: {len(frames)} frames over {(starts[-1] - starts[0]) / 1e9:.1f} s; main thread {main_thread}, render thread {render_thread}")
    p(f"counted from frame {counted.start} ({(starts[counted.start] - starts[0]) / 1e9:.1f} s): " + ("20 after the world played" if playing is not None else "no 'state: Playing' message; the first second left out"))
    p(f"frame ms: p50 {pct(s, .5):.2f}  p95 {pct(s, .95):.2f}  p99 {pct(s, .99):.2f}  worst {s[-1]:.1f}; over {hitch_ms:g} ms: {sum(x > hitch_ms for x in s)}")
    extract = defaultdict(float)
    for t, d, th in zones.get("sub app{name=RenderExtractApp}", []):
        i = frame_of(t)
        if i is not None:
            extract[i] += d / 1e6
    ex = [extract[i] / (frames[i][1] / 1e6) for i in counted if frames[i][1] > 0]
    p(f"main thread: median {100 * statistics.median(ex):.0f}% of a frame in extract (it waits there for the render thread to finish the last frame: pipelined rendering)")
    rs = [d / 1e6 for _, d, _ in render]
    rsys = [d / 1e6 for _, d, _ in zones.get('system{name="bevy_render::renderer::render_system"}', [])]
    if rs:
        p(f"render thread frame: median {statistics.median(rs):.2f} ms, p95 {pct(rs, .95):.2f}; render_system (submit + wait for the GPU) median {statistics.median(rsys):.2f} ms" if rsys else "")
    out["frame_ms"] = {"p50": pct(s, .5), "p95": pct(s, .95), "p99": pct(s, .99), "worst": s[-1]}

    p("")
    p("== Busiest zones (total over the capture) ==")
    totals = sorted(((sum(d for _, d, _ in v), k, len(v)) for k, v in zones.items() if not k.startswith(WRAPPERS)), reverse=True)
    for tot, k, n in totals[:top]:
        p(f"  {tot / 1e9:7.2f} s  {n:7}x  mean {tot / n / 1e6:7.3f} ms  {short(k)}")

    p("")
    p("== The game's spans ==")
    spans = {}
    for k, v in sorted(zones.items()):
        if k.startswith(GAME_SPANS):
            d = [x / 1e6 for _, x, _ in v]
            spans[k] = {"count": len(d), "mean": statistics.fmean(d), "p95": pct(d, .95), "max": max(d)}
            p(f"  {k:28} {len(d):6}x  mean {spans[k]['mean']:7.2f}  p95 {spans[k]['p95']:7.2f}  max {spans[k]['max']:7.2f} ms")
    out["spans"] = spans

    if gpu:
        p("")
        p("== GPU passes ==")
        out["gpu"] = {}
        for k, v in sorted(gpu.items(), key=lambda kv: -sum(d for _, d in kv[1])):
            d = [x / 1e6 for _, x in v]
            out["gpu"][k] = {"count": len(d), "mean": statistics.fmean(d), "p95": pct(d, .95)}
            p(f"  {k:48} mean {statistics.fmean(d):6.2f}  p95 {pct(d, .95):6.2f} ms  ({len(d)}x)")

    hitches = [i for i in counted if frames[i][1] / 1e6 > hitch_ms]
    p("")
    p(f"== Hitch frames ({len(hitches)}, over {hitch_ms:g} ms), worst first ==")
    gpu_flat = sorted((t, d, k) for k, v in gpu.items() for t, d in v)
    gstarts = [g[0] for g in gpu_flat]
    out["hitches"] = []
    for i in sorted(hitches, key=lambda i: -frames[i][1])[:top]:
        t0, length, main_busy = frames[i]
        h = {"frame": i, "t_s": (t0 - starts[0]) / 1e9, "ms": length / 1e6, "main_busy_ms": main_busy / 1e6}
        h["extract_ms"] = extract[i]
        p(f"frame {i} at {h['t_s']:.2f} s: {h['ms']:.1f} ms; main thread in update {h['main_busy_ms']:.1f} ms, of it extract (waiting for the render thread) {extract[i]:.1f}")
        rf = [d / 1e6 for t, d, _ in render if t0 <= t < t0 + length]
        if rf:
            p(f"  render thread: {len(rf)} frame(s) started in it, longest {max(rf):.1f} ms")
        ran = per_frame[i]
        for where in ("main", "render", "pool"):
            items = sorted(((ms, k) for (k, w), ms in ran.items() if w == where), reverse=True)[:6]
            if items:
                p(f"  {where:6}: " + "; ".join(f"{ms:.1f} {short(k)}" for ms, k in items))
                h[where] = [{"name": k, "ms": ms} for ms, k in items]
        a, b = bisect.bisect_left(gstarts, t0), bisect.bisect_left(gstarts, t0 + length)
        if b > a:
            g = defaultdict(float)
            for _, d, k in gpu_flat[a:b]:
                g[k] += d / 1e6
            p("  gpu   : " + "; ".join(f"{ms:.1f} {k}" for k, ms in sorted(g.items(), key=lambda kv: -kv[1])[:4]))
        near = [(t, m.removeprefix("message = ")) for t, m in messages if abs(t - t0) < 5e8 and not m.startswith(NOISE)]
        for t, m in near[:5]:
            p(f"  {(t - t0) / 1e9:+.2f} s  {m[:160]}")
        out["hitches"].append(h)

    if hitches:
        p("")
        p("== What hitch frames have more of (ms per frame, hitch vs other) ==")
        hs = set(hitches)
        others = [i for i in counted if i not in hs]
        keys = {k for i in hitches for k in per_frame[i]}
        rows = []
        for k in keys:
            hm = sum(per_frame[i].get(k, 0) for i in hitches) / len(hitches)
            om = sum(per_frame[i].get(k, 0) for i in others) / max(1, len(others))
            rows.append((hm - om, hm, om, k))
        rows.sort(reverse=True)
        for diff, hm, om, (k, w) in rows[:top]:
            p(f"  {hm:7.2f} vs {om:6.2f}  {w:6} {short(k)}")
        out["hitch_excess"] = [{"name": k, "where": w, "hitch_ms": hm, "other_ms": om} for _, hm, om, (k, w) in rows[:top]]
    return "\n".join(lines), out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("capture", type=Path)
    ap.add_argument("--hitch-ms", type=float, default=33.0)
    ap.add_argument("--top", type=int, default=12)
    ap.add_argument("--json", action="store_true")
    a = ap.parse_args()
    if not TOOL.exists():
        sys.exit("tools/bin/tracy-csvexport missing: run scripts/setup_tracy.sh")
    text, out = analyse(a.capture, a.hitch_ms, a.top)
    if a.json:
        print(json.dumps(out, indent=1))
    else:
        print(text)
        Path(str(a.capture) + ".txt").write_text(text + "\n")


if __name__ == "__main__":
    main()
