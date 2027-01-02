# CLAUDE.md

atlas: a Bevy 0.20 voxel-terrain prototype in Rust. Marching-cubes terrain meshed
the flying-edges way, in a generated world streamed around the camera at LOD,
with edits that persist. No water, sky, weather, character or sound: they were
removed at the user's request, so don't bring them back unasked.

This file holds how to work here. What is known about the code is in
`docs/memory/`, one file per topic.

## In a chat

A new chat starts with a brief: branch, plan, its "Now". The user speaks in plain words; pick
the skill, they needn't know its name. What you could describe in one sentence, like a colour
or a constant, needs none: just do it.

| The user wants, or names | Skill |
|---|---|
| **Mia**: how we are doing, what's next, something noted, to go on from another machine | `mia` |
| **Stefan**: how it is built, where something should go, whether a structure is good | `stefan` |
| **Lajos**: a look or a mood, "it looks off" | `lajos` |
| something broken | no plan needed: see whether it is on Mia's list, make it happen again, a failing test, then the fix on `fix/<slug>`. "Fix it now" about a crash or lost saves is the user's exception |
| something new or changed, not designed yet | `atlas-planner` |
| to know what others do | `atlas-researcher` |
| an agreed plan built | `atlas-implementer` |
| a texture, model or animation made | `atlas-artist` |
| a second opinion on code or a plan | `atlas-review` |
| something much faster or smaller | `atlas-optimize` |
| to find the best method by trying | `experiment` |
| a finished branch checked and made a PR | `finish-feature` |
| to stop for now | ask them to type `/handoff` |

**One thing at a time.** At most three working branches. New work that comes up, from the user or found
on the way, becomes a line on Mia's list (`python scripts/notes.py add later NAME TEXT`), not a branch
and not an extra in this one; only the user makes an exception. The notes of Mia, Stefan and Lajos
are private and shared by all branches: go through that script, and never copy them in here. Not on
this machine: say so, go on without them, and offer to sync the folder.

"Go on" means the first open item in "Now"; "build it" means this branch's plan. Work that
belongs on another branch, with this one uncommitted: ask. Once a task is done, or a chat is
past about 150k tokens, suggest `/handoff` and a new chat; never fork a chat that long.

## Before editing, read the file for your area

Nothing loads these for you. Read the one or two your task touches, not all.

| Working on | Read |
|---|---|
| crates, a new module or system, wiring, loading | `docs/memory/structure.md` |
| `crates/voxel`; anything using samples, signs or corner numbers | `docs/memory/voxel.md` |
| `crates/mesh` | `docs/memory/mesher.md` |
| `crates/world/src/generator.rs`, `noise.rs`, biomes, caves, mountains | `docs/memory/generator.md` |
| `crates/world/src/lod.rs`, `src/terrain/stream.rs`, seams, mesh memory | `docs/memory/lod-streaming.md` |
| `src/terrain/window.rs`, `crates/world/src/{terrain,edits}.rs` | `docs/memory/window-edits.md` |
| `crates/world/src/regions/`, `crates/world/src/save.rs`, `src/persist.rs`, `src/persist/` | `docs/memory/saves.md` |
| `crates/visibility`, `src/visibility` | `docs/memory/culling.md` |
| trees, grass, mushrooms, impostor cards | `docs/memory/foliage.md` |
| `src/render`, `assets/shaders`, light, textures | `docs/memory/rendering.md` |
| how it all hangs together | `docs/memory/overview.md` |
| `src/settings`, `src/play`, `src/dev`, `src/ui.rs` | `docs/memory/play-dev.md` |

`docs/README.md` lists every doc. Most used: `docs/guides/commands.md` (every command,
launch option and script), `docs/guides/agent-workflow.md` (agents, branches),
`docs/guides/optimizing.md` (hot code),
`docs/plans/`, `docs/decisions/` (why something is gone or chosen). `docs/design/` is
the reasoning when something was built: where it disagrees with `docs/memory/` or the
code, it is the one out of date.

## Commands

```bash
cargo run --features dev               # the game, as agents build it: quicker, less memory (not for benchmarks)
cargo test --workspace                 # everything, about a minute
cargo test -p atlas-world              # one crate; the pure crates build without Bevy
cargo clippy --workspace --all-targets
python scripts/check_changed.py        # just the checks your changes call for (python3 on Linux)
python scripts/check_docs.py           # doc links, front matter, index
python scripts/notes.py                # Mia's list and the working branches; --help for the rest
cargo run --release --example isosurface_bench          # timings; release only
cargo run -- --help                    # every launch option
cargo run -- --screenshot x.png --view "60,100,85,22,48,30"   # a picture, then exit
```

## How to work

- **Design first.** Agree a design with the user before a new feature or
  iteration. Plans go in `docs/plans/`.
- **Branches.** Work on `feature/<slug>`, `fix/<slug>` or `docs/<slug>`, cut from
  `dev`. PRs go into `dev`. Never push to `dev` or `master`.
  `master` is the release: only what the game needs, no docs, tools, scripts or Claude files. It takes
  only what `python scripts/release.py` makes; never merge `dev` into it, or it into anything.
  `experiment/<slug>` is for trying things and is never merged.
- **Always use rust-analyzer for Rust symbols**: the `LSP` tool, for definitions, references,
  callers and implementations. Listed but not loaded? `ToolSearch` `select:LSP` first.
  It misses calls through Bevy's `ResMut<T>` parameters, and all of them while indexing: before
  changing or removing a function, also Grep `.name(`. Grep alone is for text: shaders (WESL), docs,
  option names, code behind a feature. No `LSP` tool at all: Grep, and say so.
- **Write code as `docs/guides/writing-code.md` says.** Read it before writing Rust.
- **Small files.** One idea per file; aim for under 300 lines, look for a split at
  400. Data tables are exempt. Splits are moves only: no other change in the commit.
- **Prove it.** Run the check named in the memory file before calling work done, and
  report what it printed. Extend the tests when extraction logic changes.
- **Keep memory true.** A change that makes a `docs/memory/` file wrong fixes it in
  the same branch. Say how it is now, not what it used to be.

## Traps that break things silently

- Density `> ISO` is solid; a case bit is set for an *empty* corner. Backwards, the
  mesh is inside out and nothing seems to render.
- A vertex reads its edge's two samples and their neighbours. Anything that reads
  further must widen `APRON`, or chunk seams open.
- The generator is a pure function of world position. Keep it so, or chunks stop
  meeting the window.
- Every terrain change must be `record`ed in `EditStore`, or it is lost when the
  window moves.
- `Terrain` is window-local; `NodeKey`, `EditStore` and everything drawn are world.
- A mesh spawned with its `Aabb` needs `NoAutoAabb`, and a swapped one its new `Aabb`, or it is
  culled wrongly.
- A shader that doesn't compile stops nothing: the game runs, exits 0 and draws nothing with it.
  Look for `ERROR` in the log.
- Keep `bevy` out of the pure crates, and never block the frame on a mesh.
- Worktrees build in one shared folder and wait for each other. No `cargo clean` there, no other
  `CARGO_TARGET_DIR`, and `third_party/` not changed before reading `docs/guides/shared-build.md`.
- Runs can exhaust the machine's memory: put experiments in a cage
  (`docs/memory/lod-streaming.md`, "Memory").
