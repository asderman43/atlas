---
status: agreed
updated: 2026-12-27
branch: claude/world-lab-080c31
---

# Plan: the world lab

The user, 2026-12-27: a "GUI to check how the generation change based on a random seed, configurations of generation
(height, add/remove noise layers, materials etc) and some solution for checking how biomes meet and how are they possible
to meet, so basically a special tooling for creating biomes." The choices below are ours.

## Now

- Built on `claude/world-lab-080c31`, not pushed: the tool, the layers and the terms. What the checks gave is at the end.
- Open: a 3D patch, and biomes as data (new ones, not only their limits). Neither is begun.

## Choices

1. **A Rust program of its own, `crates/lab`** (`cargo run --release -p atlas-lab`), with egui. It calls
   `atlas_world::generator`, so what it shows is what the game makes. The game doesn't depend on it, and a plain
   `cargo build` doesn't build it. Drawn with OpenGL: it shows flat pictures only.
2. **The YAML files are read by one crate, `crates/files`**, for the game and the lab: moved out of `src/settings` and
   `src/render/terrain/materials.rs`. It also writes them, so a file saved in the lab is one the game reads.
3. **The controls come from the generator's table** (`params::ROWS`): a new row there is a new control.
4. **A picture is a request.** Each view hands its newest request to a thread of its own, which works on all but two
   cores, coarse first, and drops what it does when a newer one comes. The window never waits.
5. **The map shows the ground as it is up close** at each place, whatever the zoom: heights a sample apart, not a pixel.
6. **The cut is made of real columns**, filled by the game's `fill`, one for each pixel across.
7. **A saved file changes only by a button.** A file changed on disk is read again by itself, unless there are changes here
   that aren't saved: then it asks.

## Which biomes can meet

A biome is where its weight is the largest (`crates/lab/src/kinds.rs`), the rest being meadows and mixed woods; autumn is
a tint over those and lush forest, so it counts as one where it is over half.

- **By the rules.** Heat and moisture change without a jump from place to place, so two biomes can touch only where
  their regions touch in the square of heat and moisture. Counted on a fine grid of that square, within what the values let
  heat and moisture reach. Touching at a corner only is told apart: such places are points, not borders.
- **In the world.** An area is sampled, and each change of biome between two samples is narrowed down to a unit, so that a
  thin strip of a third biome is found and not taken for a border of the two others. That gives the borders' lengths, and
  places to go to.

A pair in the world and not in the rules would be a mistake in one of them; a test looks for one.

## Layers

A list in `generation.yaml`, empty in the game's own:

```yaml
layers:
  crags: { kind: ridges, size: 300, height: 40, where: mountains, pattern: 1, active: on }
```

Each is a noise times a height times how much the place is of `where`, added to the land's height before the summits' easing
and the lowest ground's limit. Heights are all that the fast path and the bounds know of the land: they are taken from the
columns, so both take layers in without a change of their own.

`terms` in the same file leaves out parts of the land there are: massifs, terraces, peaks, meadows, dunes.

## Left out

- **A 3D patch.** The game shows that: the lab gives the command that opens it at a place.
- **New biomes.** The six and their rules are in code; the lab moves their limits.

## Checks

What they gave, 2026-12-27:

- `cargo test --workspace`: 282 passed, none failed, 6 ignored. Among them: fast and plain filling give the same samples
  with layers, bounds hold with steep ones, and no pair of biomes meets in the world that the rules say can't.
- `chunk_speed -- digest`: `fd4b66c0e31be682`, as before.
- `chunk_speed -- time`, three runs each in turn: a chunk's columns take about 0.5% longer (level 0: 0.637 to 0.641 ms),
  the whole chunk the same within the runs' spread (3.92 and 3.90 ms).
- `cargo clippy --workspace --all-targets`: none from `crates/lab` or `crates/files`. It fails on four comparisons with
  `NEAR` in `src/terrain`, which were there before this branch.
- Each page and map was looked at in a picture. The game, given a file with three layers and a term off, showed the
  layers' crags where the lab has them.
