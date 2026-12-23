---
status: done
updated: 2026-12-23
---

# Plan: split `crates/world/src/regions.rs`

## Goal

Split `crates/world/src/regions.rs` (about 800 lines) into the folder `regions/`, as
section B ("Smaller files") of [repo-and-agent-workflow.md](../repo-and-agent-workflow.md)
describes. It is part of phase 3a there.

## Rules for every task

- **Moves only.** No renames, no fixes, no rewording. Items keep their doc comments and
  attributes. Don't run rustfmt on the files (the format commit is phase 3b).
- **Callers don't change.** Every `atlas_world::regions::X` and `crate::regions::X` path
  keeps working through `pub use` in `regions/mod.rs`. Submodules are private (`mod x;`).
- After a move, remove from `mod.rs` the imports the compiler reports as unused.
- Other agents may be working in this tree. Touch and commit only the files the task names.
- One commit per task.

## Where things end up

| File in `crates/world/src/regions/` | Holds |
|---|---|
| `mod.rs` | module doc, `mod` and `pub use` lines, `MAGIC`, `VERSION`, `REGION`, `VOLUME`, `chunk_of`, `struct Regions` |
| `codec.rs` | `Blob`, `encode`, `encode_edited`, `decode`, `decode_edited` |
| `store.rs` | `Decoded`, `DECODED`, `ChunkStore` |
| `jobs.rs` | `chunk_samples`, `owned_of`, `owned`, `ChunkSource`, `ChunkJob`, `encode_jobs`, `encode_chunk` |
| `files.rs` | `region_of`, `impl Regions`, `read_region`, `write_region` |
| `saves.rs` | `ChunkSaves`, `READY_BYTES` |
| `tests.rs` | the 8 tests |

## Tasks

### 1. Make the folder and move the tests out (done)

- **Files:** `crates/world/src/regions.rs` -> `crates/world/src/regions/mod.rs` (`git mv`),
  new `crates/world/src/regions/tests.rs`.
- **Change:** first run `cargo test --workspace` and note the passed and ignored totals:
  every later check compares with them. Then `git mv` the file. Move the body of
  `mod tests { ... }` to `tests.rs`, one indent level less, and leave
  `#[cfg(test)]` + `mod tests;` in `mod.rs`. Replace the two `use` lines at the top of the
  tests with these, so that later tasks can drop imports from `mod.rs` without breaking
  them:

  ```rust
  use std::sync::Arc;

  use atlas_voxel::{Material, Sample, APRON, S_MAX};
  use bevy_math::prelude::*;

  use super::*;
  use crate::{
      edits::EditStore,
      generator::WorldGen,
      terrain::{Terrain, STRIDE},
  };
  ```

  The `use crate::lod::...` line inside `coarse_nodes_see_saved_edits_as_made` stays.
- **Check:** `cargo test --workspace` shows the same totals as before the move.
- **Agent:** `mechanic`

### 2. `codec.rs` (done)

- **Files:** `regions/mod.rs`, new `regions/codec.rs`.
- **Change:** move `Blob` (with its derive), `encode`, `encode_edited`, `decode` and
  `decode_edited`. `codec.rs` needs `std::io::{Read, Write}`,
  `flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression}`, `atlas_voxel::Sample`
  and `super::VOLUME`. In `mod.rs`:
  `mod codec;` and `pub use codec::{decode, decode_edited, encode, encode_edited, Blob};`.
- **Check:** `cargo test --workspace`, same totals.
- **Agent:** `mechanic`
- **After:** 1

### 3. `store.rs` (done)

- **Files:** `regions/mod.rs`, new `regions/store.rs`.
- **Change:** move `Decoded`, `DECODED`, `ChunkStore`, its `Debug` impl and its
  `impl ChunkStore`. In `lay_over`, the path `super::edits::at_step` becomes
  `crate::edits::at_step`. `store.rs` needs `VecDeque`, `Arc`, `Mutex`, `IVec3`,
  `bevy_platform::collections::HashMap`, `atlas_voxel::{Sample, APRON}`,
  `crate::terrain::STRIDE` and `super::{chunk_of, decode_edited, Blob}`. In `mod.rs`:
  `mod store;` and `pub use store::{ChunkStore, Decoded};` (`Decoded` is returned by the
  public `ChunkStore::samples`).
- **Check:** `cargo test --workspace`, same totals.
- **Agent:** `mechanic`
- **After:** 2

### 4. `jobs.rs` (done)

- **Files:** `regions/mod.rs`, new `regions/jobs.rs`.
- **Change:** move `chunk_samples`, `owned_of`, `owned`, `ChunkSource`, `ChunkJob`,
  `encode_jobs` and `encode_chunk`. `chunk_of` stays in `mod.rs`. `jobs.rs` needs `Arc`,
  `Mutex`, `bevy_math::prelude::*`, `atlas_voxel::{Sample, APRON}`,
  `crate::{edits::EditStore, generator::WorldGen, terrain::{Terrain, STRIDE}}` and
  `super::{encode_edited, Blob, VOLUME}`. In `mod.rs`: `mod jobs;` and
  `pub use jobs::{chunk_samples, encode_jobs, owned_of, ChunkJob, ChunkSource};`.
