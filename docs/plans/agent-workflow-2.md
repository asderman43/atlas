---
status: agreed
updated: 2026-12-25
branch: feature/checks
---

# Plan: the agent workflow, second version

## Now

- 2027-01-02: skills renamed and a team added, by the user's wish: [the decision](../decisions/2027-01-02-a-team-and-three-branches.md).
  Skill names further down are the old ones.
- Phase 1 (the chat) is in a PR from `feature/agent-chat`, with `docs/guides/writing-code.md` and the
  rust-analyzer rule, asked for on the way. The brief runs in real sessions on Windows; not yet
  tried on Linux. rust-analyzer misses calls through `ResMut`: the rule says to Grep as well.
- Phase 2 is built on `feature/checks`, cut from it: `check_changed.py`, git hooks, CI. The hooks
  are tested on Windows. CI has never run: it needs the PR.
- Next: stop on one machine and go on at the other; PR for phase 2, once CI is green the ruleset
  asking for `ci`; then `guard-push.sh` can go; then phase 3.
- Open: does the culling branch land whole or in parts; who sets the GitHub ruleset.

## The plan

The first version (`docs/plans/repo-and-agent-workflow.md`) is in use: a short `CLAUDE.md`,
`docs/memory/`, six agents, four skills. This plan keeps what works, fixes what two days of
use showed to be weak, and gives the reason for each choice.

It replaces section D of the first plan, and the format hook and CI in its phase 3b. The
file splits and the formatting commit stay there.

Settled with the user, 2026-12-25:

- **Both systems.** The Linux laptop is the main machine, Windows the one at home. CI runs on
  both, and everything here must work on both.
- **The chat comes first.** Working by chat, set up by files in this repo, matters more than
  the rest of the plan.

## In short

0. **You talk to one chat in plain words.** Files in the repo tell it where things stand, which
   step comes next and which agents to use. You can stop on one machine and go on at the other.
1. **Aim for the most relevant context, not the most context.** Keep sessions under about
   200k tokens. Yours have reached 966k.
2. **Knowledge goes from high level to low level in five layers**, each read only when needed.
3. **One writer per change.** Other agents read, research, review or do mechanical work.
4. **Agents are specialised by role, not by topic.** Topic knowledge is in files any agent
   can read. One new agent: `profiler`.
5. **Rules move from prose into types, tests, git hooks and CI**, wherever a machine can
   check them. This is the largest gap today.

## What "prove" means here

These are engineering claims, so none is proved as a theorem is. Each choice below follows
from numbered premises, each premise says how strong its evidence is, and "What would prove
this wrong" gives the result that would overturn it.

## Premises

