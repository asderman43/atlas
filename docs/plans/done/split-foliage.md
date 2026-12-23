---
status: done
updated: 2026-12-23
---

# Plan: split `crates/world/src/foliage.rs`

## Goal

Split `crates/world/src/foliage.rs` (about 600 lines) into the folder `foliage/`, as
section B ("Smaller files") of [repo-and-agent-workflow.md](../repo-and-agent-workflow.md)
describes. It is part of phase 3a there. The rustfmt pass is not part of this work.

## Rules for every task

- **Moves only.** No renames, no fixes, no rewording. Items keep their doc comments and
  attributes. Cut and paste the text exactly. Don't run rustfmt (phase 3b).
- **Callers don't change.** Every `atlas_world::foliage::X` and `crate::foliage::X` path
  keeps working through `pub use` in `foliage/mod.rs`. Submodules are private (`mod x;`).
- **Nothing becomes `pub`** that was private. The shared private helpers stay in `mod.rs`,
  where child modules can see them (`super::unit`).
- Inside a child module, reach other modules of the crate with `crate::`, not `super::`.
- Each new file may start with a one-line `//!` saying what it holds.
- Other agents may be working in this tree. Touch and commit only the files the task names.
- One commit per task.

## Where things end up

| File in `crates/world/src/foliage/` | Holds |
|---|---|
| `mod.rs` | module doc, `mod` and `pub use` lines, `CELL`, `smoothstep`, `unit`, `cell_hash`, `column_top` |
| `tree.rs` | `Kind`, `Tree`, `impl Tree`, `Felled`, `impl Felled` |
| `forest.rs` | where trees grow: `TREE_LINE`, `thinning`, `lerp`, `forest`, `place` |
| `grass.rs` | `TUFT`, `Tuft`, `grass` |
| `mushrooms.rs` | `SHROOM`, `mushrooms` |
| `tests.rs` | the 6 tests |

`Tuft` is also what `mushrooms` returns; `mushrooms.rs` takes it from `super`.

Code outside the file that uses these items, none of which needs an edit:
`src/terrain/stream.rs`, `src/render/foliage/trees.rs`, `src/render/foliage/impostors.rs`,
`crates/world/src/save.rs` (`Felled`), `examples/isosurface_bench.rs`.

## The move check

Tasks 1 to 5 use this one command (Git Bash or Linux, from the repository root). It runs
the foliage tests, then lists the lines of the original file (commit `1dc7ef9`) that are
no longer anywhere in the folder, ignoring indentation and order. A `<` line that a task
does not list as expected means code was changed or lost.

```bash
cargo test -p atlas-world foliage && { diff <(git show 1dc7ef9:crates/world/src/foliage.rs | tr -d '\r' | sed 's/^ *//; /^$/d' | sort) <(cat crates/world/src/foliage/*.rs | tr -d '\r' | sed 's/^ *//; /^$/d' | sort) | grep '^<'; true; }
```

## Tasks

### 1. Make the folder and move the tests out (done)

- **Files:** `crates/world/src/foliage.rs` -> `crates/world/src/foliage/mod.rs` (`git mv`),
  new `crates/world/src/foliage/tests.rs`.
- **Change:** before editing, check that `git diff 1dc7ef9 -- crates/world/src/foliage.rs`
  is empty (if not, stop: the plan is out of date). Run `cargo test --workspace` and
  `cargo clippy --workspace --all-targets`, and write the passed and ignored totals and the
  warning count under this task: task 5 compares with them. Then `git mv` the file. Move
  the body of `mod tests { ... }` to `tests.rs`, one indent level less, and leave
  `#[cfg(test)]` + `mod tests;` in `mod.rs`. Keep the tests' two `use` lines and add these,
  so that later tasks can drop imports from `mod.rs` without breaking the tests:

  ```rust
  use bevy_platform::collections::HashSet;
  use crate::{generator::WorldGen, lod::NodeKey};
  ```

- **Check:** the move check: 6 tests pass; the only `<` lines are `mod tests {` and one `}`.
- **Agent:** `mechanic`
- **Baseline:** 180 passed, 3 ignored (`cargo test --workspace`, all test binaries); clippy 50 warnings (sum of the per-crate "generated N warnings" lines).

### 2. `tree.rs` (done)

- **Files:** `foliage/mod.rs`, new `foliage/tree.rs`.
- **Change:** move `Kind`, `Tree`, `impl Tree`, `Felled` and `impl Felled`, with their doc
  comments and derives. `tree.rs` imports:

  ```rust
  use std::sync::Arc;

  use bevy_math::prelude::*;
  use bevy_platform::collections::HashSet;
  ```

  In `mod.rs`: add `mod tree;` and `pub use tree::{Felled, Kind, Tree};`, and remove the
  `Arc` and `HashSet` imports.
- **Check:** the move check: 6 tests pass; the only `<` lines are those of task 1.
- **Agent:** `mechanic`
- **After:** 1

### 3. `grass.rs` (done)

