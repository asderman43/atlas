---
status: proposed
updated: 2026-12-23
---

# Plan: split `crates/mesh/src/transition.rs`

## Goal

Split `crates/mesh/src/transition.rs` (441 lines) into the folder `transition/`, as
section B ("Smaller files") of [repo-and-agent-workflow.md](repo-and-agent-workflow.md)
describes. It is part of phase 3a there. The rustfmt pass is not part of this work.

## Rules for every task

- **Moves only.** No renames, no fixes, no rewording. Items keep their doc comments and
  attributes. Cut and paste the text exactly. Don't run rustfmt (phase 3b).
- **Callers don't change.** Every `atlas_mesh::transition::X` path keeps working through
  `pub use` in `transition/mod.rs`. Submodules are private (`mod x;`).
- **Nothing becomes `pub`** that was private. Three private functions become `pub(super)`
  (task 3): `cell_polygon`, `subtract`, `area`. Nothing else changes visibility.
  `face_plane` stays in `mod.rs`, where child modules can see it.
- `crate::Surface` and `crate::flying_edges` keep their paths. The only `super::` in the
  moved code is the tests' `use super::*;`, which still means `transition`. No macro in the
  file holds a relative path.
- Each new file may start with a one-line `//!` saying what it holds.
- Other agents may be working in this tree. Touch and commit only the files the task names.
- One commit per task.

## Where things end up

| File in `crates/mesh/src/transition/` | Holds |
|---|---|
| `mod.rs` | module doc, `mod`, `use` and `pub use` lines, `ALL_FACES`, `face_plane`, `add_patch` |
| `sheet.rs` | `Sheet`, `impl Sheet`, `plane_axes` |
| `patch.rs` | `Piece`, `patch`, `coarse_cell`, `corners`, `solid_corner` |
| `polygon.rs` | `MIN_AREA`, `cell_polygon`, `subtract`, `clip`, `area` |
| `tests.rs` | the 4 tests and their helpers: `SIZE`, `field`, `buffer`, `COARSE_ORIGIN`, `coarse_sheet`, `key`, `assert_closed`, `fine_and_coarse` |

Code outside the file that uses these items, none of which needs an edit:

- `crates/world/src/lod.rs` (`ALL_FACES`, `plane_axes`, `Sheet`; `add_patch` in its tests)
- `src/terrain/stream.rs` (`add_patch`, `plane_axes`, `Sheet`, `ALL_FACES`)
- `crates/visibility/src/shadows.rs`, test code (`add_patch`, `plane_axes`, `Sheet`)

`Piece` and `patch` have no user outside the folder. They stay `pub`.

## Checks

- **Behaviour:** 4 tests in the file; `patches_close_the_seams_between_levels` in
  `crates/world/src/lod.rs`; `patches_are_built_by_face` in `src/terrain/stream.rs`; the
  tests in `crates/visibility` that call `add_patch`. `cargo test --workspace` runs them all.
- **Speed:** `isosurface_bench` before and after, as section B asks for the mesher
  (tasks 1 and 6). **It does not reach this code:** nothing in `examples/` calls `add_patch`
  or builds a node with patches. It only shows that the rest of `atlas-mesh` did not get
  slower when the crate's modules changed. No benchmark times the patches. In the game
  their time is the `node: patches` span (`src/terrain/stream.rs`), visible with Tracy.

## The move check

Tasks 2 to 5 use this one command (Git Bash or Linux, from the repository root). It runs
the workspace tests and clippy, then lists the lines of the original file (commit
`1dc7ef9`) that are no longer anywhere in the folder, ignoring indentation and order. A
`<` line that a task does not list as expected means code was changed or lost.

```bash
cargo test --workspace && cargo clippy --workspace --all-targets && { diff <(git show 1dc7ef9:crates/mesh/src/transition.rs | tr -d '\r' | sed 's/^ *//; /^$/d' | sort) <(cat crates/mesh/src/transition/*.rs | tr -d '\r' | sed 's/^ *//; /^$/d' | sort) | grep '^<'; true; }
```

Every time: the test totals and the clippy warning count equal those noted in task 1.

## Known leftovers

Moves only, so these stay as they are:

- The module doc links [`subtract`] in rustdoc syntax. From task 5 `mod.rs` no longer
  imports it, so `cargo doc` reports an unresolved link there (today it is a link from a
  public module to a private item). Tests and clippy don't see it.
