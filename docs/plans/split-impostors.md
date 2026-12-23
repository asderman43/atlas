---
status: proposed
updated: 2026-12-23
---

# Plan: split `src/render/foliage/impostors.rs`

## Goal

Split `src/render/foliage/impostors.rs` (482 lines) into the folder `impostors/`, as
section B ("Smaller files") of [repo-and-agent-workflow.md](repo-and-agent-workflow.md)
describes: `mod.rs`, `bake.rs`, `cards.rs`, `material.rs`, `tests.rs`. It is part of phase
3a there. The rustfmt pass is not part of this work.

## Rules for every task

- **Moves only.** No renames, no fixes, no rewording. Items keep their doc comments and
  attributes. Cut and paste the text exactly. Don't run rustfmt (phase 3b). The only lines
  that are rewritten are `use` lines, given in full below.
- **Callers don't change.** Every `foliage::impostors::X` path keeps working through
  `pub use` in `impostors/mod.rs`. Submodules are private (`mod x;`).
- **No visibility changes.** Nothing gains `pub` or `pub(super)`: every private item stays
  in the same file as all its users (see below).
- Inside a child module, reach other modules of the crate with `crate::`, not `super::`.
- The file has no `super::` paths outside its tests, no `include_str!`, no embedded assets
  and no relative paths. `"shaders/foliage/cards.wgsl"` is an asset path and stays as it
  is. Don't edit any `.wgsl` file.
- Each new file may start with a one-line `//!` saying what it holds, and ends with a
  newline (the move check joins the files).
- Other agents may be working in this tree. Touch and commit only the files the task names.
- One commit per task.

## Where things end up

| File in `src/render/foliage/impostors/` | Holds |
|---|---|
| `mod.rs` | module doc, `mod`, `use` and `pub use` lines, `CARD_LEVEL`, `VIEWS`, `TILE`, `KINDS`, `kind_index` |
| `bake.rs` | `SUPER`, `Atlas`, `Texel`, `shape`, `extents`, `view`, `dilate`, `coverage`, `halve`, `bake`, `atlas_images` |
| `cards.rs` | `ATTRIBUTE_CARD`, `ATTRIBUTE_CARD_CORNER`, `pack_leaves`, `cards_mesh` |
| `material.rs` | `CardMaterial`, `CardExtension`, `impl From<&CardExtension> for DrawMode`, `impl MaterialExtension for CardExtension`, `card_material` |
| `tests.rs` | the 2 tests |

Why no visibility changes: the private items are `SUPER`, `Texel` (and its fields),
`shape`, `extents`, `view`, `dilate`, `coverage` and `halve`, and only `bake.rs` code uses
them. The tests use public items only. What the new files share (`VIEWS`, `TILE`, `KINDS`,
`kind_index`) stays in `mod.rs`; `material.rs` takes the two card attributes, which are
already `pub`, from `super`.

Code outside the file that uses these items, none of which needs an edit:

| User | Items |
|---|---|
| `src/terrain/stream.rs` | `cards_mesh`, `CardMaterial`, `CARD_LEVEL`, `KINDS` |
| `src/loading.rs` | `bake`, `atlas_images`, `card_material`, `CardMaterial`, the `Atlas` field `extents` |
| `src/app.rs`, `src/dev/console.rs` | `CardMaterial` |
| `src/render/draw.rs` | `CardMaterial`, the `CardExtension` field `draw` |

`VIEWS`, `TILE`, `kind_index`, `ATTRIBUTE_CARD`, `ATTRIBUTE_CARD_CORNER`, `pack_leaves`
and `CardExtension` are `pub` and not named outside; their paths are kept all the same.

One thing a move does change: the type path Bevy's `Reflect` derive records for
`CardExtension` gains `::material`. Nothing in the repository names it as a string.

## The sibling plan (`trees.rs`)

