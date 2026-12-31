---
status: current
updated: 2026-12-28
---

# Biomes and landforms as data: what other engines do, and what atlas should take

## Question

How do terrain engines other than Minecraft let people define biomes and landforms as data, how do they blend them where they meet, and what should atlas's `generation.yaml` do about overlaps and gaps?

## Answer

The draft holds up: named fields, landforms as noise plus a curve, biomes as ranges, analytic weights. No neighbour sampling is needed while every weight is a function of field values at the column. Change one thing: take shares as `w = min(m, rest)`, not `m * rest`, and give what is left to a default entry named in the file. Do not normalise by the sum of memberships alone. Share noises between landforms and blend their curves, so transitions do not flatten.

## The rule for overlaps and gaps

```
m(entry) = product over its ranges of
           smoothstep(lo - fade/2, lo + fade/2, v) * (1 - smoothstep(hi - fade/2, hi + fade/2, v))
rest = 1
for entry in list order:  w = min(m, rest);  rest -= w
default entry gets rest
```

Derived here. Run over one border of two touching ranges: at most 0 is left for the default with `min`, 0.25 with
`m * rest` (*measured here*, a few lines of Python). Not run in the generator.

- **Overlap:** the earlier entry wins, so a small biome inside a broad one is written first.
- **Gap:** the default takes it. It has no ranges and must exist, so every column sums to 1.
- **Ranges that touch** (`heat <= 0.6` and `heat >= 0.6`, same fade): the two memberships sum to 1, and `min` returns them unchanged. A clean crossfade.
- **Why not `m * rest`** (the other reading of "first takes its share first"): with touching ranges and `s` the first one's membership, the second gets `(1-s)^2` and the default gets `s(1-s)`, **25% at the middle**. Every touching border would carry a band of default ground, or a trench or ridge if it is a landform. This is the thin sliver to avoid, and touching ranges are what people will write.
- **Why not `m / sum(m)`:** a gap is 0/0, and just outside a gap a membership of 0.001 becomes weight 1, which is a wall.
- **Cost of `min`:** the weight has a kink where `m` crosses `rest`, so a faint crease is possible where two partial fades overlap.
- **Today's world:** with the default values, desert, savanna, tundra, lush, plains in that order, default = temperate, gives today's `shape.rs` formulas exactly with `m * rest`. `min` differs only where the desert and savanna fades overlap (heat 0.60-0.66, moisture 0.39-0.49). If today's world must not move a sample, that one band is the price to decide on. Last bits may differ either way; check by digest.
- **Third option, order-free:** `w = m / max(1, sum(m))`, default = `1 - sum(w)`. Also clean on touching ranges, but a biome nested in another only ever gets half.

Order hides things: a later entry fully covered by earlier ones never appears. The lab should show each entry's share of the area, the default's too.

The others' rules:

| Engine | Overlap | Gap |
|---|---|---|
| Luanti | none possible: nearest point | none in climate space; outside all y/xz limits, `BIOME_NONE` |
| Vintage Story landforms | weighted random pick per map cell | all weights 0 gives the first variant |
| Terra | none possible: stages replace biomes by weighted lists | none by construction |
| Veloren `get_biome` | first match in code wins | last case is Grassland |

## What the engines do

### Luanti (C++)

1. **Landforms:** not data. Each mapgen combines its noises in C++; a new shape needs code. v7 returns the "alt" height where it is higher, else lerps by a selector noise ([v7][lv7]). Valleys shapes valley walls with `1 - exp(-t*t)` of the distance from a river noise ([valleys][lval]). Carpathian sums hills, ridges and stepped mountains, all scaled by a "hilliness" noise; its steps are a 0.5-wide quantise with a ramp over the first half ([carpathian][lcar]).
2. **Biomes:** data, registered from Lua. Each has a `heat_point` and `humidity_point`, "biome points on a voronoi diagram", a `weight`, and y or xyz limits ([API][lapi]). The nearest point wins, distance² divided by weight ([source][lbio]).
3. **Height blending:** none needed. The terrain code above does not take its height from the biome. Borders are dithered: small "blend" noises are added to heat and humidity before the lookup, and `vertical_blend` picks the upper biome by a seeded random roll ([source][lbio]).
4. **Properties:** surface and filler nodes and their depths belong to the biome ([API][lapi]).

