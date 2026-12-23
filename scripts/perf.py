#!/usr/bin/env python3
"""Performance runs under fixed conditions, compared with statistics (docs/guides/perf-tooling.md).

    scripts/perf.py run                                         # 5 flights of the current code
    scripts/perf.py run --label pools --setup base --setup new:ATLAS_DEFAULT_POOLS=1
    scripts/perf.py run --setup old:bin=bench/old-atlas --setup new          # two builds
    scripts/perf.py run --setup plain --setup perf:features=perf             # built with features
    scripts/perf.py run --replay recordings/2026-12-12_14-03-09 --runs 3     # a recorded session
    scripts/perf.py run --setup t:features=tracy --tracy --runs 1            # with a Tracy capture (+ tracy_report.py)
    scripts/perf.py run --setup before:rev=HEAD~1 --setup after             # a commit against the tree
    scripts/perf.py bench --setup before:rev=HEAD --setup after --runs 5     # microbenchmarks (CPU only)
    scripts/perf.py compare bench/pools                         # summarise and compare again
    scripts/perf.py compare bench/pools --json                  # the same as JSON on stdout

A setup is name[:VAR=val+VAR2=val+bin=path+rev=gitref+features=a,b]:
environment for the game, a binary to use, a commit to build (in a worktree
under bench/.trees, into bench/.target: the first such build compiles Bevy
there, minutes and a few GB, once), or features to build with. Every setup's binary
is built (or copied) once into bench/<label>/bin/ before the first run, so
the runs measure exactly those builds even if the tree changes meanwhile.

Every run: X11 (WAYLAND_DISPLAY unset), no vsync, no frame cap (--cap keeps
the game's), a fresh world, a 6 GB memory cage, recorded (ATLAS_RECORD) to
bench/<label>/<setup>-<n>/ with its report.txt. Scenario: a flight (the
fixed view, ATLAS_FLY 60,25, --secs long) or --replay DIR (the recording's
camera path and keys). Before each run the GPU cools to --cool °C (at most
3 minutes). Setups alternate run by run, so drift in the machine hits them
alike. A run is done again (twice at most) when the compositor throttled it
(most frames ~1 s, or held at 60 fps with the GPU under 70% busy) or the
GPU throttled for heat.

The comparison takes each run's numbers (fps, frame-time percentiles,
hitches, CPU cores busy, GPU busy...), gives each setup the median over its
runs, and against the first setup the difference of medians with a 95%
bootstrap interval over runs: "better"/"worse" when the interval leaves
out 0, else "within noise". Runs are the unit: frames in a run aren't
independent. The laptop GPU varies ±30% run to run, so few runs prove
little; 5 is the default. Writes summary.txt and summary.json.

`bench` runs examples/isosurface_bench (mesher, generator, LOD, culling,
window move; no GPU) built per setup, alternating, `--json` each, and
compares every timing the same way (faster / slower / within noise).
Standard library only.
"""

import argparse
import csv
import json
import os
import random
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SKIP = 20  # playing frames left out at the start: still settling
HITCH_MS = 33.0
VIEW = "60,100,85,22,48,30"
CAGE = ["systemd-run", "--user", "--scope", "-q", "-p", "MemoryMax=6G", "-p", "MemorySwapMax=0"]
THERMAL = 0x8 | 0x20 | 0x40 | 0x80  # hw slowdown, sw/hw thermal, power brake
POWER_CAP = 0x4

# metric: (label, better when higher?, verdict given?)
METRICS = {
    "fps": ("fps", True, True),
    "p50": ("p50 ms", False, True),
    "p95": ("p95 ms", False, True),
    "p99": ("p99 ms", False, True),
    "p999": ("p99.9 ms", False, True),
    "worst": ("worst ms", False, True),
    "over8": ("frames > 8.3 ms", False, True),
    "over16": ("frames > 16.6 ms", False, True),
    "over33": ("frames > 33 ms", False, True),
    "bursts": ("hitch bursts", False, True),
    "startup_s": ("start-up s", False, True),
    "cpu_cores": ("CPU cores busy", False, False),
    "gpu_util": ("GPU busy %", False, False),
    "gpu_mhz": ("GPU MHz", True, False),
    "gpu_c": ("GPU max °C", False, False),
    "allocs": ("allocations/frame", False, True),
    "rss_mb": ("memory MB (end)", False, True),
}


