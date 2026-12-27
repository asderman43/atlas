---
status: current
updated: 2026-12-27
code: [src/settings, src/play, src/dev, src/ui.rs]
---

# Camera, cursor and developer tools

**Check a change with:** `cargo test -p atlas`; a scripted run (`docs/guides/commands.md`).

The launch options are listed in `docs/guides/commands.md`. Recording and profiling: `docs/guides/perf-tooling.md`.

- **Settings.** `src/settings/`, read once by `settings::launch` (from `main`) into `dev::config::Config`, which everything asks through `config()`. `options.rs` is the table: a row per option with its name, old `ATLAS_*` variable, group, check, default and help; `--help`, the files and the checks are made from it. **A new option is a row there and a field in `Config`** (a test fails if one is missing). Order (`Sources::get`): launch option, variable, file, default. `Config::from_vars` asks by the variable's name, or the option's where there never was a variable; values come in the variable's form, so `vsync: off` is `ATLAS_NOVSYNC` being there.
- **The game's own files**, in `assets/` and in git: `world/generation.yaml` (`crates/files/src/generation.rs`; another for one run: `--generation FILE`) and `textures/terrain/materials.yaml` (`crates/files/src/materials.rs`). A table deep and with lists, read by `nested.rs` there, and written by the lab; every run reads them, screenshots too. Mistakes are warnings and the default, as below.
- **Config files.** `files.rs`: `data/config/{graphics,controls,game}.yaml`, a file per group, flat `name: value` lines read with `saphyr-parser`. Written if missing (`create_new`), never again. A bad line costs itself, broken YAML the whole file; both are warnings with the line, logged by `settings::report` once there is a log. Since the defaults are written out, a default changed in the code doesn't reach a player who has the file. Screenshot and replay runs use no files unless `--data` is given.
- **Keys.** `keys.rs` turns the player's keys into the default ones as the events come in (`translate`, before `InputSystems`), so all other code asks for the default key (`KeyE` is dig), and `--press`, recordings and replays mean the same whatever is bound. What shows a key to the player asks `config().bindings.label("key-dig")`. The material keys 1 to 8, the console's key and Escape can't be bound; the console gets the keys as they are. No change while playing, no menu.

- **Camera.** `play/camera.rs`: a noclip camera (`NoclipCamera` yaw/pitch/speed), off in `--view` runs so shots are the ones asked for; `cursor_ray` aims at the screen centre while the mouse is locked. The window follows the camera itself. There is no character, orbit camera or sound (`docs/decisions/2026-12-07-no-character-or-sound.md`).
- **Cursor.** `show_brush` draws a faint dome of the brush's size where E/R would act (window hits only, `Terrain::raycast`; red digging; hidden in screenshot runs). `play/cursor.rs` `cursor_hit`: the nearer of the window's raycast and `ground_hit` (height-field march outside the window box), refined in a cached `FarPatch` (2×2×2 chunks, generator + edits). Far edits are recorded in the store (window gets any overlap).