Teaches: keeping height out of biomes removes the whole blending problem. Nearest point has no gaps, but moving one point moves its neighbours' borders.

### Vintage Story (C#, the closest to the draft)

1. **Landforms:** data, `landforms.json`. Each has `terrainOctaves` (ten amplitudes), `terrainOctaveThresholds` (subtracted from the octaves), and `terrainYKeyPositions`/`terrainYKeyThresholds`, a curve over height ([wiki][vswiki]). The wiki says the thresholds are how much is solid, "0 = always solid, 1 = always air". A new landform needs no code.
2. **Choice:** per cell of a landform map, a weighted random pick seeded by the cell. With `useClimateMap`, a variant outside its temperature and rain ranges gets weight 0. Mutations then replace the parent by chance ([NoiseLandform.cs][vsland]).
3. **Blending:** the map of indices is box-blurred into weights, then bilinearly interpolated ([weighted map][vsmap]). Radius 3 cells of 16 blocks ([config][vscfg]), so a 7 x 7, 112-block window (*estimated* from those values). Each column's threshold at each height is the weighted sum of the landforms' curves. Octave amplitudes are blended at the four chunk corners and bilinearly interpolated, and all landforms share one noise. Zero-weight landforms are dropped per column ([GenTerra.cs][vsterra]).
4. **Properties:** separate from landforms. Block layers come from temperature, rain, fertility and height, with climate lookup points pushed about by noise and a per-column hash as threshold ([GenBlockLayers.cs][vslay]).
5. **Performance:** no timings found. Columns run in parallel, 4 to 10 threads at most by the code's clamp (*reported*, [GenTerra.cs][vsterra]).

Teaches: **blend the recipe, not the results.** One noise, weighted amplitudes and weighted curves: nothing cancels, and noise cost does not grow with the number of landforms. The border width is fixed by the blur, which analytic weights do not give.

### Terra (Java, config packs on Minecraft)

1. **Landforms:** part of the biome. A noise expression in YAML, solid where positive; `-y + 64` is flat ground ([terrain][terrain]). No code.
2. **Choice:** a pipeline. A starting layout, then stages that replace a biome or tag with a weighted list, picked by a noise. `resolution` sets the biome pixel, `blend.amplitude` warps its edges ([pipeline][tpipe]).
3. **Blending:** each sample point averages the densities of neighbouring columns' biome formulas, **evaluated at the point itself**, weighted by each biome's `blend.weight` ([ChunkInterpolator][tchunk]). `blend.distance` default 3 and `blend.step` default 4 ([BIOME][tbiome]) make 7 x 7 = 49 lookups (*estimated*). Sample points are 4 blocks apart, with trilinear interpolation between. A separate 2D elevation pass skips the average where all neighbours are the same biome ([ElevationInterpolator][telev]).
4. **Properties:** `palette`, `slant` and `color` are keys of the biome file ([BIOME][tbiome]); the docs give no blending for them.
5. **Performance:** none found.

Teaches: what discrete biome choice costs. It needs neighbours, and then a coarse lattice to afford them, which atlas cannot add without changing the world (`chunk-generation.md`, option G).

### Veloren (Rust)

1. **Landforms:** code. A simulated world map holds altitude, temperature, humidity, tree density and cliff height per chunk; the column code adds cliffs and warps in Rust ([column.rs][vcol]).
2. **Biomes:** a name only, the first matching `if` on temperature, humidity, altitude and more ([sim][vsim]).
3. **Blending:** no biome weights in what I read. The simulation's values are interpolated cubically over 4 x 4 chunks, altitude with a spline that does not overshoot ([sim][vsim], [column.rs][vcol]).
4. **Properties:** ground colour is lerps over temperature, grass colour over a noise and humidity, tree density is interpolated ([column.rs][vcol]).

Teaches: properties that are continuous functions of fields have no borders to fix. It is not a data-driven design, and its map is precomputed.

### Hytale

