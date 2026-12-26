---
status: agreed
updated: 2026-12-25
branch: experiment/culling-speed
---

# Experiment: how fast can the culling pass be

## Now

- Agreed by the user's order of 2026-12-25; the points it left open are filled in below.
- Done: 0.93 ms to 0.40 a pass in the scenes, 1.4 to 0.5 in the game, misses no worse on the ground.
  Lines don't look for trees any more (the user, 2026-12-25), so a tree over a ridge can be missing. Numbers, what was dropped, and why not a hundred
  times: `docs/research/culling-speed.md`.
- Not reached: 9.4 us. This method can't on this machine; that nothing could is not proven.
- Next: the user says whether this goes into `feature/culling-metadata`. Built on that branch's
  `523c506`, in commits that can be read one by one.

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
