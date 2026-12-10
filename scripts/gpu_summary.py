#!/usr/bin/env python3
"""GPU time per pass from frame logs taken with ATLAS_GPU_TIMES: median and
p95 of the total and of each pass that shows in the logged top 4.

    scripts/gpu_summary.py bench/exp1/*.csv
"""
import csv, statistics, sys, re

for path in sys.argv[1:]:
    rows = list(csv.DictReader(open(path)))
    i0 = next((i for i, r in enumerate(rows) if r["playing"] == "1"), 0)
    tot, passes, ms = [], {}, []
    for r in rows[i0 + 20:]:
        ms.append(float(r["frame_ms"]))
        g = r.get("gpu_passes", "")
        if not g:
            continue
        parts = [p.strip() for p in g.split(";") if p.strip()]
        tot.append(float(parts[0].split()[0]))
        for p in parts[1:]:
            v, name = p.split(" ", 1)
            name = re.sub(r"shadow pass directional light 0 cascade ", "shadow c", name)
            passes.setdefault(name, []).append(float(v))
    q = lambda xs, f: sorted(xs)[int(f * (len(xs) - 1))]
    name = path.rsplit("/", 1)[-1][:-4]
    detail = "  ".join(f"{k} {statistics.median(v):.2f}" for k, v in sorted(passes.items(), key=lambda kv: -statistics.median(kv[1])) if len(v) > len(tot) / 2)
    print(f"{name:16} fps {1000 * len(ms) / sum(ms):5.1f}  GPU total median {statistics.median(tot):5.2f} p95 {q(tot, .95):5.2f}  | {detail}")
