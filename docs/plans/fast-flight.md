---
status: done
updated: 2027-01-01
branch: fix/fast-flight
---

# Fast flight without stutter

The user, 2026-12-31: "it is lagging af", flying at about 1,500 units a second with `--view-distance 16`.

## Now

- **Done.** Each frame compared all old chunks with all wanted ones (`swap`, `swap_risen`, `build_order`, `out_of_sight`,
  `looked_through`); hundreds of each in a fast flight. `Nest` (`crates/world/src/nest.rs`) looks up ancestors instead. What is
  swapped, built and drawn is the same.
- About ten frames over 25 ms are left in the 8 s after the start, at 1,800 units a second. Not looked into: none of the stream's own timed
  steps is slow in them.

## Measured

Release, 12 s over new land, 1920x1080, vsync off, cap 80, frame latency 1, by turns on a quiet machine:
`--view=-2800,130,-500,-2000,110,-1750 --fly=960,-1500 --frame-log x.csv --screenshot x.png --screenshot-after 12`.

| | 8 km | 12 km | 16 km |
|---|---|---|---|
| frames over 25 ms, before | 127 | 163 | 263 (another build was running) |
| frames over 25 ms, after | 19 | 29 | 21 |
| middle and 99 % frame, before, ms | 14.6, 46.8 | 14.7, 44.5 | 17.6, 50.6 |
| middle and 99 % frame, after, ms | 12.5, 29.2 | 12.6, 33.2 | 12.5, 32.1 |

"Before" at 8 and 12 km is 8c0db7d, with seven levels; the eighth made no difference there (97 and 167 to 112 and 172, one run each).
`swap_ms` a frame at 16 km, after the first 4 s: 9.8 to 0.4. Memory: one more set of nodes for the length of a call, a few tens of KB by count (not measured).

Pictures standing still (peak at 8 and 16 km, plain at 16 km): 0 pixels differ.
