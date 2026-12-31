---
status: current
updated: 2026-12-31
code: [scripts/shared_build.py, .claude/hooks/shared-build.sh, .cargo/config.toml, Cargo.toml]
---

# Builds shared by worktrees

Several agents in worktrees of their own each compiled Bevy, at once, and filled the machine's memory (13 GB):
one such build takes over 4 GB with 6 jobs. Now worktrees build in the main checkout's `target/`: Bevy is compiled
once, and cargo's lock on that folder makes builds wait for each other.

## Use

Nothing to do in Claude's sessions: `.claude/hooks/shared-build.sh` joins a worktree before its first command that
may build. By hand, in the worktree:

```bash
python3 scripts/shared_build.py            # join
python3 scripts/shared_build.py --status   # which worktrees share, by which number
python3 scripts/shared_build.py --off      # build in this worktree's own target/ again
```

- **Agents run and build with `--features dev`** (Bevy as a library of its own): 6 s and 0.8 GB after an edit, where
  linking Bevy in takes 9 s and up to 8 GB with the file cache. Release without it for benchmarks, long play and
  anything given to others.
- "Blocking waiting for file lock on build directory" is another worktree building. Wait; don't kill it.
- `.cargo/config.toml` gives every build 6 jobs. More for one command: `CARGO_BUILD_JOBS=12 cargo build`.

## How it keeps code apart

Cargo names what it builds of the workspace by the path inside the workspace, so two checkouts in one folder take
each other's code for their own. `.cargo/tree.toml` (left out of git) gives a worktree a number, added to `codegen-units` of the
workspace's crates and of build scripts; cargo names by that too. The libraries have theirs fixed in `Cargo.toml`
(`package."*"`), so they are the same for all. The finished program goes to the worktree's own `target/`.

- **Without its number a worktree builds in its own `target/`**: slower, never wrong. So it is for branches from before this,
  and until the main checkout's branch has it.
- **A number is used again** once its worktree is gone. The script then dates the sources anew, or old builds would pass for theirs.
- **Numbers are kept** in `.git/atlas-trees/`.

## Traps

- **`cargo clean` in a worktree empties the shared folder**, for all. Use `cargo clean -p atlas-world`, or `--off` first.
- **Changing `third_party/` in a worktree:** `--off` first. It is built once for all, so the others would get the
  change. The script doesn't let a worktree join whose `third_party/` differs.
- **A worktree made inside another worktree** reads that one's number until it has its own. The hook sees to it; by hand, join
  before building.
- **Don't share by `CARGO_TARGET_DIR`**: that has no numbers. `scripts/perf.py` does it in `bench/.target` and dates the sources each time.

## Measured, 2026-12-31

Three checkouts with other code in the game and in `crates/world`, by `cargo build --features dev`, 6 jobs:

| | Time | Memory (without file cache) |
|---|---|---|
| Bevy from nothing | 9 min 47 s | 4.0 GB |
| first build in a worktree | 31 s | 1.6 GB |
| after an edit | 6 s | 0.8 GB |
| three at once, after a touch | 3, 5 and 7 s: one after the other | 0.4 GB each |

All 14 programs held their own checkout's code and its own `ATLAS_FAR_SOURCES` (`build.rs`), also in a worktree with a used number.

Dynamic linking in release, by flights and digging: about 3% fewer frames a second, no more stutters. Memory rose for
all of an 80 s flight, to what the normal game had; longer sessions weren't tried.
