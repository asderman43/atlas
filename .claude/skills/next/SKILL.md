---
name: next
description: Say where the work stands across all branches and plans, and suggest the one thing to do next. Use when the user asks where we are, what's next, what is open, or wants to continue work from another branch or machine. Not for a plain "go on" on this branch.
---

1. `git fetch`, then `bash .claude/hooks/brief.sh` for this branch.
2. Look wider:
   - branches by last commit, `origin` too: `git for-each-ref --sort=-committerdate`.
     One pushed from the other machine is only on `origin`;
   - the `status` of each file in `docs/plans/`, and its `## Now` if it has one;
   - open PRs: `gh pr list`. Without `gh`, say you couldn't look;
   - `python scripts/check_docs.py` (`python3` on Linux).
3. Answer in at most ten lines: what is in progress, what waits for the user, what is only on
   this machine. Then suggest **one** next step and why. Finish begun work before new work.
4. Going on with a branch: with a clean tree, switch to it and `git pull --ff-only`. With
   uncommitted work, say what it is and ask. Never discard or stash it.

Change nothing else. Start the step once the user says so.
