---
status: agreed
updated: 2026-12-31
branch: feature/land-and-biomes
---

# Plan: land and biomes that act together

The user, 2026-12-28, wants Minecraft's way ("choosing biomes based on terrain features or making the 2 act together") and quick
testing of new shapes. Wanted: huge mountains that are fun to climb (BOTW), huge snowy mountain country (RDR2), volcanic land, islands
where mainland meets sea, swamps, huge grass fields with mountains behind, hills, cliffs with a valley inside, beaches with
coconut palms, deadly areas with special features, huge underground biomes such as a mushroom cave (Terraria).

**Volcanic land is a hot, dry, very uncommon region, as in BOTW** (the user, 2026-12-31). Smoke and lava are
not built, only planned for ("Smoke and lava, later").

**Water is not planned here**, at the user's word: keep it in mind only ("Room for water", below).

Research: [Minecraft](../research/terrain-authoring-minecraft.md), [other engines](../research/terrain-authoring-engines.md),
[tools](../research/terrain-authoring-tools.md).

## Now

- Agreed by the user, 2026-12-31 ("start with step 1"). The branch stands on `feature/yaml-world`, which is not in `dev` yet.
- Step 1 is built and tested ("Tasks", at the end), `dev` of 2026-12-31 merged in. Open: the user trying it. Step 2, the 3D patch, is next and has no tasks yet.
- A layer with curve, wobble and rock makes a level-0 chunk 8 % slower to build, coarse ones 9 to 15 %; a plain one 1 %. Measured 2026-12-31.

## What there is

- Height is one function (`generator/shape.rs`): its terms can be left out, not added to. `layers` adds noises of four fixed
  shapes, bound to a biome or to mountains, all smooth: none raises `Shape.rock`, so their cliffs lack the 3D roughness.
- Six biomes are code in about seven places, chosen by heat and moisture alone.
- The lab (`crates/lab`) shows map, cut, climate and which biomes meet. It has no curves and no 3D.

## The design

**1. Fields.** Slow noises with a name, each 0 to 1, that land and biomes both read. `inland` (sea floor to deep inland), `rugged`
(flat to mountains), `heat`, `moisture`, `strange` (rare and dangerous); more can be added. Each is spread evenly, so that a range
of 0.2 is about a fifth of the world: as they are, noises crowd round the middle, and a range says nothing of an area.

**2. Landforms.** A noise, a curve from it to height, and where:

```yaml
landforms:
  ledges: { noise: hills, size: 420, height: 260, curve: [[-1, 0], [-0.1, 0.1], [0, 0.35], [0.3, 0.4], [0.35, 0.8], [1, 1]],
            where: { rugged: [0.7, 1] }, wobble: 0.4, rock: 1 }
```

- The curve is monotone between its points and never passes them. At most 8 pieces; its numbers are worked out once.
- `wobble` pushes the input about, or cliffs are contour rings. `rock` marks steep parts as rock, which roughens them.
- `where` takes any fields, never a biome. The height under all landforms is a curve on `inland`.

**3. Biomes.** One entry each: `where` on the same fields, ground (top, steep, a tint), grass, trees with their shares, snow line.

- Shares, in the list's order: `w = min(m, rest); rest -= w`. A default biome, named in the file, takes the rest.
  (`m * rest` leaves a quarter of the default in the middle of every border.)
- An edge of a range fades, half on each side of it; an edge at 0 or 1 is open and doesn't.
- `tint_only` entries colour and take no share: autumn is one.
- Numbers and colours are mixed by share. Ground is one material, picked by share and a patch noise.

**4. Underground biomes.** A list of their own: ranges on depth and on a slow field for underground, so they lie under any
land. An entry sets the size of caverns within the proofs' limits, floor and wall materials, plants and glow.

**Volcanic land** needs no system of its own: a landform and a biome on the same narrow ranges, in "The biomes" below. Bare, dark, rough rock, steep slopes, dead trees, no grass.
It stands before the desert in the list, or the desert takes its place.

## The wishes

