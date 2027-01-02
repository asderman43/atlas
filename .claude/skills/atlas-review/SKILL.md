---
name: atlas-review
description: Have finished or half-finished work reviewed by someone who didn't write it - errors, weak solutions, structure, speed and memory. Use when the user asks for a review, a second opinion or criticism of a branch, a diff, a plan or a piece of code, and inside finish-feature.
argument-hint: "[branch, plan or files; nothing for this branch]"
---

1. **What is reviewed?** A branch: the range `origin/dev...BRANCH`, its plan, and what is
   uncommitted on it. A plan: its path.
   Code in place: the files. Uncommitted work: `git diff HEAD`, and new files by name.
2. **Who?** A diff or code: `reviewer`. A plan or a structure: `architect`. Both only if the change is large
   and moves the structure. Pass what to review and nothing about how the work went or what
   you think of it.
3. **Check what comes back.** Open each finding's place and see for yourself. Findings can be
   wrong; say which you don't agree with, and why.
4. **Numbers.** If hot code changed, there must be a before and after from this machine
   (`docs/guides/optimizing.md`, "Measuring"). None: run it, or say it is missing. "Should be faster" is
   not a number.
5. **Report** to the user, worst first, in plain words: what goes wrong, when, how bad. Then what was
   good enough to copy, if anything. At most ten points; the rest in a line.
6. **Fix** only if asked, or if this is part of `/finish-feature`. What isn't this branch's fault goes on
   the list (skill `mia`).
