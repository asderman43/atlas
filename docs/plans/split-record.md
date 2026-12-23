---
status: proposed
updated: 2026-12-23
---

# Plan: split `src/dev/record.rs`

## Goal

Split `src/dev/record.rs` (641 lines) into the folder `src/dev/record/`, as section B
("Smaller files") of [repo-and-agent-workflow.md](repo-and-agent-workflow.md)
describes. It is part of phase 3a there. Not part of this work: the rustfmt pass, and
splitting `record_frames`, which moves whole and unchanged.

## Rules for every task

- **Moves only.** No renames, no fixes, no rewording. Items keep their doc comments and
  attributes. Cut and paste the text exactly. Don't run rustfmt (phase 3b).
- **Callers don't change.** Every `crate::dev::record::X` path keeps working through
  `pub(crate) use` in `record/mod.rs`. Submodules are private (`mod x;`). `pub mod record;`
  in `src/dev/mod.rs` stays.
- **One item becomes more visible:** `utc_stamp`, to `pub(super)`. Nothing else. The
  structs, their private fields, the constants and the statics stay in `mod.rs`, where
  child modules can see them.
- File formats don't change: column names, event kinds, file names, `meta.txt`.
- Each new file starts with the one-line `//!` its task gives.
- Put each new file's `use` block exactly as written here.
- Other agents may be working in this tree. Touch and commit only the files the task names.
- One commit per task.
- Tasks run one after another, in the same worktree: they all edit `record/mod.rs`, and
  task 6 reads what task 1 left under `target/`.
- `python scripts/check_docs.py` reports the old path in `docs/guides/perf-tooling.md` as
  missing from task 1 until task 7. That is expected.

## Where things end up

| File in `src/dev/record/` | Holds |
|---|---|
| `mod.rs` | module doc; `use`, `mod` and `pub(crate) use` lines; `FRAME_COLUMNS`, `RECORD_COLUMNS`, `THREAD_PERIOD_MS`, `GPU_PERIOD_MS`, `MEMORY_EVERY`, `JUMP`, `HITCH_CONTEXT_S`; `FrameLog`, `impl FrameLog`; the structs `Recording` and `Recorder`; `RECORDING`, `EVENTS`, `STARTUP`; `memory_mb` |
| `recording.rs` | `impl Recording` (`start`, `stop`), `impl Recorder` (`from_config`), `toggle_recording`, `stop_on_exit`, the test `a_recording_writes_its_files` |
| `frame.rs` | `tracy_plots`, `FrameState`, `record_frames` |
| `events.rs` | `event` |
| `clock.rs` | `utc_stamp`, `civil_from_days`, the test `dates_come_out_right` |

Why this way:

- The structs are in `mod.rs`, their `impl`s apart from them: `record_frames` reads many
  private fields, which a sibling could not see if a struct were defined in `recording.rs`.
- `Recording::stop` stays private: all its callers and its test are in `recording.rs`.
- The three statics are shared by two or three files each, so they stay in `mod.rs`.
  `events.rs` is therefore small (the one function, about 30 lines).
- `FrameState` needs no re-export: it is only a parameter of `record_frames`.
- The tests module splits in two, one test beside what it tests, so that neither `stop`
  nor `civil_from_days` has to be seen from outside its file.
- `frame.rs` will be about 320 lines, over the 300 aimed at, because of `record_frames`.

Code outside the file that uses these items, none of which needs an edit: `src/app.rs`
(`record_frames`, `stop_on_exit`, `toggle_recording`, `FrameLog`, `Recorder`), `src/ui.rs`
(`Recorder`, its field `on`), `src/persist.rs`, `src/terrain/stream.rs` and
`src/terrain/window.rs` (`event`). `src/dev/replay.rs` uses nothing from the recorder; it
reads the `frames.csv` it writes (through `atlas_perf::replay`).

## The move check

