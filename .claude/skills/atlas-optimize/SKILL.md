---
name: atlas-optimize
description: Make one part of the game 100x faster or smaller in memory, or prove with numbers why the ceiling is lower. Use when the user wants something much faster, smoother or smaller, or asks why it can't be.
argument-hint: "[what, and time or memory]"
---

The aim is 100 times. Either it is reached, or the note says why this is the ceiling. "It is fast
enough" is the user's to say, not yours.

Read `docs/guides/optimizing.md`, and the `docs/research/` note of the area: someone has probably
been there.

1. **Agree, in a few lines:** the part, time or which memory, the scene, whether the output may change,
   what good enough is. Nothing said about the output: it stays the same to the bit.
2. **Does it matter?** Measure the whole, by parts. If this part is 5 % of the frame, 100 times faster
   saves 5 %. Say so, and name what would pay. Go on if the user still wants it.
3. **Where?** A try goes on `experiment/<slug>` by the skill `experiment`, which has the steps (baseline,
   one method at a time, every result written down). It takes one of the three places; all
   taken: ask which is parked, or put it on the list with the baseline you measured (skill `mia`).
4. **Start `optimizer`** with the part, the baseline and its command, the digest or test that proves
   sameness, and the note to write. One at a time: two would spoil each other's timings.
5. **Check it yourself:** run old and new in turn, and the proof of sameness.
6. **The ceiling.** Below 100 times, the note must have the four parts of "proving the ceiling". Send
   it back if *proven* is said of something estimated.
7. **Tell the user:** before, after, how many times, what it cost in memory or in clarity, the
   ceiling in one sentence, and what would break it.
8. What is worth keeping is built on `feature/<slug>` by a plan. Ten times slower to read for
   2 % isn't worth keeping.