- Two comments in `src/terrain/stream.rs` name `mesh/transition.rs`: on `Part::seam` and on
  `patches`. Fix them with the next change to that file.
- `docs/research/lod-seams.md` proposes adding `transition.rs`: it records what was
  proposed. The table in `repo-and-agent-workflow.md` names what was to be split.
- From task 2 until task 8, `python scripts/check_docs.py` fails: the `code:` entry of
  `docs/memory/lod-streaming.md` names the old file.

## Tasks

### 1. Baseline

- **Files:** this plan only.
- **Change:** check that `git diff 1dc7ef9 -- crates/mesh/src/transition.rs` is empty (if
  not, stop: the plan is out of date). Run `cargo test --workspace` and
  `cargo clippy --workspace --all-targets`, and write under this task the passed and
  ignored totals (summed over the `test result:` lines) and the clippy warning count. Then
  run `cargo run --release --example isosurface_bench -- --json=target/split-transition-before.json`
  and keep that file: task 6 compares with it. Close other heavy programs while it runs.
- **Check:** `git diff 1dc7ef9 -- crates/mesh/src/transition.rs` prints nothing.
- **Agent:** `mechanic`

### 2. Make the folder and move the tests out

- **Files:** `crates/mesh/src/transition.rs` -> `crates/mesh/src/transition/mod.rs`
  (`git mv`), new `crates/mesh/src/transition/tests.rs`.
- **Change:** `git mv` the file. Move the body of `mod tests { ... }` to `tests.rs`, one
  indent level less, and leave `#[cfg(test)]` + `mod tests;` in `mod.rs`. `tests.rs` keeps
  its `use` lines as they are:

  ```rust
  use super::*;
  use crate::flying_edges;
  use atlas_voxel::{density_from_distance, Material};
  use bevy_math::IVec3;
  use bevy_platform::collections::HashMap;
  ```

  `mod.rs` imports do not change.
- **Check:** the move check: the only `<` lines are `mod tests {` and one `}`.
- **Agent:** `mechanic`
- **After:** 1

### 3. `polygon.rs`

- **Files:** `transition/mod.rs`, new `transition/polygon.rs`, `transition/tests.rs`.
- **Change:** move `MIN_AREA`, `cell_polygon`, `subtract`, `clip` and `area`, with their doc
  comments. Put `pub(super)` before `fn cell_polygon`, `fn subtract` and `fn area`; change
  nothing else on those lines. `MIN_AREA` and `clip` stay private. `polygon.rs` imports:

  ```rust
  use bevy_math::Vec2;

  use atlas_voxel::{crossing_t, Sample};
  ```

  In `mod.rs`: add `mod polygon;` and `use polygon::{cell_polygon, subtract};` (not `area`:
  nothing left in `mod.rs` calls it). The `atlas_voxel` line becomes
  `use atlas_voxel::{Sample, VoxelBuffer, Weights, APRON, CHANNELS};`.

  In `tests.rs`: add the line `use super::polygon::{area, cell_polygon};`.
- **Check:** the move check: the `<` lines are those of task 2 and exactly these four:
  - `use atlas_voxel::{crossing_t, Sample, VoxelBuffer, Weights, APRON, CHANNELS};`
  - `fn cell_polygon(c: [Sample; 4], origin: Vec2, scale: f32) -> Option<Vec<Vec2>> {`
  - `fn subtract(piece: Vec<Vec2>, cutter: &[Vec2]) -> Vec<Vec<Vec2>> {`
  - `fn area(poly: &[Vec2]) -> f32 {`
- **Agent:** `mechanic`
- **After:** 2

### 4. `sheet.rs`

- **Files:** `transition/mod.rs`, new `transition/sheet.rs`.
- **Change:** move `Sheet`, `impl Sheet` and `plane_axes`, with their doc comments and
  derives. `face_plane` stays in `mod.rs`. `sheet.rs` imports:

  ```rust
  use atlas_voxel::{Sample, VoxelBuffer, APRON};

  use super::face_plane;
  ```

  In `mod.rs`: add `mod sheet;` and `pub use sheet::{plane_axes, Sheet};`. Its other
  imports do not change.
- **Check:** the move check: no `<` lines beyond those of tasks 2 and 3.
- **Agent:** `mechanic`
- **After:** 3