- **Check:** `cargo test --workspace`, same totals.
- **Agent:** `mechanic`
- **After:** 3

### 5. `saves.rs` (done)

- **Files:** `regions/mod.rs`, new `regions/saves.rs`.
- **Change:** move `ChunkSaves` (with its `cfg_attr(feature = "ecs", ...)` and derive),
  `READY_BYTES` and `impl ChunkSaves`. `saves.rs` needs `VecDeque`, `Arc`, `IVec3`,
  `bevy_platform::collections::{HashMap, HashSet}`, `crate::edits::EditStore` and
  `super::Blob`. In `mod.rs`: `mod saves;` and
  `pub use saves::{ChunkSaves, READY_BYTES};`.
- **Check:** `cargo test --workspace`, same totals (the game enables `ecs`, so this also
  builds the `Resource` derive).
- **Agent:** `mechanic`
- **After:** 4

### 6. `files.rs` (done)

- **Files:** `regions/mod.rs`, new `regions/files.rs`, `regions/tests.rs`.
- **Change:** move `region_of`, the whole `impl Regions`, `read_region` and
  `write_region`. `struct Regions` stays in `mod.rs`. The tests call three private items,
  so give exactly these `pub(super)`: `Regions::file`, `Regions::beside_dir` and
  `read_region`. In `tests.rs` add `use super::files::read_region;`. `files.rs` needs
  `std::{path::{Path, PathBuf}, sync::Arc}`, `bevy_math::prelude::*`,
  `bevy_platform::collections::HashMap` and
  `super::{Blob, Regions, MAGIC, REGION, VERSION}`. In `mod.rs`: `mod files;` (nothing to
  re-export).
- **Check:** `cargo test --workspace && cargo clippy --workspace --all-targets`: same test
  totals, and no clippy warning that was not there before the split.
- **Agent:** `mechanic`
- **After:** 5

### 7. Comments that name the old file (done)

- **Files:** `crates/world/src/save.rs`, `crates/world/src/edits.rs`, `src/persist.rs`.
- **Change:** comments only. In the module doc of `save.rs` and at `EditStore::saved` in
  `edits.rs`, `regions.rs` becomes `regions/`. In `persist.rs`, the doc comment that ends
  "one the save keeps (`regions.rs`)" names `regions/saves.rs`.
- **Check:** `cargo check --workspace` succeeds, and `git diff` of the three files shows
  comment lines only.
- **Agent:** `mechanic`
- **After:** 6

### 8. Prose docs that name the old file (done)

- **Files:** `README.md`, `docs/design/world-and-lod.md`.
- **Change:** in the README's source tree, the `regions.rs` line under `crates/world`
  (described "chunk saves") becomes `regions/`; the `regions.rs` line under
  `crates/visibility` is a different file and stays. The heading "Saves
  (`world/regions.rs`, `world/save.rs`)" and the mention in `docs/design/world-and-lod.md` say
  `world/regions/`.
- **Check:** `git grep -n "world/regions\.rs" -- README.md docs/design/world-and-lod.md` prints
  nothing, and `python scripts/check_docs.py` reports 0 errors.
- **Agent:** `mechanic`
- **After:** 6

### 9. Memory and the area index (done)

- **Files:** `docs/memory/saves.md`, `docs/memory/structure.md`, `CLAUDE.md`.
- **Change:** in `saves.md`, the front matter `code:` entry becomes
  `crates/world/src/regions`, `updated:` the day of the change, and
  "(`world/regions.rs`)" in the text becomes "(`world/regions/`: `codec`, `store`, `jobs`,
  `files`, `saves`)". In `structure.md`, under "Where the tests are",
  `world/regions.rs` becomes `world/regions/tests.rs`, and `updated:` changes. In the
  `CLAUDE.md` table, `crates/world/src/{regions,save}.rs` becomes
  `crates/world/src/regions/`, `crates/world/src/save.rs`. Leave `regions.rs` in
  `docs/memory/culling.md`: it is the visibility crate's.
- **Check:** `git grep -nE "world/regions\.rs|\{regions,save\}" -- CLAUDE.md docs/memory`
  prints nothing, and `python scripts/check_docs.py` (python3 on Linux) reports 0 errors.
- **Agent:** `mechanic`
- **After:** 6, 7, 8

## Where the work differed

- Task 1: `use bevy_math::prelude::*;` in `tests.rs` was unused (`use super::*` brings it
  in), so task 6 removed it.
- Task 7: the comment in `edits.rs` is on the field `changed`, not `saved`.
- Task 8: `check_docs.py` could only reach 0 errors after task 9 fixed `saves.md`.
