---
status: proposed
updated: 2026-12-26
---

# Graphics: the textures, one by one

Briefs behind the [art guide](art-guide.md), for [look](look.md) and [vegetation](vegetation.md). The [two anti-aliasing settings](../graphics.md#one-shared-design)
act on every picture, painted the same for either and judged with both off and both on. Manner: painted photo with *Gothic 2*
grit, in *Ocarina of Time 3D* colour. Sizes and numbers are **proposed**, judged by eye. Nothing is made.

## Rules for every picture

- **Scale.** 1 unit is 0.5 m. Ground: 512² over 32 units (16 m), one texel 3 cm; no shape under 2 texels.
- **Grit.** Strong contrast between neighbours of 0.1 to 1 unit; almost none over 4 units and more.
- **Shade.** Darken cracks and the foot of pebbles from all sides. No cast shadows or one-way light:
  the sun is in the vertices and a picture lies on every slope. No shine, no outlines, no flat fills.
- **Colour.** Targets are the [ground colours](art-colour.md#ground-materials-texture-colours-dark--mid--light)
  and [plant colours](art-plants.md#kinds); at most 32 a ground picture, 64 a leaf picture, no
  dithering. No pure black, nothing above `#cad1df` in any channel.
- **Tiling.** Ground and rock wrap both ways; leaves do not tile; bark wraps both ways.
- **Files.** `colour.png` and `height.png` (white high), as the textures README asks. Height decides
  who wins a border: pebble and slab above sand, snow and moss.
- **Never** taken, traced or colour-picked from a game. The references show manner only.

**Checks for every ground picture:**
1. Shifted by half each way, no seam shows.
2. Averaged over 64 px squares, brightness stays within 8% of the mean: no landmark.
3. In the game, at 2, 30 and 300 units, hard and smooth texels: grit near, one calm colour far.
4. On a flat stretch seen from 40 units up, no lattice is noticed within a few seconds.
5. Colours and size as above; the same source and settings give the same bytes.

## Sources and licences (read 2026-12-26)

| Source | Terms | Use |
|---|---|---|
| Own drawing (`examples/make_textures`), own photos | ours | first choice |
| [Poly Haven](https://polyhaven.com/license) | CC0: any use, redistribution, no credit needed | yes |
| [ambientCG](https://docs.ambientcg.com/license/) | CC0, same | yes |
| [TextureCan](https://www.texturecan.com/terms/) | CC0; watch for logos in a picture | yes |
| [OpenGameArt](https://opengameart.org/content/faq) | differs per file (CC0, CC-BY, CC-BY-SA, GPL); seen in search only, the page refused | CC0 files only |
| [Textures.com](https://www.textures.com/support/terms-of-use) | bars release under open licences and sharing the files by themselves | no |

Record each file's address, author, licence and date in `assets/textures/terrain/README.md`
(plants: a README in `assets/textures/plants/`). The licence is checked on the asset's own page.

A photo of 2 to 3 m stretched over 16 m makes pebbles huge. Lay several scaled patches together;
enlarge shapes at most about 4 times. This needs a compose step the texture maker does not have.

## Ground

All 512², 32 units, 256² on low. Repetition: flatten first, then [patches or corner tiles](../../research/texture-repetition.md).

**Grass** (own drawing, from today's `grass`).
Shows: clumps 0.3 to 0.6 m of blades 0.1 to 0.25 m long and 2 texels wide, gaps of dark soil, a few clover leaves
and dry blades. Flowers 2 to 3 texels, sparse (under 1 in 4 m²). Brief: "Looking straight down on short wild
meadow. Crowded blade tufts leaning different ways, dark between, light tips. Neutral mid green: the biome tints
it." Repetition: flowers spread evenly; broad tone comes from the `broad` map. Extra check: under the plains, lush
and autumn tints it stays readable, not grey or neon.

**Dirt** (CC0 photo of pebbly soil, such as Poly Haven's *Forest Ground* set, or drawn).
Shows: crumbs 5 cm, pebbles 0.1 to 0.3 m half buried, short roots to 0.6 m, fine cracks. Brief: "Trodden dry earth,
warm brown. Many small stones with dark foot, few large. No footprints, ruts or leaves that would be recognised
twice." Repetition: no stone over 0.4 m. Extra check: does not read as gravel or as plain noise at 2 units.

**Sand** (own drawing).
Shows: wind ripples 0.3 to 0.5 m apart, broken and wavy; grain; rare pebbles and shell bits. Brief: "Warm yellow
sand, low soft ripples that fork and die out, speckled grain." Repetition: bend the ripples; no whole stripe
across. Extra check: no moire from a high view.

**Stone** (keep the CC0 *Marble Cliff 05* cut, recoloured warm grey; drawn slabs as fallback).
Shows: slabs 0.5 to 1.5 m lying flat, broken into pieces 0.1 to 0.4 m, sharp cracks of 2 to 3 texels, lichen
speckle. Colours: the stone row (badlands is a tint on it). Brief: "Weathered cliff face. Layered, flat-lying blocks, crisp dark
joints, pale upper lips, ochre and green-grey stains no larger than a hand." Repetition: already laid in shifted
patches; no turning (layers stay level); corner tiles next. Extra check: on a 45 degree wall no smear; layers read
as level on two faces of a corner.

**Deep stone** (same source, another part, darker and blue-violet).
Shows: larger, tighter blocks 1 to 2 m, fewer pieces, faint pale veins. Colours: the deep stone row. Brief: "Dense
old rock in blue-grey, few deep joints, no lichen or moss." Extra check: in a cave at low light the joints still
read; clearly not stone at the border.

**Snow** (own drawing).
Shows: soft lumps 0.3 to 1 m, wind crust edges, grain, a few bits of grit and twig. Brief: "Old wind-packed snow,
blue hollows, warm white crests, sparkle as single pale texels." Repetition: the faintest contrast of all. Extra
check: nothing clips to pure white in sun.

**Gravel** (own drawing of pebbles, or CC0 photo).
Shows: rounded and broken stones 0.1 to 0.35 m in three or four hues, dark between. Brief: "Loose river gravel,
ochre, rust, slate and pale stones, tightly packed, no two large ones alike nearby." Repetition: sizes mixed
evenly. Extra check: stones stay distinct at 10 units.

**Moss** (own drawing, or CC0 photo).
Shows: cushions 0.1 to 0.5 m of fine nap, dark creases, dry brown tips, tiny twigs. Brief: "Thick forest moss seen
from above, lumpy and soft, yellow-green crowns, deep green clefts." Extra check: differs from grass at 30 units
(rounder, darker clefts).

## Leaves (cut-out)

128², one card about 2 units (1 m) wide (to be fixed with the plant models). Alpha is 0 or 255, cut at
0.5; clear texels take the nearby leaf colour, so mips and soft texels give no fringe. Mips keep
coverage. Source: own drawing; single leaves from ambientCG `LeafSet` scans (CC0) may be collaged.
Leaves are oversized (15 to 25 cm) so that they read.

| Picture | Shows and brief | Covered |
|---|---|---|
| Conifer bough | drooping spray, needle strokes along twigs, ragged tip; dark blue-green, lit tips | 55 to 65% |
| Birch clump | small round-pointed leaves hung loosely, sky between; light yellow-green | 40 to 50% |
| Broadleaf clump | overlapping broad leaves in 3 depths, dark inside, light rim; mid green | 55 to 70% |
| Bush | dense small leaves to the edges, stems low down, a few berries | 60 to 75% |
| Jungle leaf | 3 to 5 very large leaves with midribs, deep glossy green without painted shine | 50 to 65% |
| Acacia spray (wave 3) | flat spray of tiny paired leaflets | 40 to 55% |

Ten in wave 1 and 2: conifer bough and small top tuft, birch, broadleaf face-on and edge-on, three bush
(round leaves, spiky, with berries), jungle rosette and hanging vine. Repetition is hidden by mirroring, turning cards, size
and each tree's tint; autumn and dry are tints, so paint healthy green of middle brightness.
**Checks:** no square card edge seen; no holes one texel wide; coverage in the table kept within 5%
down the mips; reads as that tree at 15 and 55 units; little swimming with edge smoothing on and off.

## Bark (opaque)

128², wrapping both ways, about 2 units (1 m) round and high. That is 4 times the ground's density: if
trunks look finer than the land, try 64². Turn and offset per variant hide repetition.

| Picture | Source | Brief |
|---|---|---|
| Conifer | Poly Haven [Pine Bark](https://polyhaven.com/a/pine_bark) | flaky red-brown plates 10 to 30 cm, deep dark upright fissures |
| Birch | own drawing | chalk white, short black level dashes, a few dark scars; grey-violet in shade |
| Broadleaf, also bush and acacia | Poly Haven [bark set](https://polyhaven.com/textures/wood/bark) | grey-brown upright ridges, moss in furrows |
| Snag (wave 3) | own drawing | stripped silver wood, long cracks |
| Jungle | own drawing or the same set | smooth grey-brown with pale lichen blotches and a climbing vine |

**Checks:** no seam round a trunk; grain upright; birch told from the others at 180 units; no knot
large enough to be counted up a trunk. Cactus and giant mushroom skins: later waves, drawn by us.

## Test these three first
1. **Dirt:** shows whether grit and bright colour go together, and tries the photo-or-drawn pipeline
   and sizes (it is already look's trial material).
2. **Stone:** fills walls and mountains, the hardest for repetition and far shimmer.
3. **Broadleaf clump** (with the broadleaf bark on a plain trunk): the only cut-out, where hard texels
   and edge smoothing matter most. Grass is next: most screen, but it waits on the tints.