The developers' post says each biome controls its own terrain shape, biomes are tiles like jigsaw pieces in a zone, "the terrain shape transitions from one to the other", and a biome can change its terrain towards its edge ([post][hyt]). It gives no algorithm, radius or timing. Nothing to copy, except the idea of a per-biome edge shape.

### Godot Voxel Tools

Density is a node graph ([generators][gdgen]). No biome concept found; biomes are whatever the graph does, so blending is the author's. What matters for atlas is how it keeps a data-driven graph fast: XZ-only branches run once, range analysis classes whole blocks as air or matter, and unimportant nodes are skipped ([VoxelGeneratorGraph][gdgraph]). Atlas has the first two by hand (`ColumnCache`, `Bounds`); data must not lose them. The docs say graphs run at about C++ speed (*reported*, no numbers).

## General writing on blending

NoisePosti.ng compares ways to get weights when biomes are a discrete map ([article][npost]):

| Method | ns per coordinate (*reported*; 32², grid 8, radius 24, hardware not named) | Artefacts |
|---|---|---|
| Full-resolution kernel | 5502 | none, the reference |
| Scattered points, normalised sparse convolution | 236 | noisy borders, no grid direction |
| Convolved grid | 113 | borders pulled to grid angles |
| Lerped grid | 21 | creases and grid patterns |

The kernel is `max(0, r² - d²)²`, normalised by the sum. At 236 ns, atlas's 66 x 66 columns would cost about 1 ms a block for weights alone (*estimated*, other machine), against 3-5 ms for the columns today (*estimated* in `chunk-generation.md`). So it is affordable if atlas ever wants biomes as a discrete map (Voronoi cells, hand-painted). Ranges over fields do not need it.

## What fits atlas

**Supported by others**

- Landform = noise + curve in data: Vintage Story does this with a curve over height. A 2D curve to height is simpler and keeps `fill` and `Bounds` as they are, since they know the land only by column heights (`docs/memory/generator.md`). It gives no overhangs, which Vintage Story and Terra can.
- Landforms with their own "where", apart from biomes: Vintage Story and Luanti separate them; Terra and Hytale tie them.
- Weights from fields, no neighbours: follows from Veloren's and Luanti's continuous lookups. None of the engines read uses exactly smoothstep ranges with priority, so that part has no outside proof.

**Contradicted or missing**

- **One exclusive list is not enough.** Autumn overlays other biomes (`shape.rs`: it multiplies only by `1 - tundra`). Allow entries that only tint and do not take a share.
- **Blending heights flattens.** `h = sum(w * h_i)` of independent noises of equal amplitude keeps 0.71 of the roughness at 50/50 and 0.58 where three meet (*estimated*, variance arithmetic). Read each noise field once, let landforms name fields, and sum `w_i * curve_i(n)`. Landforms on the same field then blend without loss, and only different fields average.
- **Walls.** A border is `fade / |slope of the field|` wide, so it varies, and is narrowest where the field runs fastest. Vintage Story's is fixed. For landforms use wide fades and slow fields, and have the lab report the steepest slope on a border. Steps meant as cliffs belong in a curve.
- **Ground is discrete.** Don't blend it. Keep today's noisy threshold (`b.desert + 0.2 * patch > 0.5`), made general: lay the weights end to end on 0..1 and let a patch noise pick the point. Every level then samples the same function. A per-block hash, as Vintage Story uses, would speckle and likely alias at coarse steps (not tested). The noise's values are not evenly spread, so areas will not match weights exactly.
- **Trees and colours.** Density is `sum(w * density)`; each tree draws its kind by weight from its position hash; colour is `sum(w * colour)`, written into the climate map that `render/terrain/climate.rs` bakes, since the shader can't call the generator.
- **Numbers** such as the snow line offset blend as `sum(w * value)`. Today's snow line uses its own smoothstep on tundra, so a plain sum moves it.

**Cost and code**

- Weights are a few multiplies per entry. Noise is the cost: skip a field where no entry with weight reads it (`where_over_0`, per 8 lanes), and cap the entries as `MOST_LAYERS` (16) does.
- No closures on lanes, as `generator/layers.rs` does it.
- The new tables must be in `gen.fingerprint()`, or cached columns and far chunks go stale.

