---
name: experiment
description: Find out by trying which method works best, scored by numbers, on a branch that is never merged. Use when the user wants to compare approaches, find the fastest or smallest way, or when a design depends on a measurement nobody has.
argument-hint: "[the question]"
---

An experiment ends in an answer, not in code to merge.

1. **Agree first**, in `docs/plans/<slug>.md` (`status: agreed` once the user says yes,
   `branch: experiment/<slug>`), at most a page: the question, the baseline, the scenes, what
   is measured, what counts as good enough, when to stop. Look in `docs/research/` for what
   was tried before.
2. **Measure the baseline** before writing any method.
3. Work on `experiment/<slug>`, cut from `dev`; it takes one of the three places (skill `mia`). One method at a time. First show that it is
   right, then how fast it is. Commit freely.
4. **Write each result down at once** in `docs/research/<slug>.md`: method, numbers, machine,
   command, kept or dropped and why. Dropped ones too, or they get tried again. Never compare
   numbers from two machines.
5. Runs that could use much memory go in a cage (`docs/memory/lod-streaming.md`, "Memory").
6. Stop at the condition agreed in step 1, or when three methods in a row bring nothing. Tell
   the user the winner, by how much, and what is unsure.
7. The winner gets a plan of its own (`/atlas-planner`) and is built on `feature/<slug>` in
   parts someone can review. The note in `docs/research/` goes with it; the experiment branch
   isn't merged.
