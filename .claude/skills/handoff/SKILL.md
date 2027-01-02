---
name: handoff
description: Save where the work stands, commit and push the feature branch, so a new chat on any machine can go on.
argument-hint: "[anything the next chat should know]"
disable-model-invocation: true
---

The next chat sees only what is pushed. The user typing this command is their yes to commit
and push this one branch.

1. On `master` or `dev`: stop. Offer a `feature/` branch; it needs a place (skill `mia`).
2. `git status`. A merge with open conflicts: don't commit, abort or resolve it now. Say what is open and that it stays on
   this machine, write that on the list (skill `mia`), and go to step 7.
   Else commit what this chat changed. For any file it didn't make, say what it is
   and ask whether it goes in. Never commit secrets, saves or build output.
3. Write `## Now` in the branch's plan, just under its title, replacing the old one. At most
   10 lines: done, in progress (and what is broken), next, doubts. Give what the diff
   doesn't show: what was tried and dropped, and why. No plan for the branch: make a short
   one in `docs/plans/` with `status: open` and `branch: <branch>` in its front matter, and
   list it in `docs/README.md`.
   What came up and isn't this branch's goes on the list (skill `mia`).
4. Something learned that stays true goes in `docs/memory/`, not in "Now".
5. Run `python scripts/check_docs.py` (`python3` on Linux). Commit. Unfinished work gets a
   message starting with `wip:`, and "Now" says what fails.
6. `git push -u origin <branch>`. Refused: say why, and stop. Never force.
7. A few sentences in the journal (skill `mia`) about the day. The notes (`python scripts/notes.py where`) don't travel by git: if the list has something the other machine
   must know, say so.
8. Reply with the branch, the last commit, and: "On the other machine, open a chat in atlas
   and say *go on with <branch>*."
