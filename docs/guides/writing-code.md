---
status: current
updated: 2027-01-02
---

# Writing code that agents get right

An agent sees the piece of code it opened, not the whole repo. Code is easy for it when that
piece says everything needed to change it safely, and when a mistake is noticed by a machine.
What helps an agent here helps a person too.

## Finding things: rust-analyzer

**Always use the `LSP` tool for Rust symbols**: definition, references, callers,
implementations, the type of something. It knows which `new` or `record` is meant; a text
search returns all of them, and the extra ones fill the context.

- `LSP` may be listed without being loaded. Load it with `ToolSearch` (`select:LSP`) first.
- Before changing a signature or what a function does, look up its references.
- **It misses calls made through Bevy's `ResMut<T>` parameters.** Measured 2026-12-25: of
  `EditStore::record`, `TerrainLod::fell` and `TerrainLod::set_window` it found none of those
  calls, and shows `fell` as unused though `src/play/tools.rs` calls it. So before you change or
  remove a function, also Grep for `.name(`. Never call something unused on `LSP` alone.
- An empty result early in a session can mean it is still indexing: a few minutes the first
  time. Try again, then use Grep.
- Give it paths in the checkout you work in. For files of another worktree it finds nothing.
- Grep is for what rust-analyzer can't see: shaders (WESL), docs, comments, option names, and code
  behind a feature that is off.

## Reading a file

- **One idea per file, under about 300 lines.** A whole file is often read for one function.
- **Start with `//!`**: what the file is for, what it promises, what it leaves to others. Two to
  ten lines. It decides whether the rest gets read.
- **Main type and public functions first**, helpers below, tests last or in `tests.rs`.
- **One word for one thing**, in code, docs and logs. A second word for a node hides half of
  the uses from a search.
- **Names that say the unit or space**: `world`, `local`, `_ms`. Most silent bugs here come
  from mixing two spaces.

## Rules that hold themselves

Put a rule at the first of these that can hold it:

1. **A type**, so the wrong thing doesn't compile.
2. **One function that does both halves**, where two things must happen together.
3. **A test**, named after the rule: `chunks_mesh_seamlessly`.
4. **`debug_assert!`**, with the values in its message.
5. **A comment at the spot**, saying why.
6. **`docs/memory/`**, for what spans several files.

## Functions

- **Pure where possible**: result from arguments only. It can be tested without Bevy and
  understood without looking elsewhere. Keep systems thin: read, call, write.
- **Show the effects in the signature.** Pass what is used. No hidden global state; settings come
  from `dev::config::config()`.
- **Plain code over clever code.** No macro or generic for a single use: an agent has to expand
  it in its head. Hot paths are the exception, with a comment and a benchmark: [optimizing](optimizing.md).
- **Comments say why**, never what. A wrong comment is worse than none, so change it together
  with the code.

## Tests that teach

- A failure prints where, what was expected and what came: it is all the next try has to go on.
- Compare a fast path with the simple, slow one (`proofs_change_no_sample`).
- Fixed seeds. A test that fails now and then teaches an agent to ignore it.
- Quick ones in the pure crates, so they run after every change.

## Changes

- One purpose per commit. Moves, renames and new behaviour each on their own.
- Change what the task asks for. Report other problems, don't fix them on the way.
- Delete what is replaced. Old code beside new is copied by the next agent.