def log(*a):
    print(*a, file=sys.stderr, flush=True)


# ---- setups and builds -------------------------------------------------------

def parse_setup(spec):
    name, _, rest = spec.partition(":")
    s = {"name": name, "env": {}, "bin": None, "features": None}
    for kv in filter(None, rest.split("+")):
        k, _, v = kv.partition("=")
        if k == "bin":
            s["bin"] = v
        elif k == "rev":
            s["rev"] = v
        elif k == "features":
            s["features"] = v
        elif k == "profile":
            s["profile"] = v
        else:
            s["env"][k] = v
    return s


GAME = {"target": "atlas", "build": []}
BENCH = {"target": "isosurface_bench", "build": ["--example", "isosurface_bench"]}


def worktree(rev):
    """A checkout of rev under bench/.trees (made once, moved to rev)."""
    sha = subprocess.run(["git", "rev-parse", "--verify", rev + "^{commit}"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.strip()
    path = ROOT / "bench/.trees" / sha[:12]
    if not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(["git", "worktree", "add", "--detach", str(path), sha], cwd=ROOT, check=True, stdout=subprocess.DEVNULL)
    return path, sha


def prepare_binaries(setups, out, kind=GAME):
    """Each setup's binary, built or copied into out/bin once. rev= builds a
    commit in a worktree under bench/.trees, into bench/.target."""
    bindir = out / "bin"
    bindir.mkdir(parents=True, exist_ok=True)
    built = {}
    for s in setups:
        dest = bindir / s["name"]
        if s["bin"]:
            shutil.copy2(ROOT / s["bin"], dest)
        else:
            key = (s.get("rev") or "", s["features"] or "", s.get("profile") or "release")
            if key not in built:
                tree, label, target = ROOT, "tree", ROOT / "target"
                if s.get("rev"):
                    tree, sha = worktree(s["rev"])
                    label = sha[:12]
                    s["sha"] = sha
                    # Never this tree's target/: cargo hashes workspace crates by
                    # their path in the workspace, so two checkouts share
                    # artifacts, and older sources then look fresh (a later
                    # `cargo run` here would run the other commit's code).
                    # Commits share bench/.target (Bevy compiles there once);
                    # their files are touched so cargo can't take them as fresh.
                    target = ROOT / "bench/.target"
                    now = time.time()
                    for f in tree.rglob("*"):
                        if f.is_file() and ".git" not in f.parts and f.suffix in (".rs", ".toml"):
                            os.utime(f, (now, now))
                cmd = ["cargo", "build", "--profile", key[2], "--message-format=json-render-diagnostics"] + kind["build"] + (["--features", key[1]] if key[1] else [])
                log(f"building ({label}):", " ".join(cmd))
                res = subprocess.run(cmd, cwd=tree, check=True, stdout=subprocess.PIPE, text=True, env=dict(os.environ, CARGO_TARGET_DIR=str(target)))
                # The executable cargo names for this build: the uplifted
                # copy (target/release/...) may still be another tree's.
                exe = None
                for line in res.stdout.splitlines():
                    try:
                        msg = json.loads(line)
                    except ValueError:
                        continue
                    if msg.get("reason") == "compiler-artifact" and msg.get("executable") and msg["target"]["name"] == kind["target"]:
                        exe = msg["executable"]
                if not exe:
                    sys.exit(f"cargo named no executable for {kind['target']}")
                keep = bindir / f".build-{label}-{key[1] or 'default'}-{key[2]}"
                shutil.copy2(exe, keep)
                built[key] = keep
            shutil.copy2(built[key], dest)
        s["path"] = dest
    return setups


# ---- the machine -------------------------------------------------------------

def gpu_temp():
    try:
        out = subprocess.run(["nvidia-smi", "--query-gpu=temperature.gpu", "--format=csv,noheader,nounits"], capture_output=True, text=True, timeout=10)
        return float(out.stdout.split()[0])
    except (OSError, ValueError, IndexError, subprocess.TimeoutExpired):
        return None


def cool_down(limit, most=180):
    t = gpu_temp()
    if t is None or t <= limit:
        return 0.0
    start = time.time()
    log(f"  GPU at {t:.0f} °C: cooling to {limit:.0f}")
    while time.time() - start < most:
        time.sleep(5)
        t = gpu_temp()
        if t is None or t <= limit:
            break
    return time.time() - start


# ---- a run -------------------------------------------------------------------

def run_once(setup, out_dir, a):
    if out_dir.exists():
        shutil.rmtree(out_dir)
    e = dict(os.environ)
    e.pop("WAYLAND_DISPLAY", None)
    e.update({"ATLAS_NOVSYNC": "1", "ATLAS_FRESH": "1", "ATLAS_RECORD": str(out_dir), "NO_COLOR": "1"})
    if a.fps_cap is not None:
        e["ATLAS_FPS_CAP"] = str(a.fps_cap)
    elif not a.cap:
        e["ATLAS_FPS_CAP"] = "0"
    if a.replay:
        e["ATLAS_REPLAY"] = str(Path(a.replay).resolve())
        secs = replay_secs(a.replay)
    else:
        secs = a.secs
        e.update({"ATLAS_VIEW": a.view, "ATLAS_FLY": a.fly, "ATLAS_SCREENSHOT": str(out_dir) + ".png", "ATLAS_SCREENSHOT_SECS": str(secs)})
    if a.hitch_ms:
        e["ATLAS_RECORD_HITCH_MS"] = str(a.hitch_ms)
    e.update(setup["env"])
    capture = None
    if a.tracy:
        tool = ROOT / "tools/bin/tracy-capture"
        if not tool.exists():
            sys.exit("--tracy: run scripts/setup_tracy.sh first")
        capture = subprocess.Popen([str(tool), "-o", str(out_dir) + ".tracy", "-f"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    with open(str(out_dir) + ".log", "w") as game_log:
        subprocess.run(CAGE + ["timeout", str(int(secs) + 120), str(setup["path"])], env=e, cwd=ROOT, stdout=game_log, stderr=subprocess.STDOUT)
    if capture:
        try:
            capture.wait(timeout=60)  # it ends when the game disconnects
        except subprocess.TimeoutExpired:
            capture.terminate()
        # The capture's frame-by-frame breakdown beside it (<run>.tracy.txt).
        if Path(str(out_dir) + ".tracy").exists():
            subprocess.run([sys.executable, str(ROOT / "scripts/tracy_report.py"), str(out_dir) + ".tracy", "--hitch-ms", str(a.hitch_ms or 33)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    Path(str(out_dir) + ".png").unlink(missing_ok=True)
    if (out_dir / "frames.csv").exists():
        subprocess.run([sys.executable, str(ROOT / "scripts/record_report.py"), str(out_dir), "--no-html"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return metrics(out_dir)


def replay_secs(d):
    p = Path(d)
    p = p / "frames.csv" if p.is_dir() else p
    rows = [r for r in csv.DictReader(open(p)) if r.get("playing") == "1"]
    return float(rows[-1]["t_s"]) - float(rows[0]["t_s"]) if rows else 30.0


def num(v):
    try:
        return float(v)
    except (TypeError, ValueError):
        return float("nan")


def metrics(run_dir):
    """A run's numbers from its recording, or None."""
    p = run_dir / "frames.csv"
    if not p.exists():
        return None
    rows = list(csv.DictReader(open(p)))
    i0 = next((i for i, r in enumerate(rows) if r["playing"] == "1"), None)
    if i0 is None:
        return None
    play = rows[i0 + SKIP:]
    if len(play) < 30:
        return None
    ms = [num(r["frame_ms"]) for r in play]
    s = sorted(ms)
    q = lambda f: s[min(len(s) - 1, int(f * len(s)))]
    bursts, run = 0, 0
    for x in ms + [0.0]:
        if x > HITCH_MS:
            run += 1
        else:
            bursts += run >= 3
            run = 0
    m = {
        "frames": len(ms),
        "startup_s": num(rows[i0]["t_s"]),
        "fps": 1000 * len(ms) / sum(ms),
        "p50": q(0.5), "p95": q(0.95), "p99": q(0.99), "p999": q(0.999), "worst": s[-1],
        "over33": sum(x > HITCH_MS for x in ms), "bursts": bursts,
        "over8": sum(x > 1000 / 120 for x in ms), "over16": sum(x > 2000 / 120 for x in ms),
        "rss_mb": num(play[-1].get("rss_mb")),
    }
    os_ms = [(num(r.get("cpu_ms")), num(r.get("os_ms"))) for r in play]
    os_ms = [(c, w) for c, w in os_ms if c == c and w == w and w > 0]
    if os_ms:
        m["cpu_cores"] = sum(c for c, _ in os_ms) / sum(w for _, w in os_ms)
    for col, key, f in (("gpu_util", "gpu_util", statistics.median), ("gpu_mhz", "gpu_mhz", statistics.median), ("gpu_c", "gpu_c", max), ("allocs", "allocs", statistics.median)):
        v = [num(r.get(col)) for r in play]
        v = [x for x in v if x == x]
        if v:
            m[key] = f(v)
    reasons = [int(r["gpu_reasons"], 16) for r in play if r.get("gpu_reasons", "").startswith("0x")]
    if reasons:
        m["thermal_share"] = sum(bool(x & THERMAL) for x in reasons) / len(reasons)
        m["power_cap_share"] = sum(bool(x & POWER_CAP) for x in reasons) / len(reasons)
    # The compositor throttles a window it isn't showing to ~1 fps; some runs
    # also came out held at 60 fps with the GPU half idle (2026-12-12): a
    # cap from outside the game, not its own cost.
    m["compositor"] = (sum(x > 500 for x in ms) > 0.3 * len(ms)
                       or (16.0 < m["p50"] < 17.5 and m.get("gpu_util", 100) < 70))
    m["degraded"] = m["compositor"] or m.get("thermal_share", 0) > 0.05
    return m


# ---- comparing ---------------------------------------------------------------

def bootstrap_diff(a, b, n=4000, seed=1):
    """95% interval of median(b) - median(a), resampling runs."""
    rng = random.Random(seed)
    d = sorted(statistics.median(rng.choices(b, k=len(b))) - statistics.median(rng.choices(a, k=len(a))) for _ in range(n))
    return d[int(0.025 * n)], d[int(0.975 * n) - 1]


def compare(results):
    """results: {setup: [metrics]} (runs kept, degraded left out) -> summary dict."""
    names = list(results)
    summary = {"setups": {}, "compare": {}}
    for name in names:
        runs = [m for m in results[name] if not m.get("degraded")]
        med = {}
        for k in METRICS:
            v = [m[k] for m in runs if k in m and m[k] == m[k]]
            if v:
                med[k] = statistics.median(v)
        summary["setups"][name] = {"runs": results[name], "median": med, "kept": len(runs)}
    base = names[0]
    for name in names[1:]:
        out = {}
        for k, (_, higher, verdict) in METRICS.items():
            a = [m[k] for m in results[base] if not m.get("degraded") and k in m and m[k] == m[k]]
            b = [m[k] for m in results[name] if not m.get("degraded") and k in m and m[k] == m[k]]
            if len(a) < 2 or len(b) < 2:
                continue
            lo, hi = bootstrap_diff(a, b)
            diff = statistics.median(b) - statistics.median(a)
            if not verdict:
                word = ""
            elif lo > 0 or hi < 0:
                word = "better" if (diff > 0) == higher else "worse"
            else:
                word = "within noise"
            base_med = statistics.median(a)
            out[k] = {"diff": diff, "lo": lo, "hi": hi, "pct": 100 * diff / base_med if base_med else None, "verdict": word}
        summary["compare"][name] = out
    return summary


def text(summary, conditions):
    lines = [f"conditions: {conditions}", ""]
    names = list(summary["setups"])
    keys = [k for k in METRICS if any(k in s["median"] for s in summary["setups"].values())]
    lines.append(f"{'median over runs':20}" + "".join(f"{n[:14]:>15}" for n in names))
    for k in keys:
        lines.append(f"{METRICS[k][0]:20}" + "".join(f"{summary['setups'][n]['median'].get(k, float('nan')):15.2f}" for n in names))
    lines.append(f"{'runs kept':20}" + "".join(f"{summary['setups'][n]['kept']:>9} of {len(summary['setups'][n]['runs']):<3}" for n in names))
    if summary["compare"] and min(s["kept"] for s in summary["setups"].values()) < 3:
        lines.append("")
        lines.append("NOTE: fewer than 3 runs kept for a setup: the intervals are rough (a bootstrap over 2 runs only knows them)")
    for name, cmp_ in summary["compare"].items():
        lines.append("")
        lines.append(f"{name} against {names[0]} (difference of medians, 95% bootstrap interval over runs):")
        for k, c in cmp_.items():
            pct = f"{c['pct']:+6.1f}%" if c["pct"] is not None else ""
            lines.append(f"  {METRICS[k][0]:20} {c['diff']:+9.2f} {pct:>8}  [{c['lo']:+8.2f}, {c['hi']:+8.2f}]  {c['verdict']}")
    lines.append("")
    for name, s in summary["setups"].items():
        for i, m in enumerate(s["runs"], 1):
            flags = (" DEGRADED (compositor)" if m.get("compositor") else " DEGRADED (GPU thermal)" if m.get("degraded") else "")
            lines.append(f"{name}-{i}: {m['fps']:6.1f} fps  p50 {m['p50']:5.2f}  p99 {m['p99']:6.2f}  worst {m['worst']:6.1f}  >33 {m['over33']:3}"
                         + (f"  cpu {m['cpu_cores']:.1f}" if "cpu_cores" in m else "") + (f"  gpu {m['gpu_util']:.0f}% {m['gpu_mhz']:.0f} MHz {m['gpu_c']:.0f} °C" if "gpu_util" in m else "") + flags)
    return "\n".join(lines)


# ---- commands ----------------------------------------------------------------

def cmd_run(a):
    setups = [parse_setup(s) for s in (a.setup or ["current"])]
    if len({s["name"] for s in setups}) != len(setups):
        sys.exit("setup names must differ")
    out = ROOT / "bench" / (a.label or time.strftime("%Y%m%d-%H%M%S"))
    out.mkdir(parents=True, exist_ok=True)
    prepare_binaries(setups, out)
    conditions = {
        "scenario": f"replay {a.replay}" if a.replay else f"flight {a.fly} from {a.view}, {a.secs:g} s",
        "runs": a.runs, "frame_cap": a.fps_cap if a.fps_cap is not None else "game's" if a.cap else "off", "cool_to_c": a.cool, "x11": True, "novsync": True, "fresh": True,
        "setups": {s["name"]: {"env": s["env"], "bin": s["bin"], "features": s["features"], "profile": s.get("profile")} for s in setups},
    }
    (out / "conditions.json").write_text(json.dumps(conditions, indent=1))
    results = {s["name"]: [] for s in setups}
    for n in range(1, a.runs + 1):
        for s in setups:
            d = out / f"{s['name']}-{n}"
            for attempt in range(3):
                waited = cool_down(a.cool)
                m = run_once(s, d, a)
                if m and not m["degraded"]:
                    break
                log(f"  {d.name}: {'degraded (compositor)' if m and m['compositor'] else 'degraded (GPU thermal)' if m else 'no recording'}{', again' if attempt < 2 else ''}")
            if m:
                m["cooled_s"] = round(waited, 1)
                results[s["name"]].append(m)
                log(f"{d.name}: {m['fps']:.1f} fps, p50 {m['p50']:.2f}, p99 {m['p99']:.2f}, worst {m['worst']:.1f} ms, {m['over33']} over 33"
                    + (f", GPU {m['gpu_util']:.0f}% {m['gpu_c']:.0f} °C" if "gpu_util" in m else ""))
    finish(out, results, conditions, a.json)


def cmd_bench(a):
    setups = [parse_setup(s) for s in (a.setup or ["current"])]
    out = ROOT / "bench" / (a.label or time.strftime("bench-%Y%m%d-%H%M%S"))
    out.mkdir(parents=True, exist_ok=True)
    prepare_binaries(setups, out, BENCH)
    conditions = {"kind": "bench", "section": a.section or "all", "runs": a.runs,
                  "setups": {s["name"]: {"bin": s["bin"], "rev": s.get("rev"), "sha": s.get("sha"), "features": s["features"]} for s in setups}}
    (out / "conditions.json").write_text(json.dumps(conditions, indent=1))
    for n in range(1, a.runs + 1):
        for s in setups:
            path = out / f"{s['name']}-{n}.json"
            cmd = [str(s["path"])] + ([a.section] if a.section else []) + [f"--json={path}"]
            with open(out / f"{s['name']}-{n}.log", "w") as f:
                subprocess.run(cmd, cwd=ROOT, stdout=f, stderr=subprocess.STDOUT, env=dict(os.environ, **s["env"]))
            log(f"{path.name}: {'ok' if path.exists() else 'FAILED (see the .log)'}")
    finish_bench(out, conditions, a.json)


def finish_bench(out, conditions, as_json):
    runs = {}
    for f in sorted(out.glob("*.json")):
        stem = f.stem
        if stem in ("summary", "conditions") or "-" not in stem:
            continue
        name = stem.rsplit("-", 1)[0]
        runs.setdefault(name, []).append(json.loads(f.read_text())["metrics"])
    order = [k for k in conditions.get("setups", {}) if k in runs] + [k for k in runs if k not in conditions.get("setups", {})]
    if not order:
        sys.exit(f"{out}: no runs")
    names = list(dict.fromkeys(k for n in order for r in runs[n] for k in r))
    med = {n: {k: statistics.median([r[k] for r in runs[n] if k in r]) for k in names if any(k in r for r in runs[n])} for n in order}
    summary = {"conditions": conditions, "setups": {n: {"runs": runs[n], "median": med[n]} for n in order}, "compare": {}}
    lines = [f"microbenchmarks (isosurface_bench, {conditions.get('section', 'all')}), median ms over runs", ""]
    lines.append(f"{'':44}" + "".join(f"{n[:12]:>13}" for n in order) + ("   change vs " + order[0] if len(order) > 1 else ""))
    base = order[0]
    for k in names:
        row = f"{k[:44]:44}" + "".join(f"{med[n].get(k, float('nan')):13.3f}" for n in order)
        for n in order[1:]:
            a_ = [r[k] for r in runs[base] if k in r]
            b_ = [r[k] for r in runs[n] if k in r]
            if len(a_) >= 2 and len(b_) >= 2 and med[base].get(k, 0) > 0.005:
                lo, hi = bootstrap_diff(a_, b_)
                diff = med[n][k] - med[base][k]
                word = "faster" if hi < 0 else "slower" if lo > 0 else "within noise"
                summary["compare"].setdefault(n, {})[k] = {"diff": diff, "lo": lo, "hi": hi, "pct": 100 * diff / med[base][k], "verdict": word}
                row += f"   {n}: {100 * diff / med[base][k]:+6.1f}% {word}"
        lines.append(row)
    compared = sum(len(v) for v in summary["compare"].values())
    if compared:
        lines += ["", f"{compared} timings compared at 95%: about {max(1, round(0.05 * compared))} may cross by chance (an A/A run, a commit against itself, gave 1 of 35); trust a change that repeats, or several related timings moving together"]
    if len(order) > 1 and min(len(runs[n]) for n in order) < 3:
        lines += ["", "NOTE: fewer than 3 runs a setup: the intervals are rough"]
    (out / "summary.json").write_text(json.dumps(summary, indent=1))
    t = "\n".join(lines)
    (out / "summary.txt").write_text(t + "\n")
    if as_json:
        print(json.dumps(summary, indent=1))
    else:
        print(t)
        print(f"\nruns and summary in {out}")


def cmd_compare(a):
    out = Path(a.dir)
    conditions = json.loads((out / "conditions.json").read_text()) if (out / "conditions.json").exists() else {}
    if conditions.get("kind") == "bench":
        return finish_bench(out, conditions, a.json)
    order = list(conditions.get("setups", {}))
    results = {}
    for d in sorted((p for p in out.iterdir() if p.is_dir() and (p / "frames.csv").exists()), key=lambda p: (p.name.rsplit("-", 1)[0], int(p.name.rsplit("-", 1)[1]) if p.name.rsplit("-", 1)[-1].isdigit() else 0)):
        m = metrics(d)
        if m:
            results.setdefault(d.name.rsplit("-", 1)[0], []).append(m)
    if not results:
        sys.exit(f"{out}: no runs")
    results = {k: results[k] for k in order if k in results} | {k: v for k, v in results.items() if k not in order}
    finish(out, results, conditions, a.json)


def finish(out, results, conditions, as_json):
    summary = compare(results)
    summary["conditions"] = conditions
    (out / "summary.json").write_text(json.dumps(summary, indent=1))
    t = text(summary, conditions.get("scenario", "?"))
    (out / "summary.txt").write_text(t + "\n")
    if as_json:
        print(json.dumps(summary, indent=1))
    else:
        print(t)
        print(f"\nruns, reports and summary in {out}")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run", help="run setups and compare them")
    r.add_argument("--setup", action="append", help="name[:VAR=val+...+bin=path+features=a,b] (repeatable; first is the baseline)")
    r.add_argument("--runs", type=int, default=5)
    r.add_argument("--secs", type=float, default=25, help="flight length")
    r.add_argument("--fly", default="60,25", help="flight velocity (ATLAS_FLY)")
    r.add_argument("--replay", help="a recording to play back instead of the flight")
    r.add_argument("--label", help="bench/<label> (default: a timestamp)")
    r.add_argument("--cool", type=float, default=60, help="GPU °C to cool to before each run")
    r.add_argument("--cap", action="store_true", help="keep the game's frame cap")
    r.add_argument("--fps-cap", type=float, help="hold the frame rate to this (ATLAS_FPS_CAP), e.g. 120 for a 120 Hz display")
    r.add_argument("--view", default=VIEW, help="start view x,y,z,fx,fy,fz (ATLAS_VIEW)")
    r.add_argument("--hitch-ms", type=float, help="the recordings' hitch threshold (ATLAS_RECORD_HITCH_MS)")
    r.add_argument("--tracy", action="store_true", help="capture each run with tools/bin/tracy-capture (needs a setup with features=tracy)")
    r.add_argument("--json", action="store_true", help="print the summary as JSON")
    m = sub.add_parser("bench", help="run builds of the microbenchmarks (examples/isosurface_bench) against each other")
    m.add_argument("--setup", action="append", help="name[:bin=path+rev=gitref] (repeatable; first is the baseline)")
    m.add_argument("--runs", type=int, default=5)
    m.add_argument("--section", choices=["culling", "bands", "foliage"], help="one section only")
    m.add_argument("--label", help="bench/<label>")
    m.add_argument("--json", action="store_true")
    c = sub.add_parser("compare", help="summarise and compare a bench directory again")
    c.add_argument("dir")
    c.add_argument("--json", action="store_true")
    a = ap.parse_args()
    {"run": cmd_run, "bench": cmd_bench, "compare": cmd_compare}[a.cmd](a)


if __name__ == "__main__":
    main()
