---
status: agreed
updated: 2026-12-23
---

# Plan: smaller files, branches, docs as a knowledge base, agent workflow

Status: **agreed 2026-12-23; phases 0 and 1 are in `dev`, phase 2 is built on
a branch of its own.**

Settled with the user:

- **The culling rewrite is not ready.** It is kept on the local branch `feature/culling`;
  nothing here includes or waits on it, except where "Order" says so.
- **No duplicate folders** (added later that day): agents queue in one checkout.
- **Formatting at width 120.**
- **Linux is the main machine**, so CI runs on Linux and hooks are bash.

## Goal

From the user: smaller, more atomic source files; a `master` / `dev` / feature
branch model; a planner to talk to, Sonnet agents for planning, Haiku agents for
atomic tasks; rust-analyzer (LSP) rather than grep for code; agents that
research; planning docs and documentation; `docs/` restructured so the repo is a
knowledge base. Added the same day: what is known about the codebase goes in
`docs/memory/`, read when needed; `CLAUDE.md` keeps only best practices.

Game behaviour does not change in any phase.

## Where things stand (measured 2026-12-23)

Measured in the checkout holding the culling rewrite, unless it says `dev`.

| What | Finding |
|---|---|
| Tests | On `dev`: 180 pass, 3 ignored. With the culling rewrite: 121 pass, 3 ignored, 59 s on Windows. Clippy: warnings only |
| Rust files | 73, 18 839 lines; 11 over 400 lines; largest `generator.rs` 1470, `stream.rs` 1302, `lod.rs` 1000, `regions.rs` 804 |
| Inline tests | About half of `lod.rs`, a third of `generator.rs`, a quarter of `regions.rs` |
| Formatting | Never run through rustfmt: 840 places differ |
| Branches | `master` is a direct ancestor of `visibility`, 162 commits behind. The four other remote branches are fully contained in `visibility` |
| Working tree | 39 files staged and uncommitted: the culling rewrite (+1064, −10 430 lines) |
| `CLAUDE.md` | 37.5 KB, roughly 9k tokens. Loaded by the main session and by every custom subagent |
| `.gitignore` | Lists `CLAUDE.md`. The root file is tracked anyway, but a new nested one would be silently ignored |
| rust-analyzer | Was only rustup's shim; the component was added the same day |
| `gh`, Python | Were missing on the Windows machine; installed the same day |
| CI, `.claude/` | None |
| Doc links | About 60 references to `docs/` in code and 100 in docs. One in code is broken (`crates/mesh/src/tests.rs:279`) |

## Best practice, and what it means here

1. **Plan, then build from the written plan in a fresh context.** The official
   advice is to brainstorm, write a spec, and start a new session to build it
   [1]. Here: a plan file in `docs/plans/` is the hand-over between agents,
   which don't see the conversation.
2. **Give the agent a check it can run** [1]. This repo is strong here: tests,
   golden digests, pixel-identical screenshots. Every task names its check.
3. **Someone who didn't write it reviews it** [1]. A read-only reviewer agent
   gets the diff and the plan, not the author's reasoning.
4. **Keep the always-loaded context short.** The docs say under 200 lines per
   `CLAUDE.md` [2]; ours has 130, but very long ones. One study found that
   repository context files raised cost by over 20% without improving success,
   and advises minimal requirements only [3]. Detail belongs in
   `docs/memory/`, read when needed.
5. **Enforce with hooks and permissions what must never be skipped** [1][4].
   Prose is advice; a hook is a rule.
6. **More agents is not better.** Anthropic reports about 15× the tokens of a
   chat for multi-agent systems, and a poor fit where agents share context or
   depend on each other [5]. Splitting one file is one agent's job. Parallel
   agents suit research and separate crates.
7. **Match the model to how well the result can be checked.** Haiku where the
   compiler or a script proves the result; Sonnet where judgement is needed.

## A. Branches

| Branch | Holds | Changes by |
|---|---|---|
| `master` | Works, playable, tagged | PR from `dev` only |
| `dev` | Integration; tests green | PR from a feature branch |
| `feature/<slug>`, `fix/<slug>`, `docs/<slug>` | One plan or one fix, days not weeks | Commits |

Feature branches start from `dev`, squash-merge into it, and are deleted.
`dev` merges into `master` with a merge commit and a tag. All work
happens in one checkout, one writer at a time (`docs/guides/agent-workflow.md`).

To get there:

1. Leave the culling rewrite where it is.
2. Create `dev` from the last commit of `visibility`; push it.
3. Fast-forward `master` to `dev`, once you have played that build.
4. Delete the remote branches `hard-edge-fe`, `isosurface_extractor`,
   `optimization` and `water-fill-model`: no commit is lost. `visibility` goes once
   the culling work has its own `feature/` branch.
5. GitHub settings, yours to change: protect `master` and `dev` (PR required,
   CI green). Whether that is available depends on the repo's plan.

CI (`.github/workflows/ci.yml`): on every PR, `cargo fmt --check`, clippy, the
pure crates' tests and the doc-link check. The whole workspace, Bevy included,
only on PRs into `master`, as it is the slow part.

## B. Smaller files

**Rule:** one file, one idea. Aim for under 300 lines, look for a split at 400.
Data tables are exempt (`crates/mesh/src/tables.rs`, `transvoxel/tables.rs`).
A long file with one idea beats three that must be read together.

**Format first.** An agent-friendly repo needs a formatter, or every edit
argues about style. It makes files *longer*, so it goes before the splits:

| `max_width` | Total lines | Files over 400 |
|---|---|---|
| now, unformatted | 18 839 | 11 |
| 100 (default) | 23 573 | 19 |
| **120 (proposed)** | 22 205 | 17 |
| 140 | 21 294 | 16 |

One commit of its own, listed in `.git-blame-ignore-revs`.

**How a file is split:** `x.rs` becomes a folder `x/` with `mod.rs` holding the
main type and re-exports, so no caller changes. Tests move to `x/tests/`. The
struct stays in `mod.rs`: child modules can read its private fields, so nothing
needs to become `pub`. Moves only: no renames, no fixes on the way.

| File | Becomes |
|---|---|
| `world/generator.rs` | `mod` (WorldGen, generate), `shape`, `climate`, `columns` (Column, Bounds, ColumnCache), `proof`, `caves`, `formations`, `fill`, `tests/` (blocks, materials, mountains, speed) |
| `terrain/stream.rs` | `mod` (TerrainLod, stats), `node` (Resident, Part, Built), `build`, `install`, `remesh`, `queue`, `seams`, `felling`, `system` (`stream_terrain`), `tests` |
| `world/lod.rs` | `key`, `window`, `select`, `bounds`, `buffer`, `swap`, `tests/` |
| `world/regions.rs` | `codec`, `store`, `jobs`, `files`, `saves`, `tests` |
| `dev/record.rs` | `recording`, `frame`, `events`, `clock`. `record_frames` is one function of about 260 lines: splitting it is a real refactor, done apart |
| `world/foliage.rs` | `tree`, `forest`, `grass`, `mushrooms`, `tests` |
| `render/foliage/trees.rs` | `builder`, `shapes`, `material` |
| `render/foliage/impostors.rs` | `bake`, `cards`, `material`, `tests` |
| `mesh/flying_edges.rs` | `mod`, `bands`, `slab`, `emit` |
| `mesh/transition.rs` | `sheet`, `patch`, `polygon`, `tests` |

Formatting pushes about six more over 400. They are judged after the format
commit, by the rule above. Python scripts and `terrain.wgsl` come last, if at all.

**Checks per split**

- Always: `cargo test --workspace` (the same number of tests as before), and clippy no worse.
- Generator, LOD: `cargo test --release -p atlas-world golden -- --ignored --nocapture`
  prints a digest. It compares nothing by itself, so record it before and after.
- Render, stream: a fixed `ATLAS_VIEW` screenshot, identical by `image_diff`.
- Mesher, generator, culling: `isosurface_bench` before and after. Moving a
  function to another module can change what the compiler inlines.

## C. Docs as a knowledge base

```
docs/
  README.md        index: every doc, one line, its status. Start here
  memory/          what is known about the codebase as it is now, a file per topic
  guides/          how to: commands, perf tooling, the agent workflow
  plans/           agreed or proposed work; done plans in plans/done/
  research/        what others do, with sources; raw notes beside each
  decisions/       one short page per decision: context, choice, why, what it replaced
  design/          the notes things were built from: the reasoning then
```

`docs/README.md` lists what went where. As built, this differs from the first proposal:

- **`design/` instead of `archive/`.** The design notes hold reasoning worth keeping, and
  each points to its memory file for the present state (`now:`).
- **The culling notes stay where they are** (`culling`, `visibility`, `cave-mouths`,
  `occluder/`): the rewrite edits them. They are sorted when it lands.
- **`README.md` is not shortened yet**, for the same reason. Only its doc paths changed.

