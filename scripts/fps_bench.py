#!/usr/bin/env python3
"""Frame-time benchmark: scripted flights with ATLAS_FRAME_LOG, summarised.

    scripts/fps_bench.py                                   # 5 flights of the current build
    scripts/fps_bench.py --setup default:ATLAS_DEFAULT_POOLS=1 --setup new
    scripts/fps_bench.py --setup old:bin=target/atlas-old --setup new
    scripts/fps_bench.py --setup still:ATLAS_FLY=0,0+ATLAS_TREE_FADE=1   # pairs joined by +
    scripts/fps_bench.py --analyze bench/baseline          # summarise CSVs already there
    scripts/fps_bench.py --hitches bench/x/new-1.csv       # frames over 33 ms with their columns

Each flight: the fixed view, ATLAS_FLY=60,25, a screenshot (and exit) after
--secs seconds, every frame logged. Setups alternate run by run, so drift in
the machine's state hits them alike. A flight with a frame over 500 ms after
start-up was throttled by the compositor (a window it isn't showing runs at
1 fps) and is run again. Output: bench/<label>/<setup>-<n>.csv and
summary.txt. Frames are counted from 20 after the world is playing.
"""

import argparse
import csv
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
HITCH_MS = 33.0
THROTTLE_MS = 500.0
SKIP = 20


def load(path):
    rows = list(csv.DictReader(open(path)))
    for r in rows:
        for k, v in r.items():
            if k not in ("top_systems", "gpu_passes"):
                try:
                    r[k] = float(v)
                except (TypeError, ValueError):
                    pass
    return rows


def playing_from(rows):
    return next((i for i, r in enumerate(rows) if r.get("playing") == 1.0), None)


def summarise(rows):
    i0 = playing_from(rows)
    if i0 is None:
        return None
    ms = [r["frame_ms"] for r in rows[i0 + SKIP:]]
    if not ms:
        return None
    s = sorted(ms)
    q = lambda f: s[min(len(s) - 1, int(f * len(s)))]
    bursts, run, longest = 0, 0, 0
    for x in ms + [0.0]:
        if x > HITCH_MS:
            run += 1
        else:
            if run >= 3:
                bursts += 1
            longest = max(longest, run)
            run = 0
    return {
        "startup_s": rows[i0]["t_s"],
        "frames": len(ms),
        "fps": 1000 * len(ms) / sum(ms),
        "p50": q(0.5),
        "p95": q(0.95),
        "p99": q(0.99),
        "worst": s[-1],
        "over33": sum(x > 33 for x in ms),
        "over50": sum(x > 50 for x in ms),
        "bursts": bursts,
        "longest": longest,
        "throttled": any(x > THROTTLE_MS for x in ms),
    }


def row_text(name, m):
    return (
        f"{name:14} start-up {m['startup_s']:5.2f}s  frames {m['frames']:5}  {m['fps']:5.1f} fps  p50 {m['p50']:5.2f}  p95 {m['p95']:6.2f}  "
        f"p99 {m['p99']:6.2f}  worst {m['worst']:6.1f}  >33ms {m['over33']:3}  >50ms {m['over50']:3}  bursts {m['bursts']:2} (longest {m['longest']})"
        + ("  THROTTLED" if m["throttled"] else "")
    )


def report(results):
    """results: {setup: [(name, metrics)]} -> text."""
    lines = []
    for setup, runs in results.items():
        for name, m in runs:
            lines.append(row_text(name, m))
        # Throttled flights (kept in old logs) say nothing about the game.
        ms = [m for _, m in runs if not m["throttled"]]
        if not ms:
            continue
        ok = all(m["worst"] <= HITCH_MS and m["p99"] < 20 for m in ms)
        lines.append(
            f"  {setup}: start-up median {statistics.median(m['startup_s'] for m in ms):.2f}s (max {max(m['startup_s'] for m in ms):.2f}), "
            f"fps mean {statistics.mean(m['fps'] for m in ms):.1f}, p99 max {max(m['p99'] for m in ms):.2f}, worst max {max(m['worst'] for m in ms):.1f}, "
            f">33ms total {sum(m['over33'] for m in ms)}, bursts total {sum(m['bursts'] for m in ms)}; "
            f"goal (no frame > 33 ms, p99 < 20 in every run): {'MET' if ok else 'not met'}"
        )
        lines.append("")
    return "\n".join(lines)