**Effort and risk of the options**

| Option | Cost | Risk |
|---|---|---|
| Ranges and `min` priority (recommended) | small, a loop like `layered` | faint creases; wall width varies |
| Climate points, nearest wins (Luanti) | small | soft weights need a distance rule of their own; heights would step without one |
| Discrete map and scattered blend (Vintage Story, NoisePosti) | about 1 ms a block plus the map (*estimated*) | a new world; more code |
| Neighbour-formula averaging (Terra) | up to 49 lookups a sample point (*estimated*) | too dear without a lattice |

## Not found or not done

- No published generation timings for biome blending from any of the engines.
- Nothing from Hytale's developers on the blend algorithm.
- Vintage Story's `MapLayerLandforms` (cell size and border wobble) was not read.
- No GDC talk opened on noise-plus-curve terrain that added to this.
- Terasology, Cuberite and Voxel Plugin were not looked at.
- Pages were read through a fetch tool that condenses long files: Veloren's `sim/mod.rs`, Vintage Story's `GenTerra.cs` and Terra's two interpolators were not read line by line.
- The weight rules above are not run or tested in atlas.

## Sources

The links in the text; all opened 2026-12-28. Engine source was read on each default branch, so it may move. Beside these, atlas's `docs/research/chunk-generation.md`, `docs/memory/generator.md` and `crates/world/src/generator/`.

[lv7]: https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapgen/mapgen_v7.cpp
[lval]: https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapgen/mapgen_valleys.cpp
[lcar]: https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapgen/mapgen_carpathian.cpp
[lbio]: https://raw.githubusercontent.com/luanti-org/luanti/master/src/mapgen/mg_biome.cpp
[lapi]: https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md
[vswiki]: https://wiki.vintagestory.at/index.php/Modding:WorldGen_Configuration
[vsland]: https://raw.githubusercontent.com/anegostudios/vsessentialsmod/master/Systems/WorldGen/Standard/ChunkGen/0.GenMaps/NoiseLandform.cs
[vsmap]: https://raw.githubusercontent.com/anegostudios/vsessentialsmod/master/Systems/WorldGen/Standard/Datastructures/LerpedWeightedIndex2DMap.cs
[vscfg]: https://raw.githubusercontent.com/anegostudios/vsessentialsmod/master/Systems/WorldGen/Standard/TerraGenConfig.cs
[vsterra]: https://raw.githubusercontent.com/anegostudios/vsessentialsmod/master/Systems/WorldGen/Standard/ChunkGen/1.GenTerra/GenTerra.cs
[vslay]: https://raw.githubusercontent.com/anegostudios/vsessentialsmod/master/Systems/WorldGen/Standard/ChunkGen/4.GenBlockLayers/GenBlockLayers.cs
[terrain]: https://terra.polydev.org/config/development/pack-from-scratch/terrain.html
[tpipe]: https://terra.polydev.org/config/development/pack-from-scratch/pipeline.html
[tbiome]: https://terra.polydev.org/config/documentation/configs/BIOME.html
[tchunk]: https://raw.githubusercontent.com/PolyhedralDev/Terra/master/common/addons/chunk-generator-noise-3d/src/main/java/com/dfsek/terra/addons/chunkgenerator/generation/math/interpolation/ChunkInterpolator.java
[telev]: https://raw.githubusercontent.com/PolyhedralDev/Terra/master/common/addons/chunk-generator-noise-3d/src/main/java/com/dfsek/terra/addons/chunkgenerator/generation/math/interpolation/ElevationInterpolator.java
[vcol]: https://docs.veloren.net/src/veloren_world/column.rs.html
[vsim]: https://docs.veloren.net/src/veloren_world/sim/mod.rs.html
[hyt]: https://hytale.com/news/2026/1/the-future-of-world-generation
[gdgen]: https://voxel-tools.readthedocs.io/en/latest/generators/
[gdgraph]: https://voxel-tools.readthedocs.io/en/latest/api/VoxelGeneratorGraph/
[npost]: https://noiseposti.ng/posts/2021-03-13-Fast-Biome-Blending-Without-Squareness.html