Strength: **measured here**, **study**, **vendor** (the maker's advice, few numbers),
**arithmetic**.

| # | Premise | Strength |
|---|---|---|
| P1 | A model uses its context less reliably as it grows, even with difficulty held fixed. All 18 models tested did, and one irrelevant but similar passage already hurt | study [1], not on code |
| P2 | Every turn sends the whole context again, so a session's input is about turns × context size. Caching makes it cheaper, not free | arithmetic |
| P3 | An agent starts without your conversation. It has its prompt, `CLAUDE.md`, git status and what you pass | vendor docs [2] |
| P4 | Splitting work helps where the parts are independent and hurts where they are sequential: +81% on a parallel finance task, −39% to −70% on a sequential planning one | study [3]; its coding runs had only 20 tasks each |
| P5 | Every edit contains decisions nobody wrote down. Two writers make conflicting ones | argument [4], no numbers |
| P6 | Repository context files raise cost by about 20%. Generated ones don't help; ones written by developers did better than generated ones. Overviews didn't help agents find files sooner | study [5], Python only |
| P7 | Agents do follow the instructions in such files | study [5] |
| P8 | Prose is advice. A program that refuses is a rule | by definition |
| P9 | Errors multiply over steps unless something catches them | arithmetic, below |

**P9 in numbers.** Say each step is right 90% of the time, independently. Ten steps in a row
are all right 0.9¹⁰ = 35% of the time. Add a check that catches 90% of mistakes, and one
retry: a step is then right 0.9 + 0.1 × 0.9 × 0.9 = 98.1% of the time, and ten steps 83%.
The 90% is only an example. The point holds for any value: over a long task, a check on each
step is worth more than a slightly better model.

## What the first version shows

Measured 2026-12-25 from this repo, GitHub and the 51 local session logs of this project
(9 main, 42 agents). Edits through the shell are recognised by pattern, so those counts are
approximate.

| # | Finding | Meaning |
|---|---|---|
| F1 | 3 source edits used the `Edit` or `Write` tool. In 29 of the 30 sessions that changed source, the edits went through the shell (`sed`, Python, heredocs) | A hook on `Edit` or `Write` would miss nearly every change. The first plan's format hook is one |
| F2 | The longest main session peaked at 816k tokens. Its five forks each peaked between 695k and 966k | P1 and P2 at their worst: a fork copies the whole conversation |
| F3 | Started: `mechanic` 21 times, `task-planner` 5, `reviewer` 4, `researcher` 2, `docs-writer` 1, **`implementer` 0** | Work needing judgement was written in the main session |
| F4 | `docs/memory/foliage.md` names `CullData::bounds` and "the sight walk". No Rust file contains `CullData` any more | An agent reading it is misled. The checker can't see this |
| F5 | `check_docs.py` prints 13 warnings, 11 of them "its code changed after", and exits 0 | A warning that is always there gets ignored |
| F6 | `dev` and `master` are unprotected, there are no rulesets, and there is no CI | Nothing outside the agent's own machine checks anything |
| F7 | `guard-push.sh` refused a harmless command that only contained the text of a push | It parses text, so it can also miss a push written in an unusual way |
| F8 | The culling rewrite is 24 commits, 78 files, +4354 −11 305 lines. It has no file in `docs/plans/` | The biggest change skipped the plan step, and will be hard to review as one diff |
| F9 | Warm test runs: voxel, mesh, world and visibility 4 to 10 s each. `cargo check --workspace`: 15 s | Checking every commit is affordable |

## The chat

**Claim.** The chat is where you decide; the repo is where the work is remembered. A chat
should be something you can close at any moment without losing anything.

**Why.** A chat gets worse and dearer as it grows (P1, P2), so it has to end. Its history and
Claude's private memory stay on the machine they were made on; only what is pushed reaches the
other one. So whatever the next chat needs must be in the repo. On 2026-12-25 it was not: the
culling branch had one unpushed commit, and its brief, `culling-prompt.md`, was not in git.

### What it looks like

```
you     (open a chat on the laptop)
        > on feature/water. Plan: water, agreed. Now: task 3 of 7, the flow step.
        > Next: the mesh of the surface. Nothing uncommitted.
you     go on
claude  builds task 3, runs its check, commits; then task 4 ...
you     the water looks too flat, I want waves
claude  That changes the design, not this task. Two ways: ... I'd take the first.
you     ok, first
claude  puts it in the plan, goes on
you     /handoff
claude  writes "Now" in the plan, commits, pushes. "Go on from any machine."
```

You don't need to know the agents' names. You say what you want; the chat chooses the step.

### What each kind of chat is for

| You say something like | The chat does | Skill | Ends with |
|---|---|---|---|
| "where are we", "what's next" | reads plans, branches and PRs, suggests one thing | `/next` **new** | a suggestion |
| "I want water again" | asks, recommends, writes the design | `/plan-feature` | a plan you said yes to |
| "what do other engines do" | sends researchers | `/research` | a note with sources |
| "find the fastest way to…" | tries methods, scores them | `/experiment` **new** | numbers and a winner |
| "build it" | one task after another, each checked | `/implement-plan` | commits |
| "is it ready" | checks, review, docs, PR text | `/finish-feature` | a PR for you to merge |
| "I'm stopping" | saves where things stand | `/handoff` **new** | a pushed branch |
| a small fix, a question | just does it | none | the fix |

Planning and building are separate chats: the discussion of rejected ideas is noise to the
one who builds (P1). Everything else may follow on in the same chat while it is small.

### The files that make it work

| File | Does | Loaded |
|---|---|---|
| `.claude/hooks/brief.sh`, on `SessionStart` | prints branch, plan, its "Now", uncommitted and unpushed work. At most 15 lines | every chat, by itself |
| `CLAUDE.md`, a section "In a chat" | the table above in about eight lines, so plain words lead to the right skill | every chat |
| `.claude/skills/next/SKILL.md` | the wider view: all plans by status, open PRs, stale docs | when used |
| `.claude/skills/handoff/SKILL.md` | writes "Now", commits, pushes the feature branch | only when you type it |
| `.claude/skills/experiment/SKILL.md` | the experiment path of section 2 | when used |
| `## Now` in each plan | done, in progress, next, open doubts. At most 10 lines, replaced each time, never added to | through the brief |

**"Now" is part of the plan, not a file of its own,** because the plan is on the branch. Change
branch and you get the right one; two features never overwrite each other's state.

**Typing `/handoff` is your permission to push that feature branch.** So it can't start by
itself (`disable-model-invocation`), and `master` and `dev` stay refused.

### Choices

- **The main chat leads, not an "orchestrator" agent.** A subagent can't talk with you; it only
  reports back. The one you talk to must be the main session.
- **Skills, not a custom main agent.** The settings page doesn't describe an `agent` setting
  [11]. Skills and `CLAUDE.md` work the same in the terminal and in the desktop app, which has a
  Linux beta for Ubuntu and Debian [12].
- **No chat program of our own.** It would rebuild what Claude Code does and need upkeep. The
  repo only needs to steer it.
- **A brief from a hook, not an instruction to go and look.** A hook always runs (P8), and 15
  lines are cheaper than an agent finding the same out.

## 1. Context: the most relevant, not the most

**Claim.** For each step, load the smallest set of facts that is enough to do it right.

**Why.** Too little and the agent guesses (P3). Too much and it uses what it has less well
(P1), at a higher price on every later turn (P2). So quality rises with relevant facts and
falls with irrelevant ones, and filling the window is never the goal in itself.

### Five layers, high level to low level

| Layer | Holds | Loaded | Size now or aim |
|---|---|---|---|
| 0 `CLAUDE.md` | how to work, traps, where to look | always | 78 lines; stay under 100 |
| 1 `docs/memory/<topic>.md` | how one area works, what must stay true | when touching the area | 1 to 5 KB |
| 2 `//!` header of a file | what this file is for, what it promises | when opening the file | 2 to 10 lines |
| 3 Types and signatures, by `LSP` | the exact contract, who calls it | when using a symbol | a few lines |
| 4 The code | the truth | when changing it | the function, not the file |

**Why layers.** An always-loaded fact is paid for on every turn of every session and agent;
one loaded when needed is paid for only there. So a fact belongs in layer 0 only if almost
every task needs it, or if missing it breaks something silently. P6 adds that long overviews
in layer 0 don't earn their price.

**Why the lower layer wins.** Code can't be out of date about itself; prose can (F4). Where
two layers disagree, believe the lower one and fix the upper one. For the same reason, memory
files should hold what the code can't say (why, what must stay true, what breaks) and leave
out what `LSP` can answer (lists of functions and fields).

### Rules for sessions

- **One session, one task.** Research, plan, build and review are separate sessions joined
  by files.
- **At about 150k tokens, write down where things stand and start a new session.** 200k is the
  limit to respect, not a target. These numbers are a judgement: the studies show a slope, not
  a cliff.
- **Never fork a session above 100k.** Start a fresh agent with a written brief (F2).
- **Hand over an exploration when** (tokens it reads − tokens it returns) × turns left ×
  cached price is more than the agent's start-up cost. In practice: many files to read, a short
  answer, and much work still to come. A lookup of one symbol never qualifies.
- **Long output goes to a file.** Read the summary or the failing lines.

## 2. From an idea to a diff

| Step | Result | Level | Who | Passes when |
|---|---|---|---|---|
| Research | `docs/research/<topic>.md` | what is possible | `researcher` | claims have sources |
| Design | `docs/plans/<slug>.md` | what and why | you and the main session | **you say yes** |
| Tasks | `## Tasks` in the plan | which files, which check | `task-planner` | each has one command that proves it |
| Build | one commit per task | code | one writer | the check passes |
| Review | findings | the diff against the plan | `reviewer` | no real bug left |
| Record | `docs/memory/`, a decision page | what is true now | `docs-writer` | no dead names |

**Why high level first.** A wrong design makes every line under it wrong, while a wrong line is
one line. So the cheapest place to find a mistake is the highest level where it shows, and that
is where your own attention is worth most.

**Why files between steps.** P3: an agent doesn't see the conversation. A file also survives
the end of a session, and lets the next one start small.

**When to skip it.** If the change fits in a sentence, just ask for it. The steps cost more
than they catch there.

**Experiments, a new path.** The culling rewrite was a search for a method that works, which a
task list can't describe in advance (F8). For those:

1. Write the question, how methods are scored, and when to stop, in a short plan.
2. Try things on `experiment/<slug>`. Commit freely. This branch is never merged.
3. Record the numbers and the winner in `docs/research/`.
4. Plan the winner normally and build it on `feature/<slug>` in reviewable parts.

This keeps the freedom to try things and still gives a diff someone can review.

## 3. The agents

**Claim.** A separate agent is worth it only if it needs something the main session can't give
itself: a clean context, independence, fewer powers, or a cheaper model.

| Agent | What only a separate agent gives | Model | Change |
|---|---|---|---|
| `researcher` | keeps many pages out of the main context; topics run in parallel | sonnet | none |
| `task-planner` | reads widely, returns a list | sonnet | none |
| `mechanic` | cheap, and a check proves its result | haiku | none; the most used |
| `reviewer` | has not seen the reasoning, so doesn't inherit it | opus | also check section 5's rules |
| `docs-writer` | reads code and docs side by side | sonnet | also remove dead names |
| `implementer` | a clean context for one independent task | sonnet | **on trial** |
| `profiler` | benchmark and Tracy output is long; runs must be alone on the machine | sonnet | **new** |

**One writer.** Code that must fit together is written by one agent, one task after another
(P4, P5). Your logs agree: judgement work stayed in the main session (F3). Parallel writers
only for tasks that share no file and no new interface, each in its own worktree.

**`implementer` on trial.** It has never been used. Judgement tasks go to the main session, in
a fresh session with the plan. If two more features pass without needing `implementer`,
delete it: an unused description still costs context.

**`profiler`.** Performance is a stated goal in atlas and its runs have rules of their own:
release builds only, nothing else running, the memory cage, before and after on the same view.
It runs them, returns a small table and the command used, and edits nothing.

### Why not a mesher agent, a generator agent, a rendering agent

- A topic agent differs from another only in what it knows. That knowledge already sits in
  `docs/memory/`, and any agent can read it, so the topic agent adds nothing.
- Its prompt would be a second copy of the memory file, and two copies drift apart (F4 shows
  that even one does).
- Real changes cross topics. Culling touched the mesher, the LOD code and rendering. With topic
  agents, that is three writers on one change, which P5 warns against.

A role can't be replaced this way: reading a file doesn't make a reviewer independent.

## 4. Enforcement: check the event, not the text

**Claim.** Checks belong in git and on GitHub, not in hooks on Claude's tools.

**Why.** A tool hook sees one way of making a change, and here nearly all changes take another
(F1). Every change to the repo passes through a commit, and every shared change through a push.
Git hooks run at exactly those points, for agents and people, whatever tool made the edit. And
git tells a `pre-push` hook which branches are really being pushed, so nothing has to be guessed
from text (F7).

| Where | Checks | Cost |
|---|---|---|
| `.githooks/commit-msg` (not `pre-commit`, which can't see `wip:`) | tests of the changed crates and those that depend on them; `cargo check` for the game; `check_docs.py` | seconds to about half a minute (F9) |
| `.githooks/pre-push` | refuses `master`, `dev` and forced updates | instant |
| GitHub CI, on PRs | all tests, clippy, docs; formatting once the format commit is in | minutes, off your machine |
| GitHub ruleset on `dev`, `master` | PR required, CI green, no force push | the only real lock |

- `scripts/check_changed.py` holds the map from changed paths to checks, so agents, the hook and
  people run the same thing. A change in `voxel` tests every crate above it.
- A commit that starts with `wip:` skips the tests, for experiments. CI still checks the PR.
- CI runs on Ubuntu and Windows, both on every PR. Two systems, because each hides the other's
  mistakes: paths and line endings on Windows, `/proc` and system libraries on Linux.
- Turning it on is one command per clone: `git config core.hooksPath .githooks`.
- A local hook can be skipped with `--no-verify`. That is why the ruleset exists. The repo is
  public, so rulesets should be free to use.
- `guard-push.sh` goes once `pre-push` and the ruleset both work, not before.
- The hook tests your working files, not only what is staged. Commit whole changes.

### Both systems

| Point | Now | Do |
|---|---|---|
| Hook scripts | bash on both; Windows uses the one from Git | keep bash; no PowerShell copy |
| Line endings | `.gitattributes` covers only `*.sh`; Windows checks files out as CRLF | add `.githooks/* text eol=lf`, or the hooks fail |
| Executable bit | Windows doesn't set it; Linux skips a hook without it | `git update-index --chmod=+x` when adding them |
| Python | `python` on Windows, `python3` on Linux | hooks try `python3`, then `python`, and check that it runs |
| Rust version | not pinned, so clippy can differ between machines | `rust-toolchain.toml` |
| Bevy on Ubuntu in CI | needs system packages | the `apt-get` line from Bevy's own list [13] |
| Benchmarks | `perf.py` and `fps_bench.py` use `systemd-run`, so Linux only | `profiler` works on the laptop; on Windows it says so and stops |
| Numbers | two different machines | write the machine beside each; never compare across them |

## 5. Code that an agent can get right

**Claim.** Put each rule at the strongest level that can hold it:
**type > test > git hook or CI > comment at the spot > memory file > `CLAUDE.md`**.

**Why.** Left of "comment", breaking the rule is noticed by a machine. From there on, someone
must remember it (P8), which fails more often as context grows (P1).

Today's traps in `CLAUDE.md`, by that order:

| Trap | Held by now | Move to |
|---|---|---|
| Inside-out mesh | test `triangles_and_normals_face_away_from_the_solid` | done |
| `APRON` and chunk seams | test `chunks_mesh_seamlessly` | done |
| Generator is pure | test `a_block_matches_the_window_where_they_overlap` | done |
| Pure crates without `bevy` | their `Cargo.toml` files; nothing stops an addition | CI: fail if `cargo tree` for a pure crate shows `bevy` itself |
| Every edit is recorded | memory; three callers outside tests must each call `record` | one function that edits and records, the only public way to edit |
| Window or world coordinates | memory; both are plain `IVec3` | types `WindowPos` and `WorldPos`, starting at `EditStore` and `Terrain` |
| New mesh needs its `Aabb` | partly: builders return them together | one function that inserts both |
| Never block on a mesh | memory | stays prose; a reviewer's question |

The coordinate types touch the most code. They need a design of their own and a benchmark.

Habits for the code itself:

- **Say it at the spot.** 88 of 97 Rust files start with a `//!` header. The rest are `main.rs`,
  two test files and the six files in `regions/`. Add the missing ones.
- **Names that can be searched.** One word for one thing, in code and docs.
- **Small files, one idea.** An agent that needs one function should not load 1430 lines. The
  splits are in the first plan.
- **A failing test says what broke**: which chunk, expected, got. That message is all the next
  attempt has to work with.

## 6. Memory that stays true

F4 and F5 are one problem: whether a doc is still true is judged by its date.

1. **Dead names fail the check.** `check_docs.py` collects names in backticks from
   `docs/memory/` that look like Rust (`CullData::bounds`) and fails if no source file has them.
   This would have caught F4. A short allow-list covers names from Bevy and removed things.
2. **`verified: <commit>` replaces the date test.** It means "someone compared this with the code
   at that commit". A later change to its `code` paths makes it stale.
3. **Stale warns on a branch and fails in a PR**, only for docs whose code that PR changed. That
   makes the warning rare enough to matter.
4. **Small rules that point to the file.** The first plan said to add `.claude/rules/` only if
   agents skipped the memory files. In 3 of 7 main sessions that changed source, no memory file
   was named before the first change. That is a rough measure: one of the three was writing those
   files. So try it on `crates/world` first. The rule holds one line, "read
   `docs/memory/generator.md` first", not a copy. Claude Code loads it when a matching file is
   read, but not when a file is only changed by `sed`.

## Order

Each phase is a branch and a PR into `dev`. The chat comes first, then the most protection for the least work.

| # | Phase | Done when | Undo |
|---|---|---|---|
| 1 | **The chat**: brief, `/next`, `/handoff`, `/experiment`, "Now", the section in `CLAUDE.md` | work stopped on one machine is picked up on the other by saying "go on" | delete the files |
| 2 | CI on both systems, `check_changed.py`, git hooks, then the ruleset | a PR with a broken test can't merge; a push to `dev` is refused on both; the harmless command in F7 passes | unset `core.hooksPath` |
| 3 | Dead names, `verified:`, correct the 11 stale docs | the check fails on `CullData`, then passes once fixed | revert |
| 4 | `profiler`, the `.claude/rules` trial, judgement tasks to the main session in `/implement-plan` | one real feature built this way | delete the files |
| 5 | Traps into types and tests, one PR each | each trap broken on purpose is caught | revert that PR |

The culling branch should land before phase 5, which changes the same Rust code. Phases 1 to 4
touch none of it and don't have to wait.

**Left out on purpose:** agent teams and swarms (P4, P5), topic agents (section 3), a vector
index of the code (`LSP` and Grep are exact and never stale), tests after every edit (a commit is
early enough), and generated overviews (P6).

## What would prove this wrong

Look again after three features, using the same measurements as above.

| Choice | Overturned if |
|---|---|
| Sessions under 200k | longer sessions need no more corrections than short ones |
| One writer | parallel writers finish an independent pair of tasks sooner, with no more review findings |
| Separate reviewer | in three features it finds nothing the tests or you hadn't found |
| Tests before each commit | commits often use `wip:` or `--no-verify` to avoid the wait |
| Rules that point to memory | sessions still change source without reading the memory file |
| `profiler` | used less than twice |
| "Now" and `/handoff` | you still explain where things stand when a chat starts |

## Risks

- **More process than one person needs.** Phases 1 to 3 are worth having alone; stop there if
  the rest feels heavy.
- **CI is slow the first time.** Building Bevy takes long without a cache. Cache it, and run the
  pure crates first so that most failures show early.
- **The dead-name check cries wolf.** Start with `Type::name` patterns only.
- **Thin evidence.** Two days of logs from one project, and studies that are mostly not about
  Rust. Hence the table above.

## Questions for you

1. Does the culling branch land as one PR, or in parts?
2. May the ruleset be set up on GitHub? It changes a repo setting, so you would either do it or
   tell me to.

## Sources

Read 2026-12-25 through a fetching agent. [3], [5], [1] and the hooks page are long, and their
last parts were read only as summaries.

1. Chroma, "Context Rot", 2025: https://www.trychroma.com/research/context-rot
2. Claude Code, subagents: https://code.claude.com/docs/en/sub-agents.md
3. Kim et al., "Towards a Science of Scaling Agent Systems": https://arxiv.org/abs/2512.08296
4. Cognition, "Don't Build Multi-Agents", 2025: https://cognition.com/blog/dont-build-multi-agents
5. Gloaguen et al., "Evaluating AGENTS.md", 2026: https://arxiv.org/abs/2602.11988
6. Anthropic, "Effective context engineering for AI agents":
   https://www.anthropic.com/engineering/effective-context-engineering-for-ai-agents
   (load when needed, notes in files, agents that return short summaries)
7. Anthropic, "How we built our multi-agent research system":
   https://www.anthropic.com/engineering/multi-agent-research-system
   (90% better on its research test at about 15 times a chat's tokens; most coding has fewer
   parts that can run in parallel)
8. Claude Code, best practices: https://code.claude.com/docs/en/best-practices.md
   (a check that passes or fails, a fresh reviewer, a fresh session to build)
9. Claude Code, memory and rules: https://code.claude.com/docs/en/memory.md
10. Claude Code, hooks: https://code.claude.com/docs/en/hooks.md
11. Claude Code, settings: https://code.claude.com/docs/en/settings.md
12. Claude Code, desktop app: https://code.claude.com/docs/en/desktop.md
13. Bevy, Linux packages: https://github.com/bevyengine/bevy/blob/main/docs/linux_dependencies.md
14. Claude Code, skills: https://code.claude.com/docs/en/skills.md