- Each doc opens with front matter: `status` (current, proposed, agreed, done,
  superseded), `updated`, `code` (paths it describes), `superseded_by`.
- `scripts/check_docs.py` fails on a broken `docs/` link, missing front matter,
  or a doc absent from the index. It runs in CI. It also finds docs whose `code`
  paths changed after `updated`: a warning, not a failure.
- Decisions now buried in `CLAUDE.md` ("removed at the user's request") become
  `decisions/` pages. That history is worth keeping, but not loading every time.
- Today's design docs mix history with the present. What is true now goes in the
  topic's memory file; the reasoning stays in `decisions/` or `archive/`.

### `docs/memory/`: one file per topic

| File | Holds | Read before touching |
|---|---|---|
| `structure.md` | crates, layers, `Step` sets, wiring | a new module or system |
| `voxel.md` | samples, `ISO`, ramps, `APRON`, sign and corner conventions | `crates/voxel` |
| `mesher.md` | flying edges, masks, bands, shading, face ambiguity | `crates/mesh` |
| `generator.md` | shape, caves, proofs, regions, biomes, mountains | `world/generator` |
| `lod-streaming.md` | nodes, selection, swaps, seams, installs | `world/lod`, `terrain/stream` |
| `window-edits.md` | the moving window, `EditStore`, remeshing | `terrain/window`, `world/edits` |
| `saves.md` | regions, chunk saves, versions | `world/regions`, `world/save`, `persist` |
| `culling.md` | lines of sight, horizon walk, cold nodes | `crates/visibility`, `src/visibility` |
| `foliage.md` | placement, tree meshes, cards, crossfade | `world/foliage`, `render/foliage` |
| `rendering.md` | packed vertices, materials, textures, light, art direction | `render/`, shaders |
| `play-dev.md` | camera, cursor, tools, console, config, scripted runs | `play/`, `dev/` |

- Aim for under 150 lines each: how it works now, what must stay true, what
  breaks silently, where the code is, which test proves it. No history.
- An agent reads the one or two files its task touches. A mesher task loads
  `mesher.md`; a save task never sees flying edges.
- A change that makes a memory file wrong updates it in the same PR. The
  reviewer checks that, and `check_docs.py` warns.
- These are repo files, versioned and shared. Claude's own private memory, kept
  outside the repo, is for your preferences only, never facts about the code.

**`CLAUDE.md`** shrinks to about 80 short lines: best practices (design first,
branches, checks before done, symbols by LSP), the everyday commands, the few
traps that break things silently wherever you work, and the table above as an
index. It must say "read the file for your area before editing": nothing else
loads it. If agents skip that in practice, small path-scoped rules
(`.claude/rules/`) can point to the right file; not before. The full command
list goes to `docs/guides/commands.md`. `CLAUDE.md` comes out of `.gitignore`.
`README.md` (49 KB) becomes a front page.

## D. The agents

```
you <-> planner (main conversation, Opus)          /plan-feature
          |-- researcher (Sonnet) x1-3, parallel   -> docs/research/
          |-- task-planner (Sonnet)                -> tasks in docs/plans/<slug>.md
          v   you agree the plan
        /implement-plan, a fresh session on feature/<slug>
          |-- mechanic (Haiku)      atomic tasks a check can prove
          |-- implementer (Sonnet)  tasks needing judgement
          |-- reviewer (Opus)       read-only: the diff against the plan
          |-- docs-writer (Sonnet)  memory, decisions, index
          v
        PR into dev; you merge
```

| Agent | Model | Can | Must |
|---|---|---|---|
| `researcher` | sonnet | web, read, LSP; write in `docs/research/` | cite each claim; mark measured, reported or guessed |
| `task-planner` | sonnet | read, LSP; write in `docs/plans/` | give each task its files, change, check and model |
| `implementer` | sonnet | edit, run, LSP | do one task; stop if the plan is wrong |
| `mechanic` | haiku | edit, run, LSP | do one task; two failures and hand back |
| `reviewer` | opus | read, LSP, run tests; no edits | report bugs and departures from the plan, not style |
| `docs-writer` | sonnet | read, LSP; write in `docs/` | check every statement against the code |

- **The planner is a skill, not an agent file.** Subagents can't hold a
  conversation with you. A main-session agent can, but the `agent` setting is
  not documented for the desktop app, and it replaces the default prompt. A
  skill runs in the conversation you are already in.
- **An atomic task** touches at most about three files, needs no design choice,
  and has one command that proves it. Anything else goes to Sonnet. "Move
  `Last` and `Proof` to `proof.rs`; 121 tests pass" is Haiku's. "Split
  `record_frames`" is not.
