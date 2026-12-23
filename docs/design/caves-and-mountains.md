---
status: built
updated: 2026-12-14
now: docs/memory/generator.md
---

# Caves and mountains

Agreed 2026-12-04. Phase 1 (deeper world, cave kinds, entrances,
ravines, dry caves, save bump) is built; phases 2–4 are next. You asked for caves and mountains as
close to Minecraft's 1.18 update as possible. This note takes its
**techniques**: noise cave kinds, a deeper world, a deep rock layer,
formations, darkness, taller mountains with snow. It does not copy the
look, names or assets: textures stay our own procedural pixel art, and the
art direction stays (near: Ocarina of Time 3D; far: Breath of the Wild).

Today:
- **Caves:** one kind (tunnels where two 3D noises are both near zero),
  3–42 units under the surface, and only at LOD steps 1–2, so caves vanish
  past the level-0/1 ring.
- **Height:** the world's floor is y = 4, and peaks reach about 420.
- **Materials:** four (grass, dirt, sand, stone). Their blend weights fill
  the vertex colour's four channels.

## 1. A deeper world

- The bottom of the generated world goes from y = 4 to **y = −124**
  (`GROUND_FLOOR`). That is about 140 units of rock under the lowest
  ground, and 160–550 under the rest. The LOD root row
  under y = 2 (built this week) already reaches down to −3838.
- `below_ground` and the bounds cache's "known solid" rule move with it.
  Nodes under the surface are no longer known solid without generating
  them, because caves can be anywhere. That costs build time, not draw
  time: the cave walk hides them from the surface.
- The window still follows the camera down in height bands of 120, so
  editing works in caves as it does on the surface.
- Save `VERSION` is bumped: old saves lie over a different generator.

## 2. Three cave kinds, all pure functions of position

Each kind is a distance-like field. Its minimum with the ground's distance
carves it, written as ramps like everything else
(`density_from_distance`).

- **Caverns.** Large blobs where a low-frequency 3D noise is above a
  threshold, 20–60 units across. Their floors are flattened by a height
  bias, so they can be walked. Pillars are left where a second noise is
  high. Deep down mostly (the threshold eases with depth); none within 12
  of the surface.
- **Tunnels.** Today's two-noise kind, extended down the whole depth. The
  radius varies along the tunnel (3–7 units), and the tunnels link the
  caverns.
- **Crawlways.** The same two-noise kind at a higher frequency and a
  radius of 1–2: the narrow passages.
- **Entrances.** Tunnels may break the surface where a slow 2D mask allows
  it, about one entrance per few hundred metres. Everywhere else they stop
  3 units under the ground, as now.
- **Ravines.** A narrow canyon along a ridged 2D noise line, 5–15 wide and
  30–80 deep, its walls carved down through the caves it meets.
- **Low ground.** Shallow caves fade out over ground less than 4–10 units
  above `BASE_LEVEL`, entrances less than 10–16, and ravines keep to land.
- **At distance.** Caverns and ravines show at LOD steps up to 4: they are
  big enough to see from afar. Tunnels and crawlways show at steps 1–2, as
  now.
  - As built: every cave kind (ravines, caverns, tunnels, crawlways,
    formations, the start's shallow caves) is carved at every step since
    2026-12-14; a coarse lattice samples them, so features thinner than its
    step alias. Until then caverns, tunnels and crawlways were step 1 only
    and the shallow caves steps 1–2, which the user rejected: hiding caves
    is the culling's job, and the gate broke digging into caves and large
    underground spaces seen from afar.
- **Round the start.** The `near` blend keeps the start valley's caves as
  they are, so its tests don't move.

## 3. Darkness and light

Without this, a cave is lit like noon (ambient 900 plus a hemisphere
fill), which is the biggest thing missing for a Minecraft-like cave.

- **Sky light per vertex**, baked with the mesh:
  - From the node's buffer, a column pass finds each column's highest
    solid cell. Light then spreads sideways and down a few cells (like
    Minecraft's sky light, falling off by one per cell) through open
    cells, so an entrance glows and fades inward.
  - The value goes into a vertex attribute. `terrain.wgsl` scales the sun,
    ambient and hemisphere fill by it.
  - Far nodes (coarse levels) read it the same way.
- **A light on the character:** a warm point light at the shoulder (a
  lantern), with shadows, on whenever the sky light at the head is low.
  Torches you place (a key at the cursor, saved with the edits) are the
  same light, left behind. They are capped at a few dozen near the camera.
  (The character was removed on 2026-12-07; the lantern is at the camera,
  see "As built".)
- Fog in caves turns dark and short instead of sky blue.

### As built (phase 2)

- **Sky light** (`world/light.rs`): a breadth-first pass over each node's
  buffer, after meshing, in `terrain/stream.rs` `build_mesh`. Open samples under
  open sky get `FULL` = 15; light falls by 1 per sample through open
  samples. A node with ground above it (`BoundsCache::lowest_ground`) starts
  dark. Each vertex takes the trilinear mix of its cell's open corners
  (`light_at`), packed into the terrain normal's w (±1..127, the sign is
  still "flat").
  - It is computed outside the mesher, so the `Surface` is unchanged.
  - `terrain.wgsl` curves it as `0.8^(15·(1−l))` into
    `diffuse_occlusion` (ambient) and the hemisphere fill. The sun is left
    alone, because its shadows already darken caves.
  - Light doesn't cross node edges, so a cave mouth within 15 samples of
    one lights only its own side. That seam hasn't shown in practice.
- **The lantern** (`render/light/cave.rs`): a warm point light (no shadows,
  32 units of range, `LANTERN`) held 0.4 above the camera.
  - It scales with how enclosed that point is (`enclosure`): the share of
    a 5×5 grid round it, 3 units apart, that is under rock: a solid sample
    in the window's terrain column above the point (outside the window,
    more than 4 under the generated ground). A tunnel gets the full light; a small arch or overhang
    barely any.
  - It eases in and out over about a second.
  - **Torches** (`render/light/torches.rs`): Q at the cursor leaves one (a
    stick and a glowing flame, its foot a quarter unit out of the ground
    toward the camera) or takes back the one within 1.5 units. Each has
    the lantern's colour, 22 units of reach and a slight flicker of its
    own. Only the 24 nearest the camera within 160 units are lit; the rest
    show their flame. Digging takes the torches in the brush box. Saved in
    the save file (v12).
