---
status: current
updated: 2027-01-02
code: [.claude, CLAUDE.md]
---

# Working with agents

## The chat

Open a chat in the repo and say what you want in plain words. It starts with a brief (branch,
what is only on this machine, the plan and its "Now") and picks the skill itself; the table is
in `CLAUDE.md`. You can also type a skill's name.

| Say or type | Get |
|---|---|
| "Mia, how are we doing", `/mia` | what is open everywhere, and one suggestion |
| "Mia, note that ...", "remind me to ..." | a line on her list |
| "Stefan, how does ... work", "where should ... go" | an answer from the code and its docs |
| "Lajos, the forest looks dull" | what hurts, and up to three ways to cure it, with pictures |
| "make ... 100x faster", `/atlas-optimize` | that, or the proof of how far it can go |
| "go on" | the next item in the plan's "Now" |
| "try which way is fastest", `/experiment` | methods scored, on a branch that is never merged |
| `/handoff` | "Now" written, everything committed, the branch pushed |

**Changing machines.** Type `/handoff` before you leave. At the other one, open a chat and say
"go on with `feature/<slug>`": it fetches and switches. A chat's history and Claude's private
memory stay on the machine they were made on; only what is pushed travels. Typing `/handoff`
is your yes to push that one branch, so Claude can't start it by itself.

**`## Now`** sits under the title of a branch's plan: done, in progress, next, doubts, at most
ten lines, replaced each time. The brief finds the plan by the branch's name, or by a
`branch:` line in its front matter. To see the brief yourself: `bash .claude/hooks/brief.sh`.

A chat reads `.claude/` and `CLAUDE.md` from the branch that is checked out: a branch cut
before these were in `dev` doesn't have them until `dev` is merged into it.

## The team

**To talk to** (skills, in the chat): **Stefan**, the architect; **Lajos**, the art director; **Mia**, the
assistant. Each has notes that every branch shares (below). What describes the code is in `docs/memory/`, as it
must match the branch.

**For the work:**

| Skill | Does | Starts |
|---|---|---|
| `/atlas-researcher` | finds out what others do | `researcher` (Sonnet) |
| `/atlas-planner` | designs with you, to a plan you agree to | `architect` (Opus) for large ones, `task-planner` (Sonnet) |
| `/atlas-implementer` | builds an agreed plan | `implementer` (Sonnet), `mechanic` (Haiku) |
| `/atlas-artist` | textures, models, weights, animation | `artist` (Opus) |
| `/atlas-review` | errors, weak solutions, speed, memory | `reviewer`, `architect` (Opus) |
| `/atlas-optimize` | 100 times faster or smaller, or why not | `optimizer` (Opus) |

Why it is so: [the decision](../decisions/2027-01-02-a-team-and-three-branches.md).

## Three branches, and the notes

At most three branches are worked on. They stand on Mia's list under "Working on", and
`.claude/hooks/guard-branch.sh` refuses agents a new `feature/`, `fix/`, `docs/` or `experiment/` branch that
isn't there, and an old one while all three are taken. Whatever else comes up is a line under Later, or Soon if it is wanted next. To start something new, one of the
three is merged or parked. What can't wait gets `; exception: why` at the end of its line, if you say so.

**The notes lie outside the repository,** in `atlas-notes` beside the main checkout:

| File | Holds |
|---|---|
| `TODO.md` | the working branches, Soon, Later, Parked, Done |
| `journal/YYYY-MM.md` | what happened, decisions, stories |
| `stefan.md` | how to decide on structure, technologies, thoughts on networking |
| `lajos.md` | what you said about the look, how to get there, art waiting on branches |

Every branch and worktree sees the same ones, at once, and they aren't published. You can open and edit them
yourself. If the list can't be read after that, the start of a chat says which line. Agents go through `scripts/notes.py`, which lets one
chat write at a time. **They don't travel by git:** the other machine has its own until you sync the
folder (`git config atlas.notes FOLDER` names another place), and there is no copy but yours.

## The loop

1. **`/atlas-planner <idea>`**: talk it through with the planner, in the main
   conversation on Opus. It reads the memory files, sends out researchers if needed,
   and writes `docs/plans/<slug>.md`. You say yes or no.
2. The `task-planner` (Sonnet) breaks the agreed plan into tasks, each with its check.
3. **`/atlas-implementer <slug>`** in a *new* session, on `feature/<slug>`. Mechanical tasks
   go to `mechanic` (Haiku), the rest to `implementer` (Sonnet). One commit per task.