| Wish | By |
|---|---|
| climbing mountains | `rugged` high; a curve with ledges, steep faces and places to rest |
| snowy mountain country | the same with `heat` low, and wide valleys |
| fields with mountains behind | `rugged` low; it changes over some km, and the view is 8 to 12 km |
| hills | `rugged` in the middle |
| valley inside cliffs | a curve that drops at once, on a winding ridge noise |
| deadly areas | `strange` high: own landforms, ground, plants. What harms is for a game with a player |
| volcanic land | `heat` high, `moisture` low, `rugged` high: rare because all three must meet; smoke and lava later |
| mushroom caves | underground biomes |
| islands, beaches, swamps | the land only, until there is water |

## The biomes

In the list's order; the first that fits takes the place. No range: any. Shares and distances are from a simulation, not from our
generator: eight worlds 300 km wide, four noises that don't follow each other, 10 to 16 km in size (today's are 4 to 9 km; "huge"
needs larger ones). "Away" is the median way from any place to the nearest one.

| | Biome | `rugged` | `heat` | `moisture` | Share | Away | Looks |
|---|---|---|---|---|---|---|---|
| 1 | deadly land | | | | 2 % | 6.5 km | `strange` 0.98 to 1. Dead trees, spikes of rock, wrong colours |
| 2 | volcanic land | 0.6–1 | 0.85–1 | 0–0.2 | 1 % | 9.6 km | dark bare rock, dead trees |
| 3 | snowy mountains | 0.6–1 | 0–0.35 | | 14 % | 3.9 km | snow, wide valleys, conifers low down |
| 4 | high mountains | 0.72–1 | | | 17 % | 3.6 km | ledges to climb, grass on them, snow on top |
| 5 | cliff valleys | 0.55–0.72 | | 0–0.45 | 5 % | 3.3 km | steep walls, green or dry floor |
| 6 | snow plains | | 0–0.15 | | 9 % | 5.0 km | today's tundra |
| 7 | desert | | 0.75–1 | 0–0.35 | 5 % | 5.7 km | dunes, cacti |
| 8 | savanna | | 0.72–1 | 0–0.65 | 6 % | 4.0 km | dry grass, acacias |
| 9 | deep forest | | | 0.75–1 | 14 % | 3.6 km | closed, dark, moss |
| 10 | hills | 0.45–0.72 | | | 7 % | 2.8 km | grass, groves |
| 11 | grass fields | | | | 20 % | 2.7 km | the default: takes the rest |

Autumn is a tint on 9 to 11, no biome. Beaches, islands and swamps wait for water, and take their share from the lowest `inland`.

**How they meet.** A field runs on without jumps, so two biomes far apart on one field can't touch: what lies between must come first.

- grass fields → hills → cliff valleys or high mountains: mountains always have foothills, and stand behind the fields.
- grass fields → savanna → desert: 70 % of the desert's border is savanna.
- high mountains → snowy mountains as it gets colder. Snow never touches desert, savanna or volcanic land.
- volcanic land lies inside hot mountains: 55 % of its border is high mountains, 41 % dry cliff valleys, never fields or forest.
- deadly land follows only `strange`, so it can lie beside anything. On purpose: it is a surprise.

**Underground**, by depth and the underground's own field; the shares are of the caves, a proposal and not simulated:

| Biome | Where | Share | Looks |
|---|---|---|---|
| bare caves | the rest | 60 % | as today |
| moss caves | shallow | 20 % | moss, plants near the mouths |
| mushroom caves | deep, wide caverns | 12 % | giant mushrooms that glow |
| crystal caves | deep | 5 % | crystals for stalactites |
| ember caves | deep, under volcanic land only | 3 % of those deep | dark rock, warm glow; lava later |

## Smoke and lava, later

Not in the steps. The generator would do almost nothing for them: it says **where**, the renderer makes them move.

- **Vents.** The world is cut in cells of about 4 km; a hash of the cell gives one place in it, kept if that place is volcanic land.
  `vents_near(place, radius)` is then a function of the seed alone, as stalactites are (`generator/cones.rs`): it needs no chunk
  loaded and saves nothing. The land asks it too, and raises a cone with a crater there, the same seen from any chunk.