- **Skills:** `/plan-feature`, `/research`, `/implement-plan`, `/finish-feature`
  (checks, docs, PR text).
- Workers can't spawn agents (`Agent` is left out of their tools), so cost stays
  in the main session's hands.

### LSP instead of grep

1. `rustup component add rust-analyzer`.
2. Install the plugin `rust-analyzer-lsp` from `claude-plugins-official`, in the
   desktop app: **+ > Plugins > Browse plugins**. Each machine needs this once.
   The project's `.claude/settings.json` turns it on.
3. `LSP` goes in every agent's tools, with the rule: *symbols by LSP
   (definition, references, callers, implementations); text by Grep*.

Grep stays. rust-analyzer does not see WGSL, docs, comments, `ATLAS_*` strings
or feature-gated code that is switched off, and its first index of Bevy takes a
while. The docs don't state outright that the LSP tool runs in the desktop app,
so step one of this phase is to try it; the rest works without it.

### Hooks and permissions (`.claude/settings.json`)

- After an edit to a `.rs` file: `rustfmt` on that file. Only from phase 3: before the
  format commit it would rewrite whole files on the first edit.
- Before `git push`: refuse a push to `master` or `dev`, and any force push.
  A deny rule says the same, since hook filters are best effort.
- No list of commands allowed without asking: loosening permissions is the user's to
  add (`/fewer-permission-prompts` suggests one).

No hook runs the tests after each edit: at a minute a time, that belongs at the
end of a task.

## Order

Each phase is a branch and a PR into `dev`, useful on its own.

| # | Phase | Done when |
|---|---|---|
| 0 | Create `dev`, install rust-analyzer | `dev` exists and passes its tests |
| 1 | Agents and memory: `.claude/`, push guard, `docs/memory/`, short `CLAUDE.md` | each agent has done one small real task; LSP tried |
| 2 | The other docs: moves, front matter, index, link check | the check passes; no broken link |
| 3a | Splits the culling rewrite doesn't touch: `regions`, `foliage`, `trees`, `impostors`, `record`, `transition` | the checks in B, one file per commit |
| | *The culling rewrite lands, on a branch of its own* | the user is happy with it |
| 2b | Sort the culling docs; `README.md` becomes a front page | the check passes with `UNSORTED` and `WAITING` gone |
| 3b | rustfmt commit, format hook, CI | CI green on a PR |
| 4 | The other splits: `lod`, `generator`, `stream`, `flying_edges` | as 3a |
| 5 | `dev` into `master`, tagged; old branches deleted | you have played it |

**Why the culling comes first for some.** It changes `lod.rs`, `generator.rs`,
`stream.rs` and `flying_edges.rs`, among 39 files. Splitting or formatting those under it
would turn landing it into a long merge by hand.

When it lands, `CLAUDE.md` will conflict: the rewrite edited the old, long one. Keep the
short one, and put what the rewrite says about culling in `docs/memory/culling.md` (and
its smaller edits in `structure`, `mesher`, `lod-streaming`, `foliage`, `commands`).

## Risks

- **Rules lost when `CLAUDE.md` is cut.** Each paragraph is ticked off to a new
  place or deleted on purpose; the list goes in the PR.
- **Slower hot paths after splits.** The benchmarks catch it; that split is
  then undone or marked `#[inline]`.
- **Haiku making a plausible mess.** Only checked tasks, two tries, one commit each.
- **Linux-only instructions.** Many commands in `CLAUDE.md` are for Linux
  (`systemd-run`, `WAYLAND_DISPLAY`), and this machine is Windows. The commands
  guide will mark which work where.

## Sources

Fetched 2026-12-23, [3] and [5] read as search summaries, not in full.

1. Claude Code best practices: https://code.claude.com/docs/en/best-practices.md
2. Memory and rules: https://code.claude.com/docs/en/memory.md
3. "Evaluating AGENTS.md", 2026: https://arxiv.org/abs/2602.11988
4. Hooks: https://code.claude.com/docs/en/hooks.md
5. Multi-agent research system: https://www.anthropic.com/engineering/multi-agent-research-system
6. Subagents: https://code.claude.com/docs/en/sub-agents.md
7. Skills: https://code.claude.com/docs/en/skills.md
8. Code intelligence plugins: https://code.claude.com/docs/en/plugins/code-intelligence.md
9. Desktop app: https://code.claude.com/docs/en/desktop.md
