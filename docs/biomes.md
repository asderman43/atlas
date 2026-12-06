# Biomes

Built 2026-12-06, under the user's goal "more fun, biomes, more Minecraft".

## Climate

`WorldGen::climate(p)` returns `Climate { heat, moist }` in 0..1. Each value is
slow fbm (heat over 5.2 km, moisture over 3.9 km) on the same domain warp
as `raw_shape`. Within 600 units of the start both values are a neutral
0.5, blending out by 1500 (the `near` blend). That keeps the start, and the
tests built on it, as they were. `Climate::biome()` turns the climate into
smooth weights:

| biome   | weight                                  | ground, trees, grass |
|---------|-----------------------------------------|----------------------|
| desert  | hot (heat 0.56→0.66) × dry (moist 0.49→0.39) | sand top, dunes (crests 42 apart, 3–9 tall) above the shore, lone cacti, snow line +300 |
| savanna | heat 0.60→0.68, less desert             | straw grass, tall dry tufts, acacias, few flowers, snow line +300 |
| tundra  | heat 0.36→0.27                          | snow line dropped toward the sea (patchy), sparse conifers and snags, blue-grey grass |
| lush    | moist 0.6→0.7, temperate only           | dense broadleaf forest, deep green grass |
| plains  | moist 0.42→0.33, temperate only         | open light-green grass, many flowers, lone trees |

Shares of land (from `examples/world_map.rs`, which colours the map by
biome and prints the nearest point of each): desert 8 %, savanna 11 %,
tundra 8 %, lush 11 %, plains 14 %. The rest is the old temperate
mixed forest.

## Where it shows

- **Generator** (`generator.rs`): `Shape.biome`, dunes in `raw_shape`, the
  snow line in `columns`, and `Material::Sand` as the top in deserts. It is
  still a pure function of position.
- **Foliage** (`foliage.rs`): density and kinds by biome (`Kind::Cactus`,
  `Kind::Acacia`). `Tree.dry` and `Tuft.dry` fade canopies and tufts toward
  straw in `trees.rs`. Impostor atlases bake every kind (7).
- **Grass colour** (`render/climate.rs`, `terrain.wgsl`): the terrain shader
  can't call the generator, so a 512² RGBA8 climate map at 16 units a texel
  (8 km) is baked on the async pool around the camera, and baked again
  once the camera is 1500 from its centre. `TerrainExtension::climate`
  (binding 103/104) and `params.yzw` (origin, 1/extent) place it. The shader
  works out the same weights and pulls grassy texels toward each biome's
  colour at the grass's own brightness. Each bake gets a new image handle,
  set on the material: Bevy's bind group keeps the old texture when an image
  asset is changed in place.

## Badlands

Hot, dry rock (`desert + ½ savanna`, times the stone share of the blend) is
drawn in terracotta bands by height in `terrain.wgsl`: 2.7 units each,
waving with two noises across the land. Each band's colour (five
terracottas) is a hash of its index, with the stone's own brightness kept
as shading. It is only a shader effect: the samples are still stone.
`world_map` prints the nearest badlands.
