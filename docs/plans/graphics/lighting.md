---
status: proposed
updated: 2026-12-26
---

# Graphics: vertex light, sun shadows, ambient occlusion

Part of the [graphics plan](../graphics.md). Reasons, other ways and
sources: [vertex-lighting](../../research/vertex-lighting.md). Today:
[graphics-baseline](../../research/graphics-baseline.md). Nothing is built yet.

## One shading model

`texel × (sun × s + ambient × a + torch × t)`, then haze. Terrain, trees, grass, cards (no
torch) and the character use it. No Bevy lights, shadow maps or PBR. The sun is fixed (`app.rs` `SUN`, 38.6
degrees, on the grid's diagonal). Colours go from 0 to 2, so 1 is "as painted". 1 unit is 0.5 m.

| term | is | from | worked out |
|---|---|---|---|
| `s` | `map × gate(sky) × max(N·L, 0)` | shadow-height map, sky light, normal | per vertex |
| `a` | `AO × gate(sky)`, with a small floor | chunk samples, sky light | baked, read per vertex |
| `t` | `Σ falloff × max(N·L, 0)` (a little wrapped), up to 8 lights, one colour | uniform list | per vertex |

`gate` is today's curve on the 15 sky levels (`terrain.wgsl` `lit`). It darkens caves and roofs.

## Sun shadows, and the mountains that are never built

A chunk that no line from the eye gets to has no mesh ([culling](../../memory/culling.md)), so
nothing drawn can cast its shadow. The shadow comes from the generator instead.

- **Shadow-height map**: `H(x, z)` is the height under which the sun is hidden. A point is lit
  if `y >= H`, with a soft step of 2 units. 8 units a cell, 1024², round the camera.
- Three values a cell, kept apart: `H` (the sweep's crest), the ground's own height (for the
  `max(y, height)` test and the sky gate) and the wide darkness (below). `Rgba16Float`, one
  channel spare, **8 MB**. Half floats step by 0.25 units from 256 to 512 and 0.5 above, under
  the 2-unit soft edge. `Rg16Unorm` would need wgpu's optional 16-bit-norm feature.
- Built in `atlas-world` (pure) from `WorldGen::shapes_at`, eight columns at a time, 0.22 to
  0.25 us a column (*measured*, [baseline](../../research/graphics-baseline.md)), cached, on
  the pool: 1152² cells of 4 samples is about 1.2 core-seconds. The sweep is one
  diagonal line: `H(i,j) = max(height(i−1,j+1), H(i−1,j+1)) − 1.127 × 8`.
- Heights reach about 900 units further sunward (summits under 720 throw at most 900).
- Depends on world position only: no neighbour chunks, no remesh, equal across seams and levels,
  the same wherever the player stands.
- Read in the vertex stage of terrain, trees, grass and cards; once a frame for the character.
- From level 3, test `max(y, height)`: coarse meshes dip under the true ground. The shader
  knows the level by the model matrix's scale.
- **Edits**: a column's new top replaces its height, from this session's bricks **and the saved
  chunks** (`EditStore::edited_boxes` says where, `overlay` gives the samples, `saved()` holds a
  loaded save's chunks), so a loaded world shades as it did when saved. The map is swept again
  and its texture written in part (a render-world write; a new `Image` each time stalls).

## Ambient occlusion

- Solid share of the samples next to the vertex on the normal's side, **radius 1**.
  A 64 buffer owns samples 2 to 62, so
  there is one sample beyond the high face, and radius 2 would open seams. Radius 1 reads what
  the normal reads already. A wider `APRON` costs every build and is left out.
- Baked into `weights2.w` (moss's byte, which the shader does not read). 24 bytes stay.
  `flying_edges`, `chunk/vertices.rs` and `caps.rs` write it.
- Faded out by level 2. Wide darkness (valleys, cliff feet) is the map's third value:
  how far the height lies under its blurred self.

## What the shader needs

The terrain's vertex output is full: 13 numbers, each more one about 0.1 ms. `s`, `a` and `t`
are **three new numbers**, about 0.3 ms. They stay apart because the character's shadow must
take away sun only. Count the 0.3 ms as spent: rebuilding the position from depth, to free
`offset`, is listed under "Tried and dropped" in
[terrain-texturing](../../research/terrain-texturing.md). Measure three added outputs early
(in experiment 2).

Flat-shaded rock: the pixel stage already has the face normal (`dpdx`), but `N·L` there needs
the flat flag and the unlit-by-normal sun share. First try the smooth normal everywhere (no
cost); if rock loses its facets, add the flag and one dot a pixel (experiment 3).

## Trees, grass, torches

- **Trees** have no normals today. The new ones carry them, leaf normals pointing out from clump
  and crown, in the 28-byte vertex the [vegetation plan](vegetation.md) owns. Cards use their
  normal atlas. Darker crown insides are painted into the model's colour.
- **Grass** takes the ground's light: the map at its root, and `N·L`, sky and AO from its record
  (layout in the [vegetation plan](vegetation.md)). Torches light it as flat ground.
- **Tree shadows on the ground**: a canopy texture round the camera (1 unit a texel, 512²), one
  soft blob a tree moved `1.25 × crown height` down-sun. Trees are known without their chunk
  (`foliage/rim.rs`). Multiplies `s`. Trees do not shade each other.
- **Torches**: as in [character](character.md). One list, nearest 8, no shadows.

## Shortcomings and mitigations

| shortcoming | mitigation |
|---|---|
| One height a column: overhangs, arches and floating builds shade wrongly; a platform darkens all the air under it | accept at first; an edit raises the map only when joined to the ground; bit sweep per chunk later if it looks wrong |
| Ravines, caves and entrances are under `height`: they read as shadowed | right for most; sky light is the gate either way; accept sun-facing ravine walls going dark 8 units down |
| Self-shadow. The sweep takes 9 units off per step, so **flat** ground cannot shade itself. On a slope facing away from the sun the margin is `11.3 × (0.80 − tan slope)`: at about 13 to 32 degrees it is small enough, against 3 units of rock noise and the soft step, to blotch | offset the test height upward by the slope toward the sun (from the normal); if not enough, the sweep skips the nearest cell (loses blockers within 11 units). Pass mark of its own in experiment 1 |
| Spires thinner than 8 units cast nothing | cell height is the highest of 4 samples |
| Stripes along the sun (each diagonal swept alone) | bilinear read; blur heights across the diagonal; 4 units a cell near |
| Far vertices are 2^L apart: soft edges that change at a level swap | fog hides most; reading the map per pixel is the other choice (experiment 2) |
| Sky light stops at chunk edges, and now gates the sun | where `y >= height` take full sky; only under ground use the chunk's |
| `open_top` looks at generated ground only: a deep dug pit goes all black, a roof built in the chunk above darkens nothing below | feed edit tops into `open_top` (`stream.rs` near line 922); ambient floor |
| Coarse sky light spreads 2^L units a step: cave mouths differ by level | gate by map and `height` above ground; accept under ground |
| AO is weak (1 unit, 0.5 m) | the map's wide channel; raise contrast in the curve |
| Seam caps and all-rock walls have their own vertices | same map in the shader; a cap takes AO full and its mark's sky |
| Welded flat corners share one vertex | AO is per position, so welding still holds; test it |
| Torch light passes through thin walls; per vertex pools look blocky far off | accept; 1 unit spacing near is enough for 16 units |
| Trees on a far mountain side shade nothing past the canopy texture | tint far ground where the forest is |
| Heights take time at start and in fast flight | nearest first; until a cell is there it is lit |
| A sun that moves later | nothing baked holds the sun; sweep the cached heights again |

## Left out

Shadow maps and proxy caster meshes; ray marching per vertex at build time; light flood across
chunks; torch shadows (but the character's, in its plan); bounce light; day and night cycle;
trees shading trees; Bevy lights (`--experiment lit` stays until this is agreed, then goes).

## Order of work

| # | task | check |
|---|---|---|
| 1 | `atlas-world`: height cache and sweep, pure | test against a brute-force march (experiment 1) |
| 2 | Map as a texture, re-centred with the camera | debug view paints lit and shadowed; no frame over 1 ms more on the main thread while flying |
| 3 | Terrain shader: `s` and `a` (AO = 1 yet), two colours, fog after | screenshots of 5 views; GPU ms (experiment 2) |
| 4 | Flat rock: smooth or face normal | experiment 3 |
| 5 | Vertex AO in mesher and caps | experiment 4; `cargo test --workspace` |
| 6 | Sky gate above ground; `open_top` from edits | pictures of a cave mouth, a dug pit, a roof |
| 7 | Edits into the map, saved ones too | experiment 6; a test: build, save, load, same shadow |
| 8a | New trees and cards read the map and the model (with the trees) | a forest behind a mountain is dark; a lone tree lit on the sun side |
| 8b | Grass reads the map and its record (with ground cover) | grass in a mountain's shadow is dark |
| 9 | Canopy shadow texture | pictures; GPU ms; no pop when a chunk goes out of sight |
| 10 | Torch term, 8 lights | experiment 7 |
| 11 | `docs/memory/{rendering,lod-streaming,foliage}.md`, commands | `python scripts/check_docs.py` |

Task 8a needs the tree format and 8b the grass record; until then the old trees only take the map's shadow.
Task 10 builds the torch term once, for all; the character plan's task 9 then uses it.

## Experiments (GTX 1060, 1080p, on `experiment/...` branches)

| # | what | pass |
|---|---|---|
| 1 | map against a 1-unit march, 100k surface points at 5 mountain places, slopes apart | 97% agree at 8 units (else 4); on 15 to 38 degree slopes facing away, under 3% wrongly shaded; 1152² heights under 2 core-seconds; sweep under 5 ms |
| 2 | read in vertex against pixel stage | vertex: under 0.4 ms added for task 3 in all; per pixel only if clearly better and under 0.5 ms |
| 3 | smooth against face normal on rock | user picks from two pictures; face normal adds under 0.1 ms |
| 4 | AO radius 1 | under 0.5 ms a chunk (`chunk_speed`); equal bytes on shared faces at one level; across levels mean difference under 0.1 |
| 5 | shadow behind a mountain, culling on against everything built | `image_diff`: no difference in shadow |
| 6 | a 40-high tower, saved and loaded, then dug away | shadow 50 ± 8 long, the same after loading; shows within 0.2 s; no chunk remeshed for the shadow alone |
| 7 | 8 torches, a low view over forest | under 0.4 ms added |
| 8 | LOD swaps while flying (`pops`) | changed pixels in shadow no more than unlit plus 10% |

## Budget (all *estimated*; frame today 2.5 to 3.1 ms)

| item | GPU ms |
|---|---|
| three more vertex outputs | 0.3 |
| map and canopy reads, terrain, trees, grass | 0.15 |
| face normal a pixel, if taken | 0.05 |
| 8 torches per vertex (night) | 0.4 |
| **day / night with torches** | **0.5 / 0.9** |

The character's shadow is counted in its own plan. The sum of all parts, and what is cut first,
is in the [graphics plan](../graphics.md). Memory: map 8 MB, canopy about 0.25 MB, vertices unchanged.
CPU: nothing per frame but the light list; heights and sweeps on the pool; AO adds to builds.

## Risks

- Late chunks are the open problem; AO and height jobs compete for the same pool.
- Far triangles are 18 to 27 px: shadow edges there may look like blobs.
- The vertex output costs are reported from one measurement, not of this change.
- A map at 8 units may miss the near cliff shapes the eye expects.
- Unlit textures were drawn with shade painted in; lit, they may look doubly dark.

## Questions for the user

Work goes on with the answer in brackets.

1. Shadow edges soft and wide, as in Halo, or crisp? [soft, 2 units]
2. How dark is shade: readable, or near black as in MGS3? [readable, blue-grey]
3. May dug pits and builds with overhangs shade only roughly at first? [yes]
4. Rock with visible facets, or smooth? [pictures first]
