---
status: proposed
updated: 2026-12-23
---

# Plan: split `src/render/foliage/trees.rs`

## Goal

Split `src/render/foliage/trees.rs` (525 lines) into the folder `trees/`, as section B
("Smaller files") of [repo-and-agent-workflow.md](repo-and-agent-workflow.md)
describes: `mod.rs`, `builder.rs`, `shapes.rs`, `material.rs`. It is part of phase 3a
there. The rustfmt pass is not part of this work.

## Rules for every task

- **Moves only.** No renames, no fixes, no rewording. Items keep their doc comments and
  attributes. Cut and paste the text exactly. Don't run rustfmt (phase 3b).
- **Callers don't change.** Every `foliage::trees::X` path keeps working, through
  `trees/mod.rs` itself or a `use` in it. Submodules are private (`mod x;`).
- **Nothing becomes more visible.** The only visibility text that changes is what a move
  needs (listed below), and each item stays reachable from exactly where it was before.
- The file has no `super::` paths, `include_str!` or relative paths. `"shaders/foliage/trees.wgsl"`
  is an asset path and stays as it is. Don't edit any `.wgsl` file.
- Each new file may start with a one-line `//!` saying what it holds.
- Other agents may be working in this tree. Touch and commit only the files the task names.
- One commit per task.

## Where things end up

| File in `src/render/foliage/trees/` | Holds |
|---|---|
| `mod.rs` | module doc, `mod` and `use` lines, `Detail`, `detail`, `widening`, `ATTRIBUTE_TREE_COLOR`, `struct Builder`, `GLOW`, `foliage_mesh` |
| `builder.rs` | `impl Builder` (`vertex`, `sway`, `glow`, `tri`, `prism`, `cone`, `blob`) |
| `shapes.rs` | `srgb`, `LUM`, `unit_lum`, `leaves`, `colours`, `add_tree`, `add_shrooms`, `add_tuft` |
| `material.rs` | `TreeMaterial`, `TreeExtension`, `impl From<&TreeExtension> for DrawMode`, `impl MaterialExtension for TreeExtension`, `tree_fade`, `tree_material` |

`struct Builder` stays in `mod.rs` (section B: "the struct stays in `mod.rs`"), so its
`pub(super)` fields keep meaning "visible in `foliage`" and need no edit. `Detail`,
`GLOW` and `ATTRIBUTE_TREE_COLOR` are used across the new files and stay there too.

The visibility lines that do change:

| Item | Was | Becomes | Why |
|---|---|---|---|
| the 7 methods of `impl Builder` | private | `pub(super)` | `shapes.rs` and `foliage_mesh` call them; from `builder.rs` this reaches `trees` and its children, as before |
| `add_tree` | `pub(super)` | `pub(in crate::render::foliage)`, with `pub(super) use shapes::add_tree;` in `mod.rs` | `impostors.rs` calls it; `pub(super)` in `shapes.rs` would stop at `trees` |
| `add_tuft` | private | `pub(super)` | `foliage_mesh` calls it |

Code outside the file that uses these items, none of which needs an edit:

| User | Items |
|---|---|
| `src/terrain/stream.rs` | `foliage_mesh`, `tree_fade`, `widening`, `TreeMaterial` |
| `src/render/foliage/impostors.rs` | `add_tree`, `Builder` (and its fields), `Detail` |
| `src/loading.rs` | `TreeMaterial`, `tree_material`, `tree_fade` |
| `src/app.rs`, `src/dev/console.rs`, `src/render/draw.rs` | `TreeMaterial` |
| `examples/isosurface_bench.rs` | `foliage_mesh` |

`leaves`, `TreeExtension`, `ATTRIBUTE_TREE_COLOR` and `GLOW` are `pub` with no user
outside; their paths are kept all the same.

One thing a move does change: the type path Bevy's `Reflect` derive records for
`TreeExtension` gains `::material`. Nothing in the repository names it as a string.

## The sibling plan (`impostors.rs`)

Neither plan depends on the other's order. `impostors.rs` imports
`crate::render::foliage::trees::{add_tree, Builder, Detail}`, which this split leaves
working, also from a child of a new `impostors/` folder (all three stay visible
throughout `foliage`). This plan edits no code outside `trees/`.

