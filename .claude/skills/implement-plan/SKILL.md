---
name: implement-plan
description: Build an agreed plan from docs/plans/ task by task with the implementer and mechanic agents, checking and committing each one.
argument-hint: "[plan slug]"
disable-model-invocation: true
---

Build `docs/plans/<slug>.md`. You coordinate; the agents edit.

1. The plan must say `status: agreed` and have a `## Tasks` section. If not, stop and
   say which is missing.
2. Need a clean tree on a branch cut from `dev` (`feature/<slug>`). Uncommitted work
   that isn't yours: stop and ask. Run the tests once, so failures from before are known.
3. For each task, in order:
   - Start the agent it names. Pass the plan's path, the task number, the check.
   - When it reports, read the diff and run the check yourself.
   - Good: commit that task alone, and tick it in the plan.
   - A `mechanic` that stopped or failed: give it to `implementer`, once. If that fails
     too, stop and tell the user.
4. One agent changes files at a time, in this folder: make no worktrees or clones. Two
   tasks may overlap only if the plan says so and they share no file. If another session
   is changing this folder, wait or tell the user.
5. If the design turns out wrong, stop. Go back to the user; don't improvise a new one.
6. When all are done, do `/finish-feature`.
