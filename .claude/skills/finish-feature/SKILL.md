---
name: finish-feature
description: Finish a feature branch - full checks, independent review, docs brought up to date, PR text for dev. Use when a branch's work is done.
---

1. `cargo test --workspace` and `cargo clippy --workspace --all-targets`, and
   `scripts/check_docs.py --base origin/dev`, as CI runs it: a doc this branch made stale
   goes to `docs-writer` in step 3. Then the checks
   the plan names (screenshots, benchmarks, golden digest).
2. Start `reviewer` with the plan's path and the range `dev...HEAD`. Don't describe how
   the work went. Fix real findings and run the checks again.
3. Start `docs-writer` if behaviour or structure changed: `docs/memory/`, and a
   `docs/decisions/` page for a choice someone will question later. Set the plan's status
   to `done`, remove its `## Now` and `branch:`, and move it to `docs/plans/done/`, fixing links to it.
4. Commit. Show the user the PR title and text: what changed, how it was checked, what
   isn't covered.
5. Push the branch and open the PR (`gh pr create --base dev`) only once the user says so.
   Never merge it yourself.