### 5. `patch.rs`

- **Files:** `transition/mod.rs`, new `transition/patch.rs`, `transition/tests.rs`.
- **Change:** move `Piece`, `patch`, `coarse_cell`, `corners` and `solid_corner`, with their
  doc comments and derives. All keep their visibility. `patch.rs` imports:

  ```rust
  use bevy_math::Vec2;

  use atlas_voxel::Sample;

  use super::polygon::{cell_polygon, subtract};
  use super::Sheet;
  ```

  In `mod.rs`: add `mod patch;` and `pub use patch::{patch, Piece};` (the module and the
  function `patch` may share the name), remove `use polygon::{cell_polygon, subtract};`, and
  change the `atlas_voxel` line to
  `use atlas_voxel::{VoxelBuffer, Weights, APRON, CHANNELS};`. Keep
  `use bevy_math::{Vec2, Vec3};` and `use crate::Surface;`. The module doc stays as it is.

  In `tests.rs`: add the line `use atlas_voxel::Sample;` (it came through `use super::*;`
  until now).

  `mod.rs` then holds these `mod` and `use` lines, besides `#[cfg(test)] mod tests;`:

  ```rust
  use bevy_math::{Vec2, Vec3};

  use atlas_voxel::{VoxelBuffer, Weights, APRON, CHANNELS};

  use crate::Surface;

  mod patch;
  mod polygon;
  mod sheet;

  pub use patch::{patch, Piece};
  pub use sheet::{plane_axes, Sheet};
  ```

- **Check:** the move check: no `<` lines beyond those of tasks 2 and 3.
- **Agent:** `mechanic`
- **After:** 4

### 6. Benchmark after

- **Files:** this plan only.
- **Change:** run the command below on the same machine as task 1, otherwise idle. Compare
  `target/split-transition-after.json` with `target/split-transition-before.json`: the
  metrics of the mesher (the chunk and test-map rows, `mesh window, all threads`, `bands
  ...`). Write under this task those more than 10% slower, or "none". For any, run both
  again (the "before" from a checkout of the task 1 commit); if it stays, stop and report
  it: don't add `#[inline]` on your own.
- **Check:**
  `cargo run --release --example isosurface_bench -- --json=target/split-transition-after.json`
  runs to the end and writes the file; no mesher metric is more than 10% above "before".
- **Agent:** `mechanic`
- **After:** 5

### 7. Prose docs that name the old file

- **Files:** `README.md`, `docs/design/world-and-lod.md`,
  `docs/design/transvoxel-face-ambiguity.md`.
- **Change:** path text only.
  - `README.md`, source tree: `transition.rs` becomes `transition/` (two spaces more before
    the description, to keep the column). Under "Seams between levels",
    `mesh/transition.rs` becomes `mesh/transition/`.
  - `docs/design/world-and-lod.md`, the same bullet: `mesh/transition.rs` becomes
    `mesh/transition/`.
  - `docs/design/transvoxel-face-ambiguity.md`, the status note:
    `crates/mesh/src/transition.rs` becomes `crates/mesh/src/transition/`.
- **Check:** `git grep -n "transition\.rs" -- README.md docs/design` prints nothing.
- **Agent:** `mechanic`
- **After:** 5

### 8. Memory

- **Files:** `docs/memory/lod-streaming.md`, `docs/memory/structure.md`.
- **Change:** in `lod-streaming.md`, the front matter `code:` entry
  `crates/mesh/src/transition.rs` becomes `crates/mesh/src/transition`, and `updated:` the
  day of the change. In the "Seams between levels" sentence, "transition patches
  (`mesh/transition.rs`)" becomes "transition patches (`mesh/transition/`: `add_patch` in
  `mod.rs`, `Sheet` in `sheet.rs`, the cell comparison in `patch.rs`, polygon clipping in
  `polygon.rs`)". In `structure.md`, under "Where the tests are", `mesh/transition.rs`
  becomes `mesh/transition/tests.rs`, and `updated:` changes. Other splits edit the same
  sentence of `structure.md`: change only this path.
- **Check:** `python scripts/check_docs.py && ! git grep -n "transition\.rs" -- docs/memory`
  (python3 on Linux) exits 0, with 0 errors reported.
- **Agent:** `mechanic`
- **After:** 7