4. **`/finish-feature`**: full checks, an independent `reviewer` (Opus), docs updated, PR
   text. You say when to push and when to merge.

`/atlas-researcher <question>` works by itself and leaves a sourced note in `docs/research/`.

Skip all this for small things: just ask.

## Why it is set up this way

- **The plan is a file** because agents don't see your conversation. It also lets the
  building start with a clean context.
- **Every task has a check.** An agent that can test its own work corrects itself; one
  that can't hands the checking to you.
- **The model follows the check.** Haiku is fine where the compiler or a test proves the
  result. Where a wrong answer could look right, use Sonnet or better.
- **The reviewer didn't write the code** and isn't told how it went, so it isn't
  inclined to agree.
- **Few agents.** Each starts from nothing and costs tokens. Parallel ones pay off for
  separate questions, not for parts of one change.
- **Workers can't start agents**, so the cost stays visible in the main session.
- **`CLAUDE.md` is short** because it is loaded into every session and every worker.
  Knowledge goes in `docs/memory/`, read when needed.

## Habits that help

- Start a new session for a new task. Old context costs money and misleads.
- If you have corrected the same thing twice, start again with a better request.
- Give the wanted result and how to see it ("the seam at this view is closed"), not
  only the change.
- When an agent keeps making a mistake, fix the cause: a test first, then a hook, then a
  line in the memory file. `CLAUDE.md` last.
- Read the diff. A report says what the agent believes it did.

## Branches

| Branch | Holds | Changes by |
|---|---|---|
| `master` | the release: works, playable, tagged; only what the game needs | PR from `release/<commit>`, made by `scripts/release.py` |
| `dev` | integration, tests green | PR from a feature branch, squashed |
| `feature/`, `fix/`, `docs/<slug>` | one plan or fix | commits |

**Releasing.** `python scripts/release.py --check` takes `dev`'s files, leaves out docs, tools,
scripts, examples, CI and everything for Claude, checks that what is left builds, and
puts it on a branch `release/<commit>` on top of the last release. It prints the commands that push
it and open the PR. What ships is the list in `ships` in that script: a new top-level folder the
game needs must be named there. Never merge `dev` into `master`, which brings the rest along, nor
`master` into another branch, which deletes the rest there.

**What checks what.** The same for you and for agents, on Linux and Windows:

| When | What runs |
|---|---|
| each commit (`.githooks/commit-msg`) | `scripts/check_changed.py`: tests of the changed crates and those over them, a check of the game, the docs. A message starting with `wip:` skips it |
| each push (`.githooks/pre-push`) | refuses `master`, `dev`, and dropping commits already pushed |
| each PR (`.github/workflows/ci.yml`) | all tests and clippy on Ubuntu and Windows, the docs, no `bevy` in the pure crates. Not PRs into `master` |

The first commit in a new clone builds everything and is slow; a worktree shares the main
checkout's build ([shared-build](shared-build.md)). `git commit
--no-verify` skips the hook: only a branch rule on GitHub, asking for the check `ci`, can't
be skipped. Shaders are checked by none of these: run the game.

`.claude/hooks/guard-push.sh` refuses agents a push to `master` or `dev` and any force
push. It covers Bash, PowerShell and the desktop app's terminal tool. It catches slips
only; a branch rule on GitHub is the real lock. Agents writing at the same time each get
their own worktree.

**Agents missing in an app worktree?** The desktop app can start a worktree session with
`--project-config-root` set to the main checkout. The agents, skills and hook then seem to
come from the branch checked out *there*, not from the worktree's: two trials in worktrees
loaded none, while a separate clone loaded them all. The guard is missing too in such a
session. Until the main checkout's branch has `.claude/`, work in a separate clone.

## Setting up a machine

0. `git config core.hooksPath .githooks`, once per clone (its worktrees share it).
1. `rustup component add rust-analyzer`. On Linux a distribution package works too; it
   must be on PATH.
2. The plugin `rust-analyzer-lsp` from `claude-plugins-official`. `.claude/settings.json`
   enables it but doesn't download it.
3. `gh auth login`, for PRs.
4. Restart the app, so it sees the new PATH and plugin.

For Rust symbols always LSP; `docs/guides/writing-code.md` says how, and when Grep is right.
Its first index of Bevy is slow.
