---
status: proposed
updated: 2026-12-31
branch: fix/fast-flight
---

# Fast flight without stutter

The user, 2026-12-31: "it is lagging af", flying at about 1,500 units a second with `--view-distance 16`.

## Now

- **Unfinished: written, never compiled or tested.** The commit is marked WIP.
- Cause of a good part: each frame compared all old chunks with all wanted ones (`swap`, `swap_risen`, `build_order`,
  `out_of_sight`, `looked_through`). `crates/world/src/nest.rs` (`Nest`) looks up ancestors instead; all five use it now.
- Next: `cargo test -p atlas-world`, `cargo test -p atlas`, build release, fly again as below, then compare pictures with `dev`.
- `swap` is about a third of a slow frame. Find the rest with `--features profile` or `tracy` (`docs/guides/perf-tooling.md`).

## Measured before the fix

Release, 12 s over new land, a far cache of its own, 1920x1080, vsync off, cap 80, frame latency 1:
`--view=-2800,130,-500,-2000,110,-1750 --fly=960,-1500 --frame-log x.csv --screenshot x.png --screenshot-after 12`.

| | 8 km | 12 km | 16 km |
|---|---|---|---|
| frames over 25 ms, seven levels (8c0db7d) | 112 | 172 | - |
| frames over 25 ms, eight levels (dev, 37f4970) | 97 | 167 | 263 |
| `swap_ms` a frame, eight levels, after the first 4 s | 6.8 | 7.4 | 9.8 |

At 100 units a second and 16 km no frame was over 25 ms once the world was there.