- **Files:** `foliage/mod.rs`, new `foliage/grass.rs`.
- **Change:** move `TUFT`, `Tuft` and `grass`, with their doc comments. `grass.rs` imports:

  ```rust
  use bevy_math::prelude::*;

  use super::{cell_hash, column_top, smoothstep, unit, CELL};
  use crate::{
      generator::{Biome, WorldGen},
      lod::NodeKey,
      noise::{hash, perlin2},
  };
  use atlas_voxel::{Material, VoxelBuffer};
  ```

  In `mod.rs`: add `mod grass;` and `pub use grass::{grass, Tuft, TUFT};`, and change
  `generator::{Biome, WorldGen},` in the imports to `generator::WorldGen,`. `mushrooms`,
  still in `mod.rs`, gets `Tuft` through that `pub use`.
- **Check:** the move check: 6 tests pass; the only new `<` line is
  `generator::{Biome, WorldGen},`.
- **Agent:** `mechanic`
- **After:** 2

### 4. `mushrooms.rs` (done)

- **Files:** `foliage/mod.rs`, new `foliage/mushrooms.rs`.
- **Change:** move `SHROOM` and `mushrooms`, with their doc comments. `mushrooms.rs`
  imports:

  ```rust
  use bevy_math::prelude::*;

  use super::{cell_hash, smoothstep, unit, Tuft, CELL};
  use crate::{
      generator::WorldGen,
      lod::NodeKey,
      noise::{hash, perlin2},
  };
  use atlas_voxel::{crossing_t, Material, VoxelBuffer};
  ```

  In `mod.rs`: add `mod mushrooms;` and `pub use mushrooms::{mushrooms, SHROOM};`.
- **Check:** the move check: 6 tests pass; no `<` lines beyond those of tasks 1 and 3.
- **Agent:** `mechanic`
- **After:** 3

### 5. `forest.rs` (done)

- **Files:** `foliage/mod.rs`, new `foliage/forest.rs`.
- **Change:** move `TREE_LINE`, `thinning`, `lerp`, `forest` and `place`, with their doc
  comments. `CELL`, `smoothstep`, `unit`, `cell_hash` and `column_top` stay in `mod.rs`.
  `forest.rs` imports:

  ```rust
  use bevy_math::prelude::*;

  use super::{cell_hash, column_top, smoothstep, unit, Felled, Kind, Tree, CELL};
  use crate::{
      generator::WorldGen,
      lod::NodeKey,
      noise::{fbm2, hash, perlin2},
  };
  use atlas_voxel::{Material, VoxelBuffer};
  ```

  In `mod.rs`: add `mod forest;` and `pub use forest::{forest, place, thinning, TREE_LINE};`
  (the module and the function `forest` may share the name). Replace the whole
  `use super::{ ... };` block with `use super::noise::hash;`. Keep
  `use bevy_math::prelude::*;` and `use atlas_voxel::{crossing_t, Material, VoxelBuffer};`.
  The module doc stays as it is.
- **Check:** the move check, then `cargo test --workspace` and
  `cargo clippy --workspace --all-targets`. 6 foliage tests pass; the only `<` lines are
  `mod tests {`, `}` and lines of the old `use super::{ ... };` block (`use super::{`,
  `generator::{Biome, WorldGen},`, `lod::NodeKey,`, `noise::{fbm2, hash, perlin2},`, `};`);
  the workspace totals equal those noted in task 1; no clippy warning is new.
- **Agent:** `mechanic`
- **After:** 4

### 6. Prose docs that name the old file (done)

- **Files:** `README.md`, `docs/design/biomes.md`, `docs/design/foliage.md`.
- **Change:** path text only. In the README's source tree, the `foliage.rs` line under
  `crates/world` becomes `foliage/` (keep the description column aligned); the heading
  "Trees (`world/foliage.rs`, ...)" says `world/foliage/`. In `docs/design/biomes.md`,
  `foliage.rs` becomes `foliage/`. In `docs/design/foliage.md`, under "Placement",
  `world/foliage.rs` becomes `world/foliage/`.
- **Check:** `git grep -n "foliage\.rs" -- README.md docs/design/biomes.md docs/design/foliage.md` prints
  nothing, and `python scripts/check_docs.py` (python3 on Linux) reports 0 errors.
- **Agent:** `mechanic`
- **After:** 5

### 7. Memory (done)

- **Files:** `docs/memory/foliage.md`, `docs/memory/structure.md`.
- **Change:** in `foliage.md`, the front matter `code:` entry
  `crates/world/src/foliage.rs` becomes `crates/world/src/foliage`, and `updated:` the day
  of the change. In the "Trees" bullet, "`world/foliage.rs` `place(gen, key, buffer,
  felled)`" becomes "`world/foliage/forest.rs` `place(gen, key, buffer, felled)`", and add
  after that sentence: "The types are in `tree.rs`, grass in `grass.rs`, mushrooms in
  `mushrooms.rs`, shared helpers in `mod.rs`." In `structure.md`, under "Where the tests
  are", `world/foliage.rs` becomes `world/foliage/tests.rs`, and `updated:` changes.
- **Check:** `git grep -n "foliage\.rs" -- docs/memory` prints nothing, and
  `python scripts/check_docs.py` reports 0 errors.
- **Agent:** `mechanic`
- **After:** 5, 6

## Result

Built as planned, 180 tests passed and 3 ignored before and after. Two checks were written
slightly wrong, with no effect on the code:

- Tasks 3 and 5: `generator::{Biome, WorldGen},` never shows as a `<` line, because
  `grass.rs` has the same line. In task 5 only `use super::{` shows of the old block.
- Task 6: `check_docs.py` reports one error until task 7 changes the `code:` entry in
  `docs/memory/foliage.md`.