Neither [split-trees.md](split-trees.md) nor this plan depends on the other's order. The
moved code keeps `use crate::render::foliage::trees::{add_tree, Builder, Detail}`, which
works before and after that split, from a child of `impostors/` too. This plan edits no
code outside `impostors/`.

Both plans edit `README.md`, `docs/design/far-trees.md` and `docs/memory/foliage.md`:
change only the `impostors` words there, and don't run the two in one working tree at the
same time (a half-done move breaks the other's checks).

## The move check

Tasks 1 to 5 use this one command (Git Bash or Linux, from the repository root). It runs
clippy and the workspace's tests, then lists the lines of the original file (commit
`1dc7ef9`) that are no longer anywhere in the folder, ignoring indentation and order. A
`<` line that a task does not list as expected means code was changed or lost.

```bash
cargo clippy --workspace --all-targets && cargo test --workspace && { diff <(git show 1dc7ef9:src/render/foliage/impostors.rs | tr -d '\r' | sed 's/^ *//; /^$/d' | sort) <(cat src/render/foliage/impostors/*.rs | tr -d '\r' | sed 's/^ *//; /^$/d' | sort) | grep '^<'; true; }
```

In every task: the test totals equal those noted in task 1, and clippy shows no warning
that is new (in particular no unused import).

## Tasks

### 1. Baseline, then make the folder

- **Files:** `src/render/foliage/impostors.rs` -> `src/render/foliage/impostors/mod.rs`
  (`git mv`).
- **Change:** before editing:
  1. Check that `git diff 1dc7ef9 -- src/render/foliage/impostors.rs` is empty (if not,
     stop: the plan is out of date).
  2. Run `cargo test --workspace` and `cargo clippy --workspace --all-targets`, and write
     the passed and ignored totals and the warning count under this task.
  3. Take three pictures of the unchanged game, with `ATLAS_SAVE` and `ATLAS_NO_CARDS`
     unset. The third draws far trees as meshes, to prove the view has cards in it. The
     view looks at the horizon: the near view of split-trees.md reaches no card.

     ```bash
     mkdir -p target/split-impostors
     ATLAS_SCREENSHOT=target/split-impostors/before.png ATLAS_VIEW=60,140,85,-940,40,-915 cargo run --release
     ATLAS_SCREENSHOT=target/split-impostors/before2.png ATLAS_VIEW=60,140,85,-940,40,-915 cargo run --release
     ATLAS_NO_CARDS=1 ATLAS_SCREENSHOT=target/split-impostors/nocards.png ATLAS_VIEW=60,140,85,-940,40,-915 cargo run --release
     cargo run --release --example image_diff -- target/split-impostors/before.png target/split-impostors/before2.png 0 50-1280
     cargo run --release --example image_diff -- target/split-impostors/before.png target/split-impostors/nocards.png 0 50-1280
     ```

     The first count is the noise task 6 is judged against. The second must be at least
     500 and at least five times the first: the difference is the cards. If it isn't, take
     all three again with `ATLAS_VIEW=60,140,85,1060,40,1085`, then `60,140,85,1060,40,-915`,
     then `60,140,85,-940,40,1085`; if none passes, stop and say so. Write the view used
     and both counts under this task.

  Then `git mv` the file. No text changes.
- **Check:** the move check: no `<` lines.
- **Agent:** `mechanic`

### 2. `tests.rs`

- **Files:** `impostors/mod.rs`, new `impostors/tests.rs`.
- **Change:** move the body of `mod tests { ... }` (`use super::*;` and the two tests) to
  `tests.rs`, one indent level less, and leave `#[cfg(test)]` + `mod tests;` at the end of
  `mod.rs`. No other import changes: `use super::*;` still finds everything.
- **Check:** the move check. The only `<` lines are `mod tests {` and one `}`.
- **Agent:** `mechanic`
- **After:** 1

### 3. `material.rs`

