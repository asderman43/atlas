---
status: agreed
updated: 2026-12-25
branch: experiment/culling-speed
---

# Experiment: how fast can the culling pass be

## Now

- Agreed by the user's order of 2026-12-25; the points it left open are filled in below.
- No results yet. They go in a note `culling-speed` in `docs/research/`, made with the first numbers.

## The question

The user's words: make the culling pass (`words`) faster than its 0.9 ms without missing more
chunks. Make it 100 times faster; if that is impossible, explain why and prove it.

- Cut from `feature/culling-metadata`, not `dev`. No PR.
- Tests are not rewritten: neither those in `crates/visibility` nor the harness's scenes, truth
  and score. New ones may be added beside them.

## Baseline

`words` as it is on `feature/culling-metadata`: three runs of all 21 scenes on this machine, on
the same day as whatever is compared with it.

## Measured

- **Time**: "frame ms" of `isosurface_bench -- culling`, middle and worst; runs one at a time.
  Processor time apart from time waited, where a method uses more than one core.
- **Misses**: chunks and ppm over the 21 scenes, late frames. They come from chance, so runs are
  added up, and a difference inside the spread between runs counts as none.

## Good enough

- 100 times is 9 us a pass. Anything faster than now that misses no more is kept.
- A method that is quicker by sending fewer lines has to show its misses, or it is no gain.

## Stop

At 9 us, or after three methods in a row that bring nothing. Then the bound: what a pass has to
do at least, counted, against what this processor can do in 9 us.