def parse_setup(spec):
    name, _, rest = spec.partition(":")
    env, binary = {}, None
    for kv in filter(None, rest.split("+")):
        k, _, v = kv.partition("=")
        if k == "bin":
            binary = v
        else:
            env[k] = v
    return name, binary, env


def fly(binary, env, csv_path, secs):
    shot = csv_path.with_suffix(".png")
    e = dict(os.environ)
    # X11 (XWayland) unless the setup says wayland=1.
    if env.get("wayland") != "1":
        e.pop("WAYLAND_DISPLAY", None)
    e.update(
        {
            "BEVY_ASSET_ROOT": str(ROOT),
            "ATLAS_SCREENSHOT": str(shot),
            "ATLAS_SCREENSHOT_SECS": str(secs),
            "ATLAS_VIEW": "60,100,85,22,48,30",
            "ATLAS_FLY": "60,25",
            "ATLAS_FRAME_LOG": str(csv_path),
        }
    )
    e.update({k: v for k, v in env.items() if k != "wayland"})
    cage = ["systemd-run", "--user", "--scope", "-q", "-p", "MemoryMax=6G", "-p", "MemorySwapMax=0"]
    # The game's log beside the CSV (NO_COLOR: plain text).
    e["NO_COLOR"] = "1"
    with open(csv_path.with_suffix(".log"), "w") as log:
        subprocess.run(cage + ["timeout", str(int(secs) + 90), binary], env=e, cwd=ROOT, stdout=log, stderr=subprocess.STDOUT)
    shot.unlink(missing_ok=True)


def hitches(path):
    rows = load(path)
    i0 = playing_from(rows) or 0
    cols = ["installed", "installed_tris", "retired", "despawned", "window_moved", "queue", "building", "cull_changes", "select_ms", "install_ms", "queue_ms", "swap_ms", "window_ms"]
    cols = [c for c in cols if c in rows[0]]
    print("frame   t_s  frame_ms  " + "  ".join(cols) + "  top_systems")
    for i, r in enumerate(rows[i0 + SKIP:], i0 + SKIP):
        if r["frame_ms"] > HITCH_MS:
            vals = "  ".join(f"{r[c]:g}" for c in cols)
            print(f"{int(r['frame']):5} {r['t_s']:6.2f} {r['frame_ms']:8.1f}  {vals}  {r.get('top_systems', '')}  | gpu: {r.get('gpu_passes', '')}")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--setup", action="append", help="name[:VAR=val+...+bin=path] (repeatable; default: one 'current' setup)")
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--secs", type=float, default=25)
    ap.add_argument("--label", default=None, help="bench/<label> (default: a timestamp)")
    ap.add_argument("--bin", default="target/release/atlas")
    ap.add_argument("--analyze", help="summarise the CSVs in this directory")
    ap.add_argument("--hitches", help="list a CSV's frames over 33 ms")
    a = ap.parse_args()

    if a.hitches:
        hitches(a.hitches)
        return
    if a.analyze:
        results = {}
        for p in sorted(Path(a.analyze).glob("*.csv")):
            m = summarise(load(p))
            if m:
                results.setdefault(p.stem.rsplit("-", 1)[0], []).append((p.stem, m))
        print(report(results))
        return

    setups = [parse_setup(s) for s in (a.setup or ["current"])]
    out = ROOT / "bench" / (a.label or time.strftime("%Y%m%d-%H%M%S"))
    out.mkdir(parents=True, exist_ok=True)
    results = {name: [] for name, _, _ in setups}
    for n in range(1, a.runs + 1):
        for name, binary, env in setups:
            path = out / f"{name}-{n}.csv"
            for attempt in range(5):
                fly(str(ROOT / (binary or a.bin)), env, path, a.secs)
                m = summarise(load(path)) if path.exists() else None
                if m and not m["throttled"]:
                    break
                print(f"  {path.name}: {'throttled' if m else 'no log'}, again", file=sys.stderr)
            if m:
                results[name].append((path.stem, m))
                print(row_text(path.stem, m), flush=True)
    text = report(results)
    (out / "summary.txt").write_text(text + "\n")
    (out / "summary.json").write_text(json.dumps({k: [m for _, m in v] for k, v in results.items()}, indent=1))
    print("\n" + text)
    print(f"logs and summary in {out.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
