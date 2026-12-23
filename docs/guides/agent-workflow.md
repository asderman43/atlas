---
status: current
updated: 2026-12-23
code: [.claude, CLAUDE.md]
---

# Working with agents

## The loop

1. **`/plan-feature <idea>`**: talk it through with the planner, in the main
   conversation on Opus. It reads the memory files, sends out researchers if needed,
   and writes `docs/plans/<slug>.md`. You say yes or no.
2. The `task-planner` (Sonnet) breaks the agreed plan into tasks, each with its check.
3. **`/implement-plan <slug>`** in a *new* session, on `feature/<slug>`. Mechanical tasks
   go to `mechanic` (Haiku), the rest to `implementer` (Sonnet). One commit per task.
4. **`/finish-feature`**: full checks, an independent `reviewer` (Opus), docs updated, PR
   text. You say when to push, and you merge.

`/research <question>` works by itself and leaves a sourced note in `docs/research/`.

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
| `master` | works, playable, tagged | PR from `dev` |
| `dev` | integration, tests green | PR from a feature branch, squashed |
| `feature/`, `fix/`, `docs/<slug>` | one plan or fix | commits |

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

1. `rustup component add rust-analyzer`. On Linux a distribution package works too; it
   must be on PATH.
2. The plugin `rust-analyzer-lsp` from `claude-plugins-official`. `.claude/settings.json`
   enables it but doesn't download it.
3. `gh auth login`, for PRs.
4. Restart the app, so it sees the new PATH and plugin.

**In the desktop app, agents, skills and hooks come from the main checkout**, even for a
session in a worktree (seen 2026-12-23). While the main checkout is on a branch without
`.claude/agents/`, no session has them and the push guard is off. Switch it to a branch
that has them, or open a separate clone as its own folder. `CLAUDE.md` does come from the
worktree.

LSP is for symbols: definitions, references, callers. Grep is for shaders, docs, comments
and `ATLAS_*` names, which rust-analyzer doesn't read. Its first index of Bevy is slow.
