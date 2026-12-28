---
status: current
updated: 2026-12-28
---

# How Minecraft Java describes terrain and biomes as data

**Question.** How does Java 1.18 to the newest release (26.4.1, 2026-12-17, *reported*,
[mcmeta versions](https://raw.githubusercontent.com/misode/mcmeta/summary/versions/data.json))
describe terrain and biomes as data, and what makes that easy or hard to change?

## Answer

- **Shape** is a tree of math nodes (density functions). A few slow 2D noises go through nested
  splines to an offset (height), a factor (steepness) and jaggedness.
- **Biomes** are boxes in a 6D space of those and other noises; the nearest box wins. A biome
  entry does not set height: terrain and biomes only share input noises.
- **Editing is hard** because one biome is spread over a biome file, a placement list and the
  surface rules (the last two are whole-vanilla overrides), splines nest four deep, and worldgen
  needs the world reopened.

Cell interpolation and its speed: see [chunk-generation.md](chunk-generation.md).

"Wiki" below is the community [minecraft.wiki](https://minecraft.wiki) (or a mirror), not Mojang.
(Read whole, 1.21.4: `desert.json` has no height and no ground blocks; the `offset` spline nests four deep and has 253
points; the surface rule names the desert.) Vanilla JSON is Mojang's data as extracted by [mcmeta](https://github.com/misode/mcmeta), read
through a summarising fetch tool.

## 1. Terrain shape

**Density functions** map a position to a number; JSON files under `worldgen/density_function`.
Types, as of late 2025 ([wiki mirror](https://wiki.ronlab.site/content/minecraftwiki_en_all_maxi_2025-11/Density_function)):

| Group | Nodes |
|---|---|
| math | `add mul min max abs square cube invert clamp squeeze half_negative quarter_negative` |
| sources | `constant noise shifted_noise shift shift_a shift_b weird_scaled_sampler old_blended_noise end_islands y_clamped_gradient` |
| control | `spline range_choice find_top_surface` |
| caching and resolution | `interpolated flat_cache cache_2d cache_once cache_all_in_cell` |
| engine hooks | `blend_alpha blend_offset blend_density beardifier` |

The set moves. 26.4 renames `interpolated` to `upscale` (five interpolation modes), adds
`domain_warp` and removes `default_block` from noise settings
([wiki 26.4](https://minecraft.wiki/w/Java_Edition_26.4)). The vanilla 26.4.1
[`final_density`](https://raw.githubusercontent.com/misode/mcmeta/26.4.1-data-json/data/minecraft/worldgen/density_function/overworld/final_density.json)
uses `upscale` (cells 4x8x4, *reported*), `lerp` and `gradient`.

**noise_router** names which function feeds what. In 26.4.1 it has `continents`, `erosion`,
`ridges`, `temperature`, `vegetation`, `depth`, `final_density` and `chunk_surface_level`
([overworld.json](https://raw.githubusercontent.com/misode/mcmeta/26.4.1-data-json/data/minecraft/worldgen/noise_settings/overworld.json));
1.21.4 also had fields for aquifers and ore veins
([1.21.4](https://raw.githubusercontent.com/misode/mcmeta/1.21.4-data-json/data/minecraft/worldgen/noise_settings/overworld.json)).
Only `final_density` shapes the ground; the climate fields place biomes (wiki,
[Noise router](https://minecraft.wiki/w/Noise_router)).

**The recipe** (1.21.4, formulas written out from
[`sloped_cheese`](https://raw.githubusercontent.com/misode/mcmeta/1.21.4-data-json/data/minecraft/worldgen/density_function/overworld/sloped_cheese.json),
[`depth`](https://raw.githubusercontent.com/misode/mcmeta/1.21.4-data-json/data/minecraft/worldgen/density_function/overworld/depth.json),
[`ridges_folded`](https://raw.githubusercontent.com/misode/mcmeta/1.21.4-data-json/data/minecraft/worldgen/density_function/overworld/ridges_folded.json)):

- `depth = gradient(y: -64 -> 1.5, 320 -> -1.5) + offset`
- `density = 4 * quarter_negative((depth + jaggedness * half_negative(noise)) * factor) + base_3d_noise`
- `ridges_folded = 1 - |3|w| - 2|`, where `w` is the `ridges` (weirdness) noise.

So `offset` moves the ground up and down, `factor` sets how fast density changes with height
against the 3D noise (small factor: more overhangs and floating shapes; *estimated*, from the
formula), and `jaggedness` adds spikes to peaks.

**Splines.** `offset`, `factor` and `jaggedness` are each a `spline`: a `coordinate` (a density
function) and points of `location`, `value`, `derivative`; a value may be another spline
on another coordinate. Between points it is a cubic Hermite curve, outside them a straight line
by the end derivative ([deepslate](https://raw.githubusercontent.com/misode/deepslate/main/src/math/CubicSpline.ts),
misode's reimplementation). The nesting is `continents` -> `erosion` -> `ridges_folded` ->
`ridges` ([jaggedness](https://raw.githubusercontent.com/misode/mcmeta/1.21.4-data-json/data/minecraft/worldgen/density_function/overworld/jaggedness.json)).
`factor` nests the same way, with ten erosion points under its continents point -0.15
([factor](https://raw.githubusercontent.com/misode/mcmeta/1.21.4-data-json/data/minecraft/worldgen/density_function/overworld/factor.json)).

**A real example**: the first five points of the 26.4.1
[`offset` spline](https://raw.githubusercontent.com/misode/mcmeta/26.4.1-data-json/data/minecraft/worldgen/density_function/overworld/offset.json),
coordinate `continents`, all derivatives 0. The values are *reported*; heights are *estimated*
as `63.5 + 128 * value` (the file adds -0.50375 to the spline; 3D noise left out).

| continents | value | about y | reads as |
|---|---|---|---|
| -1.1 | 0.044 | 69 | land far out at sea (mushroom islands) |
| -1.02 | -0.2222 | 35 | deep ocean floor, flat up to |
| -0.51 | -0.2222 | 35 | here |
| -0.44 | -0.12 | 48 | ocean floor, flat up to |
| -0.18 | -0.12 | 48 | here; from -0.16 the values are splines on `erosion` |

Two equal points make a shelf; two different ones make a slope between shelves.

## 2. Biome placement

The `multi_noise` biome source holds a list of `{biome, parameters}`: `temperature`,
`humidity`, `continentalness`, `erosion`, `weirdness`, `depth` (each a value or a `[min, max]`)
and `offset`. One biome may have many entries
([wiki, Dimension definition](https://minecraft.wiki/w/Dimension_definition); a real entry in
[Terralith](https://raw.githubusercontent.com/Stardust-Labs-MC/Terralith/HEAD/data/minecraft/dimension/overworld.json)).

- **Choice.** Smallest sum, over the six, of the squared distance from the sampled value to the
  entry's interval (0 inside it), plus `offset` squared. `offset` is thus a handicap: the larger,
  the rarer the entry. An R-tree does the search
  ([deepslate Climate.ts](https://raw.githubusercontent.com/misode/deepslate/main/src/worldgen/biome/Climate.ts)).
- **Gaps** can't happen: somewhere outside every box still has a nearest one
  ([wiki, World generation](https://minecraft.wiki/w/World_generation)).
- **Overlaps.** Inside two boxes both score 0 plus offset. In deepslate only a strictly better
  score replaces the current best, and the search starts from the last answer, so a tie is not
  decided by list order. 26.4 now rejects entries of different biomes that overlap on every
  parameter at the same offset
  ([wiki 26.4 Snapshot 1](https://minecraft.wiki/w/Java_Edition_26.4_Snapshot_1)).
- **Resolution.** One biome per 4x4x4 blocks
  ([wiki](https://minecraft.wiki/w/Dimension_definition); deepslate samples at `x << 2`).
- **Ranges used by vanilla**: five temperature, five humidity, seven continentalness and seven
  erosion bands; depth grows 1/128 per block down and separates cave biomes
  ([wiki](https://minecraft.wiki/w/World_generation)).
- **Where vanilla's list lives**: in Java code. The data pack's parameter list file is only
  `{"preset": "minecraft:overworld"}`
  ([26.4.1](https://raw.githubusercontent.com/misode/mcmeta/26.4.1-data-json/data/minecraft/worldgen/multi_noise_biome_source_parameter_list/overworld.json)).

## 3. Borders and height

**1.18 and later.** A biome entry holds no height. Height comes from the splines of section 1,
on noises that biome choice also reads: the wiki calls it a "soft link"
([World generation](https://minecraft.wiki/w/World_generation)). The wiki, citing Henrik
Kniberg's snapshot video of 2021-07-13, says terrain generation "is now independent from
biomes", which gives natural variation of height inside any biome
([1.18 experimental snapshot 1](https://minecraft.wiki/w/Java_Edition_1.18_Experimental_Snapshot_1)).
Exception: some surface rules add shape for one biome (eroded badlands' extensions,
[wiki 26.4](https://minecraft.wiki/w/Java_Edition_26.4)).

**Before 1.18.** Each biome had `depth` (base height) and `scale` (variation): `mountains` was
1.0 and 0.5 ([1.17.1](https://raw.githubusercontent.com/misode/mcmeta/1.17.1-data-json/data/minecraft/worldgen/biome/mountains.json),
*reported*). To avoid walls at borders, the generator averaged both over a 5x5 neighbourhood,
weight `10 / sqrt(dx² + dz² + 0.2) / (depth + 2)`, halved for neighbours higher than the centre.
This is from a third-party
[Python port of 1.16.1](https://raw.githubusercontent.com/IsolatedSingularity/Minecraft-Generation/main/Code/core/vanilla_terrain.py),
not from Mojang's code.

**Why they changed**: only the reason above, second hand (see "Not found").

## 4. What a biome file holds, and what it does not

**In it** ([wiki](https://minecraft.wiki/w/Biome_definition_(Java_Edition));
[26.4.1 plains](https://raw.githubusercontent.com/misode/mcmeta/26.4.1-data-json/data/minecraft/worldgen/biome/plains.json)):
`temperature`, `downfall`, `has_precipitation`, `temperature_modifier`, `effects` (water, grass,
foliage colours), `attributes` (sky, fog, sound, mob spawns, moved there over 25w42a to 26.3),
`carvers`, `features` (vegetation and ores by generation step).

**Not in it**: where it is (the dimension's biome list), its ground blocks (surface rules), its
landform (the splines). Its `temperature` is not the placement temperature: placement reads the
router's noise.

**One new biome with its own ground**, data pack only, 26.3 and later: at least 3 files
(*estimated* by reading the formats):

1. `data/<ns>/worldgen/biome/<name>.json`.
2. An override of `data/minecraft/dimension/overworld.json` (or the world preset) with the whole
   biome list inline, because the preset can't be appended to. Terralith's is 1,066,755 bytes
   (*reported* by GitHub's
   [contents API](https://api.github.com/repos/Stardust-Labs-MC/Terralith/contents/data/minecraft/dimension)).
3. An override of the vanilla surface rule (`worldgen/material_rule/overworld/surface.json`;
   up to 26.2, the whole `noise_settings/overworld.json`).

Plus tags if structures or mobs should treat it like other biomes.

## 5. Surface rules

Since 26.3 called **material rules**, in their own folders `worldgen/material_rule` and
`worldgen/material_condition`, referenced from noise settings' `material_rule`
([wiki 26.3 Snapshot 1](https://minecraft.wiki/w/Java_Edition_26.3_Snapshot_1)); before, one
inline `surface_rule` tree. It is a decision tree
([wiki, Surface rule](https://minecraft.wiki/w/Surface_rule)):

- Rules: `block`, `condition` (`if_true` / `then_run`), `sequence` (first that matches wins),
  `bandlands`, `ore_vein`.
- Conditions: `biome`, `stone_depth`, `y_above`, `water`, `steep`, `hole`, `temperature`,
  `noise_threshold`, `vertical_gradient`, `above_preliminary_surface`, `not`.
- Vanilla 26.4.1 order: bedrock floor, two ore veins, the surface rules (above the preliminary
  surface only), underground, then stone
  ([overworld.json](https://raw.githubusercontent.com/misode/mcmeta/26.4.1-data-json/data/minecraft/worldgen/material_rule/overworld.json)).
- Inside the surface part, biome special cases come first and grass and dirt last. So a new
  biome's rule must go above the default
  ([wiki tutorial](https://minecraft.wiki/w/Tutorial:Custom_world_generation)).

## 6. What is hard, slow, or reloadable

- **Reload**: no. `/reload` skips worldgen; exit and reopen the world or restart the server,
  and such packs are marked experimental ([wiki, Data pack](https://minecraft.wiki/w/Data_pack)).
- **Packs collide.** Terralith's page says other overworld biome packs or mods likely conflict
  without an add-on ([Stardust Labs wiki](https://stardustlabs.miraheze.org/wiki/Terralith)).
  Expanded Ecosphere (William Wythers) reports poor compatibility and was split for it
  ([Modrinth](https://modrinth.com/mod/expanded-ecosphere)). A user editing noise scales in
  Terralith's files lost the effect once Tectonic overrode them; Tectonic v3 added config
  options for those scales instead
  ([issue 222](https://github.com/Apollounknowndev/tectonic/issues/222)). Tectonic also has an
  in-game config screen ([Modrinth](https://modrinth.com/mod/tectonic)).
- **Deep trees cost time.** Another server's author (not vanilla's code) measured Terralith
  with Terratonic at 31-38 ms of terrain per chunk against 5.4 for vanilla, "almost all" of the
  extra in density functions; skipping needless vertical sampling brought it to about 11
  ([Obsidian PR 692](https://github.com/ObsidianMC/Obsidian/pull/692), *reported*).
- **Many biomes**: no measured cost found. The R-tree search suggests it is small (*estimated*).

## Options for atlas

Atlas now: one height function; biome *weights* from heat and moisture by smooth ramps,
meadow the remainder (`generator/shape.rs`); `layers` already are noise, height and a place,
and the place may be a biome (`generator/layers.rs`).

| Choice | Options | Cost |
|---|---|---|
| where height comes from | fields and curves only (MC 1.18+) | a biome can't alone ask for hills |
| | per biome (MC before 1.18) | borders need blending; atlas's ramp weights would give it, but height and biome stay tied |
| biome choice | nearest box (MC) | no gaps, order barely matters; hard borders, one biome per place, sizes hard to predict |
| | priority shares (draft) | smooth weights; moving an entry changes the world; needs a default for the rest |
| | each entry's weight, then normalised | order-free; overlaps mix instead of one winning |
| landform shape | nested splines (MC) | any combination; hard to read and edit |
| | noise, one curve, masks (draft) | easy; "ridges differ by erosion" needs several landforms |

## Does Minecraft support the draft?

**Supports**

- Named slow fields read by both terrain and biomes: the noise_router with continents, erosion
  and ridges. It is what keeps mountains and their biomes agreeing.
- A curve from noise to height: the splines. A curve with flat stretches is already terraces and
  shelves; a steep piece is a cliff.
- Biomes as ranges on fields.

**Contradicts, or warns**

- *Order.* Minecraft has no priority among entries; the nearest wins. "First takes its share
  first" is a different rule. It suits blended weights, which atlas has and Minecraft's biome
  choice does not, but the lab should show each biome's actual share, and gaps need a named
  default entry.
- *Landforms bound to biomes* (today's `Where::Desert` and the like) tie height to biome, as
  before 1.18. Atlas's ramps keep that from making walls, but Minecraft's way is "where" on
  fields: a dune landform and the desert entry can read the same ranges.
- *One curve per landform* can't say what Minecraft says with nesting. Let a landform's mask use
  several fields before adding nesting.
- *Height only* can't make overhangs. Minecraft gets them from 3D noise weighed by `factor`;
  an atlas cliff from a curve is a steep heightfield.

**Where atlas can do better**

- One entry per biome with ground, trees and colours is what Minecraft's three files lack. Keep
  "ground" able to hold a short first-match list (by depth, slope, height), with the shared
  rules (snow line, deep stone) outside the biomes.
- Live preview: Minecraft needs a world reopen.
- *Any* field as a biome axis is freer than Minecraft's six fixed names. All of it stays a pure
  function of position. Bounds on curves and ranges must stay what the generator's proofs hold
  for (`generator/params.rs`).

## Not found

- **Mojang's own text on why biomes stopped setting height.** `minecraft.net` timed out,
  `feedback.minecraft.net` answered 403, and no transcript of Kniberg's talks turned up. His
  [talk](https://www.youtube.com/watch?v=ob3VwY4JyzE) was not watched.
- How vanilla's code breaks a tie between two biomes (deepslate is a reimplementation).
- Whether biome borders are jittered below the 4x4x4 cells.
- Any statement by pack makers that splines or surface rules are slow to *author*; no vanilla
  timing of biome count or tree depth. Wythers' pages say nothing on performance.