- **Files:** `impostors/mod.rs`, new `impostors/material.rs`.
- **Change:** move `CardMaterial`, `CardExtension`, `impl From<&CardExtension> for
  DrawMode`, `impl MaterialExtension for CardExtension` and `card_material`, with their doc
  comments and derives. `material.rs` imports:

  ```rust
  use bevy::{
      pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline},
      prelude::*,
      render::{
          mesh::MeshVertexBufferLayoutRef,
          render_resource::{AsBindGroup, RenderPipelineDescriptor, ShaderRef, SpecializedMeshPipelineError},
      },
  };

  use super::{ATTRIBUTE_CARD, ATTRIBUTE_CARD_CORNER};
  use crate::render::draw::DrawMode;
  ```

  In `mod.rs`: below the module doc add

  ```rust
  mod material;

  pub use material::{card_material, CardExtension, CardMaterial};
  ```

  and replace everything from `use bevy::{` to the `use crate::render::{ ... };` line with

  ```rust
  use bevy::{
      asset::RenderAssetUsages,
      image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
      prelude::*,
      render::{
          mesh::{Indices, MeshVertexAttribute, PrimitiveTopology, VertexAttributeValues},
          primitives::Aabb,
          render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension, VertexFormat},
      },
  };

  use crate::render::foliage::trees::{add_tree, Builder, Detail};
  ```

  The `use atlas_world::foliage::{Kind, Tree};` line stays.
- **Check:** the move check. The `<` lines are those of task 2 and
  - `mesh::{Indices, MeshVertexAttribute, MeshVertexBufferLayoutRef, PrimitiveTopology, VertexAttributeValues},`
  - `render_resource::{`
  - `AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderRef, SpecializedMeshPipelineError, TextureDimension, TextureFormat, TextureViewDescriptor,`
  - `TextureViewDimension, VertexFormat,`
  - `use crate::render::{draw::DrawMode, foliage::trees::{add_tree, Builder, Detail}};`
- **Agent:** `mechanic`
- **After:** 2

### 4. `cards.rs`

- **Files:** `impostors/mod.rs`, new `impostors/cards.rs`.
- **Change:** move `ATTRIBUTE_CARD`, `ATTRIBUTE_CARD_CORNER`, `pack_leaves` and
  `cards_mesh`, with their doc comments. `kind_index` stays in `mod.rs`. `cards.rs`
  imports:

  ```rust
  use bevy::{
      asset::RenderAssetUsages,
      prelude::*,
      render::{
          mesh::{Indices, MeshVertexAttribute, PrimitiveTopology, VertexAttributeValues},
          primitives::Aabb,
          render_resource::VertexFormat,
      },
  };

  use super::{kind_index, KINDS};
  use atlas_world::foliage::Tree;
  ```

  In `mod.rs`: the `mod` and `pub use` lines become

  ```rust
  mod cards;
  mod material;

  pub use cards::{cards_mesh, pack_leaves, ATTRIBUTE_CARD, ATTRIBUTE_CARD_CORNER};
  pub use material::{card_material, CardExtension, CardMaterial};
  ```

  and the `use bevy::{ ... };` block becomes

  ```rust
  use bevy::{
      asset::RenderAssetUsages,
      image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
      prelude::*,
      render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension},
  };
  ```

  The two other `use` lines of `mod.rs` stay.
- **Check:** the move check. The `<` lines are those of task 3, no new ones.
- **Agent:** `mechanic`
- **After:** 3

### 5. `bake.rs`