- **Smoke** is only drawn, never generated: a column of some tens of soft cards per vent, rising by the clock. As the vents are known
  without chunks, it shows from 10 km off, before the mountain is in detail, and leads the player there. Its cost is pixels, which is what
  the GPU is short of: few cards, fewer far away, none thick close by. To be measured.
- **Still lava**, in craters and pools: a flat, glowing mesh at a height the vent gives, its texture moving in the shader. No
  material slot, no voxels, no simulation. Digging beside it does not make it run out.
- **Lava streams:** strips laid from the crater downhill, worked out once a vent, their texture scrolling. They can't follow later digging.
- **Lava that flows** and fills holes is the same problem as water, and would be solved with it, once ([water](water.md)).
- Ready for it now: volcanic land is an entry, and landforms may later read a place's vent. Nothing else is needed in steps 1 to 5.

## Room for water

Nothing here is built for it, but: the coast is a range of `inland`, so islands, beaches and swamps are entries to add, not
code to change; and ground may go down to `LOWEST` (-60). What water is and how it is drawn stays open ([water](water.md)).

## Steps

Each ends with something to use, and is checked before the next.

1. **Quick testing, on today's layers.** `curve`, `wobble` and `rock` on a layer. In the lab: a curve to drag over the noise's
   histogram, the slope it gives, one layer alone, before and after, a cut at true scale. No curves: the same world, bit for bit.
2. **A 3D patch in the lab**, some 250 units wide, by the game's generator and mesher, turned with the mouse.
3. **Fields and landforms.** The new land: mountains, snow country, fields, hills, cliff valleys, volcanic slopes. The old terms go. **The
   default world changes here.**
4. **Biomes as entries**, with add, copy and delete in the lab, and each one's true share of the world. The deadly areas and
   the volcanic land.
5. **Underground biomes**, the mushroom cave first.

## Limits it lives with

- **Eight materials, all in use**, and a vertex blends eight (`voxel::CHANNELS`). So new ground is at first an old
  one tinted: volcanic rock from deep stone, a mushroom floor from moss. More materials are a plan of their own.
- **Caves end at -116.** Room for large caverns, not for Terraria's layers. A deeper world costs samples and disk; not here.
- **Heights end at 720**, eased from 600.
- **No overhangs from curves**; `rock` gives small ones.
- New models (giant mushrooms, dead trees) come with their biome. Palms wait for beaches.
- There is a flying camera only: "fun to climb" can be judged by slopes and ledges, not by climbing.

## Checks

- Steps 1 and 2: the digest of `chunk_speed` stays `fd4b66c0e31be682`.
- Every step: `cargo test -p atlas-world`, with curves, fields and biomes in the random worlds of `worlds_of_other_values_hold_too`; the
  quick and the plain way of filling agree; bounds hold.
- Shares add up to 1 everywhere, and no border is a wall: the lab reports the steepest slope along each.
- `chunk_speed -- time` before and after. Columns are about a sixth of a chunk's build. If a chunk takes over 10 % longer, stop
  and look.
- A picture of each wish from the ground, for the user to judge.

## Risks

- **Step 3 is the large one.** The start's valley, which many tests stand on, is part of the old land. It stays as it is at first.
- **Saved worlds** keep their edits, but the land round them changes. The far chunks on disk are made again by themselves.
- **Order hides biomes:** one covered by those before it never shows. The lab says so.

## Open

- The shares and the order of "The biomes": the user's to change.
- Is it fine that today's land goes in step 3? Recommended: yes; the old one stays in git.

## Tasks

Step 1 only; one after another, as each needs the one before. For all: `docs/guides/writing-code.md`; files under 300 lines; no digest
change (`cargo run --release --example chunk_speed -- digest` gives `fd4b66c0e31be682`).

### [x] 1. `curve`, `wobble` and `rock` on a layer (`implementer`)