Tasks 1 to 5 use this command (Git Bash or Linux, from the repository root). It runs the
recorder's tests, then lists the lines of the original file (commit `1dc7ef9`) that are no
longer anywhere in the folder, ignoring indentation and order. A `<` line that a task does
not list as expected means code was changed or lost.

```bash
cargo test -p atlas dev::record && { diff <(git show 1dc7ef9:src/dev/record.rs | tr -d '\r' | sed 's/^ *//; /^$/d' | sort) <(cat src/dev/record/*.rs | tr -d '\r' | sed 's/^ *//; /^$/d' | sort) | grep '^<'; true; }
```

In every run: 2 tests pass, and no compiler warning names a file under `dev/record`.

## The recording check

Tasks 1 and 6 run this, with `W=before` and `W=after`. It opens the game for about 10
seconds (Git Bash on Windows, or Linux). It records the whole run with `ATLAS_RECORD`,
stops that with a scripted F8, starts a second recording with another F8 (into
`recordings/`, ended by the exit), and writes down what must not change: the file names,
the headers, the number of columns, the event kinds, the shape of the hitch reports and
`meta.txt`. `ATLAS_RECORD_HITCH_MS=0` makes every playing frame a hitch.

```bash
W=before; R=target/record-check
rm -rf $R/run $R/$W && mkdir -p $R/run && touch $R/run/mark &&
ATLAS_RECORD=$R/run/rec ATLAS_RECORD_HITCH_MS=0 ATLAS_FRAME_LOG=$R/run/frames.log \
ATLAS_SCREENSHOT=$R/run/shot.png ATLAS_SCREENSHOT_SECS=8 ATLAS_VIEW=60,100,85,22,48,30 \
ATLAS_PRESS="E@2-3,F8@5,F8@6" cargo run &&
F8=$(find recordings -mindepth 1 -maxdepth 1 -type d -newer $R/run/mark) && mv "$F8" $R/run/f8 &&
{ head -n1 $R/run/frames.log
  for d in $R/run/rec $R/run/f8; do
    echo "== ${d##*/}"; ls $d
    head -qn1 $d/frames.csv $d/events.csv $d/threads.csv
    awk -F, '{print NF}' $d/frames.csv | sort -u
    cut -d, -f3 $d/events.csv | sort -u
    sed 's/[0-9][0-9.]*/N/g' $d/hitches.txt | tr -s ' ' | cut -d: -f1 | sort -u
    grep -v '^started' $d/meta.txt
  done
} | tr -d '\r' > $R/$W.txt &&
python scripts/record_report.py $R/run/rec > /dev/null && mv $R/run $R/$W && wc -l $R/$W.txt
```

(`python3` on Linux.) It succeeds if it ends with the line count of `$R/$W.txt`.

## Tasks

### 1. Make the folder, and note the baseline

- **Files:** `src/dev/record.rs` -> `src/dev/record/mod.rs` (`git mv`), this plan (the
  numbers).
- **Change:** before editing, check that `git diff 1dc7ef9 -- src/dev/record.rs` is empty
  (if not, stop: the plan is out of date). Run `cargo test --workspace`,
  `cargo clippy --workspace --all-targets` and `cargo check -p atlas --features
  tracy,profile,perf`. Write under this task: the passed and ignored test totals, the
  clippy warning count, and whether the feature check passed and how many warnings it
  gave (tasks 3 and 5 run it; if it fails here, say why, and leave it out of their
  checks). Run the recording check with `W=before`. Then `git mv` the file. Its text
  doesn't change.
- **Check:** the move check: 2 tests pass; no `<` lines.
- **Agent:** `mechanic`

### 2. `clock.rs`