Both plans edit `README.md`, `docs/design/far-trees.md` and `docs/memory/foliage.md`: change only
the `trees` words there, and don't run the two in one working tree at the same time
(a half-done move breaks the other's checks).

## The move check

Tasks 1 to 4 use this one command (Git Bash or Linux, from the repository root). The
file has no tests: the workspace's tests and clippy stand in, and task 5 compares
pictures. It then lists the lines of the original file (commit `1dc7ef9`) that are no
longer anywhere in the folder, ignoring indentation and order. A `<` line that a task
does not list as expected means code was changed or lost.

```bash
cargo clippy --workspace --all-targets && cargo test --workspace && { diff <(git show 1dc7ef9:src/render/foliage/trees.rs | tr -d '\r' | sed 's/^ *//; /^$/d' | sort) <(cat src/render/foliage/trees/*.rs | tr -d '\r' | sed 's/^ *//; /^$/d' | sort) | grep '^<'; true; }
```

In every task: the test totals equal those noted in task 1, and clippy shows no warning
that is new (in particular no unused import).

## Tasks

### 1. Baseline, then make the folder

- **Files:** `src/render/foliage/trees.rs` -> `src/render/foliage/trees/mod.rs` (`git mv`).
- **Change:** before editing:
  1. Check that `git diff 1dc7ef9 -- src/render/foliage/trees.rs` is empty (if not, stop:
     the plan is out of date).
  2. Run `cargo test --workspace` and `cargo clippy --workspace --all-targets`, and write
     the passed and ignored totals and the warning count under this task.
  3. Take two pictures of the unchanged game, with `ATLAS_SAVE` unset:

     ```bash
     mkdir -p target/split-trees
     ATLAS_SCREENSHOT=target/split-trees/before.png ATLAS_VIEW=60,100,85,22,48,30 cargo run --release
     ATLAS_SCREENSHOT=target/split-trees/before2.png ATLAS_VIEW=60,100,85,22,48,30 cargo run --release
     cargo run --release --example image_diff -- target/split-trees/before.png target/split-trees/before2.png 0 50-1280
     ```

     Look at `before.png`: it must show trees (if not, stop and say so). Write the
     differing-pixel count under this task: it is the noise task 5 is judged against.

  Then `git mv` the file. No text changes.
- **Check:** the move check: no `<` lines.
- **Agent:** `mechanic`

### 2. `material.rs`

- **Files:** `trees/mod.rs`, new `trees/material.rs`.
- **Change:** move `TreeMaterial`, `TreeExtension`, `impl From<&TreeExtension> for
  DrawMode`, `impl MaterialExtension for TreeExtension`, `tree_fade` and `tree_material`,
  with their doc comments and derives (the end of the file). `material.rs` imports:

  ```rust
  use bevy::{
      pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
      prelude::*,
      render::{
          mesh::MeshVertexBufferLayoutRef,
          render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderDefVal, ShaderRef, SpecializedMeshPipelineError},
      },
  };

  use super::ATTRIBUTE_TREE_COLOR;
  use crate::render::draw::DrawMode;
  ```

  In `mod.rs`: below the module doc add

  ```rust
  mod material;

  pub use material::{tree_fade, tree_material, TreeExtension, TreeMaterial};
  ```

  replace the `use bevy::{ ... };` block with

  ```rust
  use bevy::{
      asset::RenderAssetUsages,
      prelude::*,
      render::{
          mesh::{Indices, MeshVertexAttribute, VertexAttributeValues},
          primitives::Aabb,
          render_resource::{PrimitiveTopology, VertexFormat},
      },
  };
  ```

  and remove `use crate::render::draw::DrawMode;`.
- **Check:** the move check. The only `<` lines are
  - `mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, VertexAttributeValues},`
  - `render_resource::{AsBindGroup, PrimitiveTopology, RenderPipelineDescriptor, ShaderDefVal, ShaderRef, SpecializedMeshPipelineError, VertexFormat},`
- **Agent:** `mechanic`
- **After:** 1

### 3. `builder.rs`

- **Files:** `trees/mod.rs`, new `trees/builder.rs`.
- **Change:** move the whole `impl Builder { ... }` block, with the doc comments and
  `#[allow]` attributes of its methods. `struct Builder`, with its doc comment, derive and
  fields, **stays** in `mod.rs`. Put `pub(super)` in front of `fn` on each of the seven
  methods: `vertex`, `sway`, `glow`, `tri`, `prism`, `cone`, `blob`. `builder.rs` imports:

  ```rust
  use bevy::prelude::*;

  use super::{Builder, GLOW};
  ```

  In `mod.rs`: add `mod builder;` above `mod material;`. `GLOW` stays in `mod.rs`. No
  import changes.
- **Check:** the move check. The `<` lines are those of task 2 and the seven old
  signatures:
  - `fn vertex(&mut self, p: Vec3, color: Vec3) -> u32 {`
  - `fn sway(&mut self, v: u32, w: f32, grass: bool) {`
  - `fn glow(&mut self, first: usize) {`
  - `fn tri(&mut self, a: u32, b: u32, c: u32) {`
  - `fn prism(&mut self, base: Vec3, top: Vec3, r0: f32, r1: f32, sides: u32, turn: f32, color: Vec3) {`
  - `fn cone(&mut self, base: Vec3, height: f32, radius: f32, sides: u32, turn: f32, closed: bool, color: Vec3) {`
  - `fn blob(&mut self, c: Vec3, r: Vec3, turn: f32, fine: bool, color: Vec3) {`
- **Agent:** `mechanic`
- **After:** 2

### 4. `shapes.rs`

- **Files:** `trees/mod.rs`, new `trees/shapes.rs`.
- **Change:** move `srgb`, `LUM`, `unit_lum`, `leaves`, `colours`, `add_tree`,
  `add_shrooms` and `add_tuft`, with their doc comments. `detail`, `widening`,
  `ATTRIBUTE_TREE_COLOR`, `GLOW` and `foliage_mesh` stay. Change two signatures:
  `pub(super) fn add_tree` becomes `pub(in crate::render::foliage) fn add_tree`, and
  `fn add_tuft` becomes `pub(super) fn add_tuft`. `shapes.rs` imports:

  ```rust
  use bevy::prelude::*;

  use atlas_world::foliage::{Kind, Tree, Tuft};

  use super::{Builder, Detail};
  ```

  In `mod.rs`: the `mod` and re-export lines become

  ```rust
  mod builder;
  mod material;
  mod shapes;

  pub use material::{tree_fade, tree_material, TreeExtension, TreeMaterial};
  pub use shapes::leaves;
  pub(super) use shapes::add_tree;
  use shapes::add_tuft;
  ```

  and `foliage::{thinning, Kind, Tree, Tuft},` in the `atlas_world` imports becomes
  `foliage::{thinning, Tree, Tuft},`. The module doc stays as it is.
- **Check:** the move check. The `<` lines are those of tasks 2 and 3 and
  - `foliage::{thinning, Kind, Tree, Tuft},`
  - `pub(super) fn add_tree(b: &mut Builder, tree: &Tree, origin: Vec3, detail: Detail, wide: f32) {`
  - `fn add_tuft(b: &mut Builder, tuft: &Tuft, origin: Vec3) {`
- **Agent:** `mechanic`
- **After:** 3

### 5. Same picture

- **Files:** none (pictures under `target/split-trees/`, not committed).
- **Change:** nothing. Take the picture again, with `ATLAS_SAVE` unset.
- **Check:**

  ```bash
  ATLAS_SCREENSHOT=target/split-trees/after.png ATLAS_VIEW=60,100,85,22,48,30 cargo run --release && cargo run --release --example image_diff -- target/split-trees/before.png target/split-trees/after.png 0 50-1280
  ```

  `0 of ... pixels differ`, or no more than the two "before" pictures differed by in
  task 1. Anything more: report it, don't fix it.
- **Agent:** `mechanic`
- **After:** 4

### 6. Prose docs that name the old file

- **Files:** `README.md`, `docs/design/biomes.md`, `docs/design/far-trees.md`,
  `docs/research/lod-seams.md`. (More than three, but each edit is given in full.)
- **Change:** path text only.
  - `README.md`: in the source tree, on the `foliage/` line, `trees.rs` becomes `trees/`
    (leave the rest of the line). In the heading "Trees (...)", `render/foliage/trees.rs`
    becomes `render/foliage/trees/`; leave `world/foliage.rs` to its own plan.
  - `docs/design/biomes.md`: both `trees.rs` become `trees/shapes.rs`.
  - `docs/design/far-trees.md`: `render/foliage/trees.rs` becomes `render/foliage/trees/`,
    and "shapes `trees.rs` builds" becomes "shapes `trees/shapes.rs` builds".
  - `docs/research/lod-seams.md`: `src/render/foliage/trees.rs:452` becomes
    `src/render/foliage/trees/material.rs`.
- **Check:** `python scripts/check_docs.py` (python3 on Linux) reports 0 errors, and
  `git grep -n "trees\.rs" -- README.md docs/design docs/research` prints nothing.
- **Agent:** `mechanic`
- **After:** 4

**Left as they are.** Plans name the old file as the thing to split. These code comments
name `trees.rs` too, and changing them is not a move:
`assets/shaders/foliage/cards.wgsl` (two, at `leaves` and `colours`),
`assets/shaders/foliage/trees.wgsl` (the header, which already says `render/trees.rs`, and
"The packed vertex"), `src/terrain/stream.rs` (two, on `Part` and on the built trees) and
`src/render/foliage/impostors.rs` (on `CARD_LEVEL` and `shape`; the sibling plan moves
those lines).

### 7. Memory

- **Files:** `docs/memory/foliage.md`, `docs/memory/generator.md`.
- **Change:** in `foliage.md`, in the "Trees" bullet, "`render/foliage/trees.rs`
  `foliage_mesh`" becomes "`render/foliage/trees/mod.rs` `foliage_mesh`", and add after
  that sentence: "The tree and tuft shapes are in `trees/shapes.rs`, the mesh builder's
  methods in `trees/builder.rs`, the material in `trees/material.rs`." In `generator.md`,
  under "Biomes", "via `trees.rs` `leaves`" becomes "via `trees/shapes.rs` `leaves`". Set
  `updated:` in both to the day of the change. The `code:` entries don't change.
- **Check:** `python scripts/check_docs.py` reports 0 errors, and
  `git grep -n "trees\.rs" -- docs/memory` prints nothing.
- **Agent:** `mechanic`
- **After:** 5, 6
