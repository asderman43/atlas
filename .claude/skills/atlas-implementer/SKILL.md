---
name: atlas-implementer
description: Build an agreed plan from docs/plans/ task by task with the implementer and mechanic agents, checking and committing each one. Use when the user says to build a plan they already agreed.
argument-hint: "[plan slug]"
---

Build `docs/plans/<slug>.md`. You coordinate; the agents edit.

1. The plan must say `status: agreed` and have a `## Tasks` section. If not, stop and
   say which is missing.
2. Need a clean tree on a branch cut from `dev` (`feature/<slug>`), with a place among the working branches
   (`python scripts/notes.py`). Uncommitted work
   that isn't yours: stop and ask. Run the tests once, so failures from before are known.
   If the branch isn't named after the plan, add `branch: <branch>` to its front matter.
3. For each task, in order:
   - Start the agent it names. Pass the plan's path, the task number, the check, and for hot code
     the number it must not fall behind.
   - When it reports, read the diff and run the check yourself.
   - Good: commit that task alone, and tick it in the plan, with its `## Now` brought up to date.
   - A `mechanic` that stopped or failed: give it to `implementer`, once. If that fails
     too, stop and tell the user.
4. Run tasks in parallel only if the plan says so and they share no file.
5. What an agent noticed but left alone goes on the list (skill `mia`), not into this branch.
6. If the design turns out wrong, stop. Go back to the user; don't improvise a new one.
7. When all are done, do `/finish-feature`.

A single change without a plan: give it to `implementer` with the file, the change and the check
written out, or do it yourself by `docs/guides/writing-code.md`.