- **Files:** `record/mod.rs`, new `record/clock.rs`.
- **Change:** move `utc_stamp` and `civil_from_days`, with their doc comments, and the
  test `dates_come_out_right`. Change `fn utc_stamp` to `pub(super) fn utc_stamp`.
  `clock.rs` has no `use` lines outside its tests, and is laid out as:

  ```rust
  //! The UTC date and time, for a recording's folder and `meta.txt`.

  // utc_stamp, civil_from_days

  #[cfg(test)]
  mod tests {
      use super::*;

      // dates_come_out_right, with its #[test]
  }
  ```

  In `mod.rs`, after the `use crate::{ ... };` block, add:

  ```rust
  mod clock;

  use clock::utc_stamp;
  ```

  The other test stays in `mod.rs`'s `mod tests`.
- **Check:** the move check: 2 tests pass; the only `<` line is
  `fn utc_stamp(between: &str, colon: &str) -> String {`.
- **Agent:** `mechanic`
- **After:** 1

### 3. `events.rs`

- **Files:** `record/mod.rs`, new `record/events.rs`.
- **Change:** move the function `event`, with its doc comment. `RECORDING`, `EVENTS` and
  `STARTUP` stay in `mod.rs`. `events.rs`:

  ```rust
  //! One-off events, filed under the frame they happen in.

  use std::sync::atomic::Ordering::Relaxed;

  use super::{EVENTS, RECORDING, STARTUP};
  ```

  In `mod.rs`: add `mod events;` and `pub(crate) use events::event;`. No `use` line is
  removed (`Relaxed` is still used by `start` and `stop`).
- **Check:** the move check with `cargo check -p atlas --features tracy,profile,perf && `
  in front of it (`event` has `cfg(feature = "tracy")` code): 2 tests pass; the only `<`
  line is that of task 2; the feature check has no new warning.
- **Agent:** `mechanic`
- **After:** 2

### 4. `recording.rs`

- **Files:** `record/mod.rs`, new `record/recording.rs`.
- **Change:** move `impl Recording`, `impl Recorder` (with its doc comment),
  `toggle_recording`, `stop_on_exit`, and the test `a_recording_writes_its_files`. The
  structs `Recording` and `Recorder` stay in `mod.rs`. `recording.rs`:

  ```rust
  //! Starting and stopping a recording: from `ATLAS_RECORD`, by F8, on exit.

  use std::{
      collections::VecDeque,
      fs::File,
      io::{BufWriter, Write},
      path::{Path, PathBuf},
      sync::atomic::Ordering::Relaxed,
      time::Instant,
  };

  use bevy::prelude::*;

  use super::{
      clock::utc_stamp, memory_mb, Recorder, Recording, FRAME_COLUMNS, GPU_PERIOD_MS, RECORDING, RECORD_COLUMNS,
      THREAD_PERIOD_MS,
  };
  use crate::dev::config::config;
  ```

  and, at its end:

  ```rust
  #[cfg(test)]
  mod tests {
      use super::*;
      use super::super::{event, EVENTS};

      // a_recording_writes_its_files, with its #[test]
  }
  ```

  In `mod.rs`: remove the now empty `#[cfg(test)] mod tests { ... }` with its
  `use super::*;`; add `mod recording;` and
  `pub(crate) use recording::{stop_on_exit, toggle_recording};`; remove
  `use clock::utc_stamp;` (keep `mod clock;`); and change the line
  `atomic::{AtomicBool, Ordering::Relaxed},` to `atomic::AtomicBool,`, leaving the rest of
  the `use std` block as it is.
- **Check:** the move check: 2 tests pass; the only `<` lines are
  `fn utc_stamp(between: &str, colon: &str) -> String {` and
  `atomic::{AtomicBool, Ordering::Relaxed},`.
- **Agent:** `mechanic`
- **After:** 3

### 5. `frame.rs`

