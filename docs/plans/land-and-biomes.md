---
status: proposed
updated: 2026-12-31
---

# Plan: land and biomes that act together

The user, 2026-12-28, wants Minecraft's way ("choosing biomes based on terrain features or making the 2 act together") and quick
testing of new shapes. Wanted: huge mountains that are fun to climb (BOTW), huge snowy mountain country (RDR2), volcanic land, islands
where mainland meets sea, swamps, huge grass fields with mountains behind, hills, cliffs with a valley inside, beaches with
coconut palms, deadly areas with special features, huge underground biomes such as a mushroom cave (Terraria).

**Volcanic land is a hot, dry, very uncommon region, as in BOTW** (the user, 2026-12-31): no lava, no eruptions.

**Water is not planned here**, at the user's word: keep it in mind only ("Room for water", below).

Research: [Minecraft](../research/terrain-authoring-minecraft.md), [other engines](../research/terrain-authoring-engines.md),
[tools](../research/terrain-authoring-tools.md).

## Now

- Not agreed. Nothing is built.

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

**Volcanic land** needs no system of its own: a landform and a biome on the same narrow ranges, such as `heat: [0.8, 1]`,
`moisture: [0, 0.25]`, `rugged: [0.5, 1]`. If the fields don't follow each other that is about 2.5 % of the world; the lab shows the
true share, and the ranges are narrowed until it is rare enough. Bare, dark, rough rock, steep slopes, dead trees, no grass.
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
| volcanic land | `heat` high, `moisture` low, `rugged` high: rare because all three must meet |
| mushroom caves | underground biomes |
| islands, beaches, swamps | the land only, until there is water |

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

- Is it fine that today's land goes in step 3? Recommended: yes; the old one stays in git.