- **Cave fog:** with the same enclosure at the eye, the camera's distance
  fog blends toward near black and 6–90 units (distances in log space).
  Daylight screenshots are unchanged.

## 4. More materials: deep stone, snow, gravel, moss, dripstone

The vertex colour holds four weights, one per material. Going to **8** adds
a second four-channel attribute. Everything that writes or reads weights
changes together:
- the mesher;
- skirts;
- the texture array (8 × 4 variants);
- `terrain.wgsl`'s height blend.

- **Deep stone.** A darker, denser rock below y ≈ 0. It blends into stone
  over 8 units with a dithered boundary, so there is no flat line.
- **Snow.** On mountain slopes under 35° above the snow line (section 5).
- **Gravel.** Cave floors and ravine bottoms.
- **Moss.** Patches on cavern floors and walls where a slow noise allows,
  for a few green caverns.
- **Dripstone.** The formations' material (below).
- **Formations.** In caverns and big tunnels:
  - stalactites hang from ceilings and stalagmites rise from floors (cones
    and columns where one meets the other);
  - each is placed by a hash of an 8-unit cell (still pure: a cell holds at
    most one), with its height from the hash;
  - they are part of the density, so the mesher sees them (and editing
    can dig them).

### As built (phase 3)

- **Eight channels.** `Material` gains DeepStone (5, flat-shaded like stone),
  Snow (6), Gravel (7) and Moss (8); `CHANNELS` = 8, `Weights` =
  `[f32; 8]`.
  - The mesher writes eight weights (today `flying_edges.rs`: one-hot, the
    solid end's material).
  - Packed vertices are 24 bytes: a second `Unorm8x4` attribute. In the
    fragment it rides in `world_tangent` (Bevy reads tangents only for
    normal maps).
  - `terrain.wgsl` height-blends all eight in a loop. Deep stone shares
    stone's two-scale slab sampling; snow on slopes gives way to the rock
    under it, as grass gives way to dirt.
- **Dripstone isn't a material:** four plus five would be nine.
  Formations are rock, so stone or deep stone.
- **Generator.**
  - Snow tops gentle columns over 300 ± 30.
  - Stone turns to deep stone under y −10, dithered per sample over ±8.
  - A cave-wall sample (carved, solid, within two steps of the wall, well
    under the surface layers) is gravel on a floor (open above), or moss
    where a slow 3D noise allows. Moss also grows on walls (not
    ceilings).
  - `fill` computes a column's distances first and then reads the
    neighbours. A neighbour past a block's end is computed alone, so blocks
    still agree. Re-carving the neighbours instead cost 30% more per node;
    this costs about 9%.
  - Most rock is far from every cave, yet its samples paid each cave's
    noise to prove it. Up a column, a noise moves at most
    `PERLIN3_SLOPE` (3.85) per noise unit, so the last value worked out
    proves the cheap reject of the samples near it (`Last`): caverns,
    the tunnels' first noise, the start's tunnels, moss. Exact: a sample
    skips only a reject the full code would make. It saves about a
    tenth: the crawlways are dense (about 40% of deep rock lies within
    their reach), so both their noises are mostly needed anyway.
- **Formations.** Per 8-unit cell (80% of cells): a cached scan of the
  cavern field up the cell's jittered centre column finds open runs 6+
  tall. Each run gets a stalagmite, a stalactite, or (in low caverns) both
  meeting as a column, 20–45% of the run long.
  - They only ever add rock, so a scan that disagrees with the full carve
    at worst buries one.
  - Formation rock keeps the layer material (no gravel cap).
  - Level 0 only, as the caverns are.
- **The window goes deeper.** Band −1 (−120..0) holds `DEEP_FLOOR`, so the
  window, and with it editing, follows the camera's focus into the deep
  caves. (When this was built the window also carried the character's
  colliders; the character was removed on 2026-12-07.)

## 5. Mountains

- **Taller and jagged.** The ridged range field gets a peaks term (a sharp
  ridged noise, multiplied in where the range is high), so the great
  ranges reach 550–650 with knife-edge crests and steep faces. The
  existing terraces and cliffs stay for the lower massifs. `WORLD_TOP` goes
  from 480 to 720. The tallest peaks stand well clear of the fog at 3.2 km.
- **Mountain kinds by region:**
  - **frozen peaks** (snow on everything not too steep, ice-blue rock tint);
  - **stony peaks** (bare rock and gravel, no snow);
  - **snowy slopes** (smooth, snow-covered shoulders);
  - **meadows** (high grassy plateaus at 150–250 between ranges);
  - picked by the slow fields already in `WorldGen::shape` (continent,
    `wild`, range).
- **Snow line.** It is around 300, raised on sunward slopes and lowered in
  frozen regions, with a noise edge. Above it, snow covers what isn't
  steep.
- The start valley's surroundings keep their shape through the `near`
  blend.

### As built (phase 4)

All of it fades in from 1200 to 2400 units from the start (`far`), so the
start region, and every test built on it, is unchanged. Daylight
screenshots of the start match before and after.

- **Great peaks:** `peaks` is added to the mountains after the terraces.
  - Its mask is where a range runs high and the massif noise agrees.
  - Its shape is a broad body (a slow noise at 700 units) times
    0.55–1.0 of a ridged crest at 380, up to `PEAK_HEIGHT` 400.
  - A sharp ridged noise alone (first try) made a forest of needles.
  - Summits ease off above 600 (a tanh), so nothing reaches `WORLD_TOP`,
    now 720. The highest crest found is about 650.
- **Meadows:** plateaus at 150–250 (`MEADOW`) between the ranges, on their
  own swell plus the hills. The land ramps up to them over a few hundred
  units. They lie above the tree line: open grass.
- **Kinds of mountain:** `Shape::frozen` and `Shape::stony`, from slow
  regions.
  - The snow line (300 ± 30) is 45 higher on slopes facing the sun, 110
    lower where frozen, and gone where stony.
  - Snow holds on steeper ground in frozen regions. 120 above the line
    the generator lays it on any slope, and `terrain.wgsl` bares the steep
    faces by the mesh normal; above 380 it clings to steeper faces
    (n.y down to about 0.16). The generator's per-sample slope alone
    speckled rugged peaks.
  - "Snowy slopes" are the frozen regions' gentler shoulders; no separate
    kind.
  - The tint is by height, not by kind: bare rock above 340 turns pale and
    blue-grey toward 600 (the shader doesn't know `frozen`).
- **Test:** `great_peaks_rise_high_but_under_the_world_top` samples
  40 km × 40 km and searches the highest crest finely.
  - `caves_open_at_entrances_and_ravines` samples more densely now: the
    meadows lifted some ground away from the tunnels, and the old sample
    count was marginal.

## Ores (as built)

Shader only (`terrain.wgsl`, after the badlands bands): rock (stone and deep
stone shares over 0.1) is split into 2-unit cells hashed with `ihash`; a cell
under a kind's share and depth is an ore cluster, drawn as specks on a
0.33-unit lattice: coal (10% of cells, below y 160), iron (4%, below 60, rust),
gold (1.2%, below 0), diamond (0.6%, below −50, cyan). Nothing is mined or
counted: they are there to read rock faces and cave walls by, as in Minecraft.
The samples carry no ore material, so digging shows the same pattern on the new
face (it is a function of world position).

## Order and cost

1. **Deeper world + cave kinds + entrances + ravines.** This is the
   generator and its tests: a cave reaches the surface somewhere, start
   parity holds, the ground floor holds. Plus the
   save bump.
2. **Darkness:** sky light baked per vertex, the lantern, cave fog.
3. **8 materials:** deep stone, snow, gravel, moss, dripstone; the
   formations.
4. **Mountains:** peaks, kinds, the snow line, `WORLD_TOP`.

Each step is playable on its own, so you can look and change course in
between.

**Cost:**
- Underground nodes near the camera now need generating: a level-0 node
  with volume caves is about 10–15 ms on the pool. The startup build grows
  from 0.37 s, likely to under a second.
- Drawing cost barely changes, because the cave walk hides caves from the
  surface and the surface from caves.
- Sky light adds about 1–2 ms per node build.

## Not in this

Lava; ores and mining drops; mobs; biomes' plants and trees.