- **Files:** `record/mod.rs`, new `record/frame.rs`.
- **Change:** move `tracy_plots`, `FrameState` and `record_frames`, with their doc
  comments and attributes. In `mod.rs` they are one block, from the line
  ``/// With `--features tracy`, the frame's counters`` up to, not including,
  `/// Resident and peak resident memory`: copy it with a tool such as `sed`, don't retype
  it. `record_frames` is not touched inside. `frame.rs` starts:

  ```rust
  //! The frame just ended: its row, hitch report and Tracy plots.

  use std::io::Write;

  use bevy::{ecs::entity::Entities, ecs::system::SystemParam, prelude::*};

  use atlas_world::{edits::EditStore, regions::ChunkSaves};

  use super::{memory_mb, FrameLog, Recorder, EVENTS, HITCH_CONTEXT_S, JUMP, MEMORY_EVERY, STARTUP};
  use crate::{
      app::AppState,
      dev::config::config,
      persist::Saving,
      render::MainCamera,
      terrain::{stream::TerrainLod, window::WindowMove},
  };
  ```

  In `mod.rs`: add `mod frame;` and `pub(crate) use frame::record_frames;`. Remove
  `use bevy::{ecs::entity::Entities, ...};` and
  `use atlas_world::{edits::EditStore, regions::ChunkSaves};`. In their place, and in
  place of the whole `use crate::{ ... };` block, `mod.rs` has:

  ```rust
  use bevy::prelude::*;

  use crate::app::AppState;
  ```

  The `use std` block and the module doc stay as they are.
- **Check:** the move check with
  `cargo check -p atlas --features tracy,profile,perf && cargo test --workspace && cargo clippy --workspace --all-targets && `
  in front of it. The `<` lines are those of task 4, no more; the workspace totals equal
  those noted in task 1; no clippy or feature-check warning is new.
- **Agent:** `mechanic`
- **After:** 4

### 6. The recorder still works

- **Files:** none (writes under `target/record-check/`).
- **Change:** run the recording check with `W=after`.
- **Check:** `diff target/record-check/before.txt target/record-check/after.txt` prints
  nothing. A difference in the event kinds or in the hitch reports' shapes can come from
  timing: run `after` once more. A difference in file names, headers, column count or
  `meta.txt`, or one that stays, is a failure: stop and report it.
- **Agent:** `mechanic`
- **After:** 5

### 7. Prose docs that name the old file

- **Files:** `README.md`, `docs/guides/perf-tooling.md`, `docs/guides/commands.md`,
  `docs/design/structure.md`.
- **Change:** path text only. In the README's source tree, `record.rs` under `dev/`
  becomes `record/` (keep the description column aligned). In `perf-tooling.md`, the front
  matter `code:` entry `src/dev/record.rs` becomes `src/dev/record`, the "Recorder" row's
  `src/dev/record.rs` becomes `src/dev/record/`, and `updated:` becomes the day of the
  change. In `commands.md`, on the `ATLAS_RECORD=dir` line, `dev/record.rs` becomes
  `dev/record/`. In `docs/design/structure.md`, in the tree, `record.rs` becomes
  `record/`.

  Left as they are: the comments in `crates/perf/src/lib.rs` (line 2) and
  `scripts/record_report.py` (line 2), which name `src/dev/record.rs` and are code, not
  part of this move; and the history in `docs/plans/`. The `dev::record::...` paths in
  comments and docs are still right.
- **Check:**
  `git grep -n "record\.rs" -- README.md docs/guides docs/design; python scripts/check_docs.py`
  (python3 on Linux): `git grep` prints nothing, and the checker reports 0 errors.
- **Agent:** `mechanic`
- **After:** 6

### 8. Memory

- **Files:** `docs/memory/play-dev.md`.
- **Change:** add this bullet after the "Cursor" bullet, and set `updated:` to the day of
  the change:

  > - **Recorder.** `dev/record/`: `mod.rs` has the types (`Recording`, `Recorder`,
  >   `FrameLog`), the constants and the event queue; `recording.rs` start, stop and F8;
  >   `frame.rs` `record_frames` (the frame's row, hitch reports, Tracy plots);
  >   `events.rs` `event`; `clock.rs` the UTC date. Test: `cargo test -p atlas dev::record`.

- **Check:** `python scripts/check_docs.py` reports 0 errors.
- **Agent:** `mechanic`
- **After:** 7
