---
status: agreed
updated: 2026-12-25
---

# Plan: launch options, a config file, one data folder

## Now

- Built on `feature/launch-config`, reviewed, run on Windows; not yet run on Linux. The wish is the user's; the technical
  choices below are ours.
- Open: F6 to a slot with another world, then leaving, saves over that world (it was so before). The variables go once no
  branch or script sets them.

## The wish

"Instead of passing env variables, have launch options, and also more like a config.yaml parser that has all the
options etc. On top of this rename the saves folder as data/saves data/config because we are gonna have control
options, graphics, other stuff. World data is also gonna have other stuff other than chunks."

## Settings

- **One table** (`src/settings/options.rs`): each option's name, old variable, group, check, default, help. `--help`,
  the files and the checks all come from it. The values end in `dev::config::Config`, still asked through `config()`.
- **Order:** launch option, `ATLAS_*` variable, config file, default. The first that says something wins.
- **The variables stay for now**: other branches and `scripts/perf.py` (which also runs older builds) set them. Each one
  set is logged once with the option to use instead.
- **Launch options are strict** (unknown or bad: a message with the nearest name, exit code 2). Files are not: a warning
  and the default. A game must start whatever the file says.
- **Parsed by hand, no `clap`:** the table must drive files, variables and help alike, and that is the larger part.

## data/config

- **A file per group:** `graphics.yaml`, `controls.yaml`, `game.yaml`, not one `config.yaml`. The user named a folder, a mistake in one
  file doesn't cost the settings of the others, and a file can be copied to another machine alone (graphics stay, controls go).
- Flat `name: value` lines. Written if missing, with each option's default and a comment; never written again.
- A broken file: a warning with its line, defaults for that whole file, the file left as it is.
- **Read with `saphyr-parser`** (0.4.1, November 2026, pure Rust, no dependencies that matter): `serde_yaml` is archived, its forks
  (`serde_yaml_ng`, `serde_norway`) had no release since 2024. It gives the line of every value, which the
  messages need; `serde-saphyr` is maintained too, but checks a whole struct at once, where one bad value loses the rest.
- **Testing options are launch options only.** Screenshot and replay runs neither read nor write `data/config` unless `--data` is
  given: like the saves, so a picture doesn't depend on whose machine it is.
- **Keys** are translated where key events come in (`src/settings/keys.rs`): the game goes on asking for its default
  keys, so nothing else changes, and scripted presses and recordings mean the same whatever is bound.

## data/saves

```text
data/saves/world/          slot 1; world-2, world-3, world-4 the others
  world.yaml               name, format of the folder, seed, when saved
  world.bvs                window, camera, felled trees, torches (as before)
  chunks/r.<x>.<z>.bvr     the chunks (as before)
```

Later things (player, objects, simulation, the scratch file) get files or folders beside `chunks/`. A folder with a
newer `format` than the game knows is neither loaded nor written over.

- **`--save PATH`** names a world folder. A path to a file (`w.bvs`) still means the old layout, file and `w.regions/`.
- **Old saves:** every `saves/*.bvs` is copied at the first start: into `<name>.copying/`, each file forced to disk, read back and
  compared, then the folder renamed to its name. So a folder with its final name is whole, and what an interrupted
  copy left is thrown away and done again. `data/saves/copied.txt` lists what was dealt with, or a deleted world would
  come back from the old folder. The old folder is never written to.
- **Only into the usual `data/`:** another `--data` is a place of its own.
- **A copy that fails** keeps its slot from being saved to for that session, and so does a run that skips the copy (`--fresh`): else the fresh world would take the place,
  and the old one would never be copied.

## Where data/ is

In the working directory, where `saves/` was; `--data DIR` for another place.

## Not in this

A settings menu, changing options while playing, several named worlds to pick from.