In `crates/world/src/generator/{params,layers,shape}.rs` and `crates/files/src/{nested,generation}.rs`.

- **`Layer.curve`**, a type of its own in a new `generator/curve.rs`: no points (the noise as it is), or 2 to 9, each noise value and share of
  the layer's height, both -1 to 1, the first number rising by 0.01 at least. Anything else is refused with what was expected.
- Between points a monotone cubic (Fritsch–Carlson); before the first and after the last it is flat. So it never passes its points, and
  a layer never adds more than its height. Coefficients are worked out once, in `WorldGen::new` (`Rules`), not a column at a time.
- On lanes: the piece is the count of `x >= knot` over fixed tables of 8, then `Lanes::look`. No closures, `inline(always)`, and plain
  products and sums, not `near_mul_add`: one column and eight must give the same bits.
- **`Layer.wobble`**, 0 to 1: with a curve, a finer noise added to its input (as `terrace` does with its jitter), so that cliffs aren't contour
  rings. 0 asks no noise.
- **`Layer.rock`**, 0 to 1: where the layer applies, steep ground is rock: `rock * weight * step(0.9, 1.5, slope)`, the most of all layers, into the column's
  rock by `max`. It is worked out where a column's slope is known (`columns_of`, `surfaces_at`), so it costs no noise. Gentle ground stays grass.
- In a world with layers a column's rock is limited by its slope, so that roughness reaches only some units straight up: without that, tall walls
  had loose rock up to 118 units over the ground (measured). Without layers nothing is limited, and the world stays as it is.
- A layer without the three gives the bits it gives now.
- **File:** `curve: [[-1, 0], [0.2, 1]]`; `[]` or left out for none. `nested.rs` learns a list of lists (`-1, 0; 0.2, 1`); a list mixed of both stays
  an error. `Layer::VALUES` has the three, so messages and the file's comments follow; write the file anew (`writes_the_generation_file`).
- **For the lab:** `WorldGen::layer_at(&Layer, &[Vec2])` gives at each place the curve's input, the height the layer would add where it
  applies wholly, and its slope. The curve itself can be asked for its value at one input.
- **Check:** `cargo test -p atlas-world -p atlas-files`; the digest. New tests: a curve passes through its points, is monotone between them and never passes them;
  one column is eight; `worlds_of_other_values_hold_too` and `bounds_hold_with_steep_layers` get curves, wobble and rock; `rock` marks steep places only; file round trip and bad curves.

### [x] 2. The curve in the lab (`implementer`)

In `crates/lab/src`: a new `curve_view.rs`, drawn by `layers_view.rs` under each layer.

- Buttons to begin one: straight, plateau, terraces, cliff with a foot, valley. And "No curve".
- Drag a point, double click for a new one, right click to take one out; two stay at least. Input from -1 for hills, from 0 for the others.
- Behind it a histogram of the curve's input over the map's area, and the slope the layer gives at each part of it, coloured as the map's slope is.
  Both from a `Worker`; the window never waits, and `settled()` waits for them. A number: the steepest hundredth.
- `wobble` and `rock` as sliders. The help is `Layer::VALUES`'.
- **Check:** `cargo test -p atlas-lab`, with the window test making a curve and dragging a point; a picture with a cliff in it.

### [x] 3. Alone, before and after, true scale (`implementer`)

In `crates/lab/src`.

- **Alone** on a layer: the pictures are made with the other layers left out, the land's terms off and its hills flat, and the layer everywhere
  (its `where` may need the mountains just left out). In the land as it is, mountains of 260 hid a layer of 50. Never in the file, never "changed"; gone when that layer is.
- **Before:** hold B (not while typing) or a button: map and cut of the saved values, same place and zoom, marked so. Made when first
  asked for and kept, so that going to and fro is at once; made again when the view or the file changes.
- **True scale** on the cut: a unit up as long as one across, about the middle of the ground there. Only the world's own heights are sampled.
- `--alone NAME`, `--before` and `--true-scale` for `--shot`.
- **Check:** `cargo test -p atlas-lab`, with a test of each; pictures.