- **Files:** `impostors/mod.rs`, new `impostors/bake.rs`, `impostors/tests.rs`.
- **Change:** move `SUPER`, `Atlas`, `Texel`, `shape`, `extents`, `view`, `dilate`,
  `coverage`, `halve`, `bake` and `atlas_images`, with their doc comments and derives.
  `CARD_LEVEL`, `VIEWS`, `TILE`, `KINDS` and `kind_index` stay in `mod.rs`. `bake.rs`
  imports:

  ```rust
  use bevy::{
      asset::RenderAssetUsages,
      image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
      prelude::*,
      render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension},
  };

  use super::{KINDS, TILE, VIEWS};
  use crate::render::foliage::trees::{add_tree, Builder, Detail};
  use atlas_world::foliage::{Kind, Tree};
  ```

  In `mod.rs`: the `mod` and `pub use` lines become

  ```rust
  mod bake;
  mod cards;
  mod material;

  pub use bake::{atlas_images, bake, Atlas};
  pub use cards::{cards_mesh, pack_leaves, ATTRIBUTE_CARD, ATTRIBUTE_CARD_CORNER};
  pub use material::{card_material, CardExtension, CardMaterial};
  ```

  (the module and the function `bake` may share the name), and all the other imports (the
  `use bevy::{ ... };` block, the `crate::` line and the `atlas_world` line) are replaced
  by the one line `use atlas_world::foliage::Kind;`. The module doc stays as it is.

  In `tests.rs`: below `use super::*;` add

  ```rust
  use atlas_world::foliage::Tree;
  use bevy::prelude::*;
  ```

- **Check:** the move check. The `<` lines are those of task 3, no new ones. Both
  `render::foliage::impostors::tests` tests pass.
- **Agent:** `mechanic`
- **After:** 4

### 6. Same picture

- **Files:** none (pictures under `target/split-impostors/`, not committed).
- **Change:** nothing. Take the picture again, with `ATLAS_SAVE` and `ATLAS_NO_CARDS`
  unset and the view noted under task 1 (if it isn't the first one, replace it in the
  command).
- **Check:**

  ```bash
  ATLAS_SCREENSHOT=target/split-impostors/after.png ATLAS_VIEW=60,140,85,-940,40,-915 cargo run --release && cargo run --release --example image_diff -- target/split-impostors/before.png target/split-impostors/after.png 0 50-1280
  ```

  `0 of ... pixels differ`, or no more than the two "before" pictures differed by in
  task 1. Anything more: report it, don't fix it.
- **Agent:** `mechanic`
- **After:** 5

### 7. Prose docs that name the old file

- **Files:** `README.md`, `docs/design/far-trees.md`.
- **Change:** path text only.
  - `README.md`: in the source tree, on the `foliage/` line, `impostors.rs` becomes
    `impostors/` (leave the rest of the line). Further down, `render/foliage/impostors.rs`
    becomes `render/foliage/impostors/`.
  - `docs/design/far-trees.md`: under "Cards", `render/foliage/impostors.rs` becomes
    `render/foliage/impostors/`. The test names `impostors::tests::...` are still right.
- **Check:**

  ```bash
  ! git grep -n "impostors\.rs" -- README.md docs/design && python scripts/check_docs.py
  ```

  (python3 on Linux.) No grep lines, and 0 errors.
- **Agent:** `mechanic`
- **After:** 5

**Left as they are.** Plans name the old file as the thing to split. These code comments
name `impostors.rs` too, and changing them is not a move:
`assets/shaders/foliage/cards.wgsl` (three: the header, which already says
`render/impostors.rs`, and at `VIEWS` and `pack_leaves`) and `src/terrain/stream.rs` (on
the card fields of `TerrainLod`).

### 8. Memory

- **Files:** `docs/memory/foliage.md`.
- **Change:** in the "Trees" bullet, "`render/foliage/impostors.rs` `cards_mesh`" becomes
  "`render/foliage/impostors/cards.rs` `cards_mesh`", and add after the sentence that
  ends "relit by PBR from the baked normal.": "The constants and `kind_index` are in
  `impostors/mod.rs`, the bake in `impostors/bake.rs`, the card material in
  `impostors/material.rs`." Set `updated:` to the day of the change. The `code:` entry
  `src/render/foliage` doesn't change.
- **Check:**

  ```bash
  ! git grep -n "impostors\.rs" -- docs/memory && python scripts/check_docs.py
  ```

  No grep lines, and 0 errors.
- **Agent:** `mechanic`
- **After:** 6, 7
