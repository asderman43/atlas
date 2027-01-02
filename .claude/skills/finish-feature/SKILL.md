---
name: finish-feature
description: Finish a feature branch - full checks, independent review, docs brought up to date, PR text for dev. Use when a branch's work is done.
---

1. `cargo test --workspace` and `cargo clippy --workspace --all-targets`, and
   `scripts/check_docs.py`. Then the checks
   the plan names (screenshots, benchmarks, golden digest).
2. `atlas-review` of this branch: `reviewer` gets the plan's path and the range `origin/dev...HEAD`, not how
   the work went. Fix real findings and run the checks again.
3. Start `docs-writer` if behaviour or structure changed: `docs/memory/`, and a
   `docs/decisions/` page for a choice someone will question later. Set the plan's status
   to `done`, remove its `## Now` and `branch:`, and move it to `docs/plans/done/`, fixing links to it.
4. Commit. Show the user the PR title and text: what changed, how it was checked, what
   isn't covered.
5. Push the branch and open the PR (`gh pr create --base dev`) only once the user says so.
   Merge it only if the user says so for this PR, once `ci` is green.
6. Once merged: `python scripts/notes.py done BRANCH`, what is left over goes on the list, a few sentences in the
   journal (skill `mia`). Say that a place is free and what is next in line. Ask whether the branch may be deleted.
