---
status: proposed
updated: 2026-12-26
---

# Graphics plan: plant art direction

The detail behind the [art guide](art-guide.md): the look of the kinds in [trees and bushes](vegetation.md),
which holds the budgets and pipeline.
Numbers are **estimated**, colours sRGB and judged by eye. Nothing is built.

Shapes, pale thin trunks and spot flowers' contrast from reference 2; layered gaps and depth from 3;
mushrooms from 6; colour from 7, brighter than 2 and 3. No picture is traced or colour-picked.

## Rules for every kind

- **200 m is 400 units:** a flat card about 30 to 40 pixels tall. A kind is told apart by outline,
  trunk and value alone; anything under 1 unit across is lost there.
- Crown is 3 values: dark inside and below, mid body, light top. Two or three sky gaps of 1 unit or
  more, placed so the card keeps them.
- Chunky clumps, not a smooth ball or an even cone. No two sides alike.
- Soft vertex shadow: occlusion ramps from 0.55 (core, underside) to 1.0 (top, tips) over clumps,
  no hard step. Leaf normals point out of the clump. The tree's one light value goes on top.
- Height is today's and fixed within a kind (variants differ at most 5%); size comes from the
  0.6 to 1.4 scale. Trunk felling radii stay as today.
- **Leaf cards:** 128 px, hard 1-bit edge, at most 64 colours, covered as in the
  [textures table](art-textures.md#leaves-cut-out), a jagged outline with 3 to 6 holes, no lone texels, no painted sun direction, colour bled into the clear texels.
  Trim the mesh to the outline.

## Kinds

Units; width is the crown's widest. Bare = trunk below the lowest leaves.

| kind | height | width | bare | trunk radius | read at 200 m |
|---|---|---|---|---|---|
| Conifer | 13 | 5 to 6.5 | 1 to 2 | 0.35 | narrow dark spire, saw-tooth sides, sharp top |
| Birch | 10 | 4 to 5 | 3 to 4.5 | 0.25 | white stick under a light, broken oval |
| Broadleaf | 9 | 7 to 9 | 1.5 to 2.5 | 0.4 | wide lumpy dome, 3 to 6 bumps, low skirt |
| Jungle | 13 | 8 to 10 | 7 to 8 | 0.6 | tall bare pole, flat stacked plates |
| Bush | 2.2 | 2.5 to 3.5 | 0 | none | low mound, 2 or 3 humps, sits on the ground |
| Acacia | 7.5 | 8 to 10 | 4 to 5 | 0.3 | fork under a flat umbrella |
| Snag | 8 | 2 to 4 | all | 0.3 | grey broken fork, no leaves |
| Cactus | 3.6 | 1.5 to 2.5 | all | 0.32 | green column, 1 to 3 raised arms |

| kind | leaf picture | bark or skin |
|---|---|---|
| Conifer | a drooping bough seen from above: a twig with dense needle fans, ragged tips; a small top tuft | vertical scaly plates |
| Birch | a hanging spray of small round leaves on threads, airiest of all | white with short black dashes, dark foot |
| Broadleaf | a cluster of 8 to 12 broad leaves, lobed outline; a second, edge-on | deep vertical furrows, moss at the foot |
| Jungle | 5 to 7 big glossy pointed leaves in a rosette; a hanging vine strip | smooth mottled, lichen patches, buttress roots |
| Bush | three pictures: round leaves, small spiky leaves, leaves with a few berries | stems only, broadleaf bark |
| Acacia | a flat spray of tiny paired leaflets | broadleaf bark, warm tint |
| Snag | none | stripped silver wood, long cracks, broken stubs |
| Cactus | none | ribs with pale spine dots; a flower dot on some |

| kind | leaf: dark / mid / light | bark: dark / mid / light |
|---|---|---|
| Conifer | `#123828` / `#1f6040` / `#4c9a58` | `#3a2018` / `#6a3c28` / `#96603c` |
| Birch | `#3c6a18` / `#74aa28` / `#b4d04c` | `#2c2a2c` / `#c8c4b4` / `#cac8c0` |
| Broadleaf | `#1c4418` / `#3c7c20` / `#86bc34` | `#3c2a1c` / `#6c4c30` / `#9c7850` |
| Jungle | `#083c28` / `#10743c` / `#48bc48` | `#384030` / `#707860` / `#a8ac88` |
| Bush | `#24481c` / `#4a8428` / `#90c040`; berry `#c83424` | as broadleaf |
| Acacia | `#44541c` / `#7c9028` / `#c0c450` | `#4c2c1c` / `#885030` / `#b87c4c` |
| Snag | none | `#4c4644` / `#8c847c` / `#c4bcac` |
| Cactus | none | `#285030` / `#4f8a40` / `#90bc60`; flower `#ca408c` |

Nothing is above `#cad1df` in any channel ([colour](art-colour.md#sun-shade-haze-sky)). The existing tint,
dryness and autumn stay on top, on leaves only, never bark. Autumn mid: birch `#caa82c`, broadleaf and
bush `#c0661c`; conifer and jungle stay green. Dry mid: `#b8a040`.

## The 12 variants

Every kind: **3 habits x 4 seeds**. The habit changes the outline and must show on a flat card; the
seed jitters the knobs. Yaw, scale, tint and lean come on top.

| kind | habit A / B / C | seed knobs (range) |
|---|---|---|
| Conifer | full spruce / narrow spire / open pine with a high crown | whorls 8 to 11; boughs a whorl 4 to 6; droop 10 to 40 degrees; one missing bough run; forked tip 1 in 4 |
| Birch | single / twin trunk from the foot / leaning with a side crown | clumps 5 to 8; trunk bend 0 to 0.8 units; crown base 3 to 4.5; hang length 0.5 to 1.2 |
| Broadleaf | round oak / wide and low / lopsided with one dead limb | limbs 3 to 5; clumps 3 to 6; fork height 2 to 3.5; spread 35 to 65 degrees |
| Jungle | one umbrella / two or three tiers / emergent with a side plate | plates 1 to 3; buttresses 3 to 5; vines 0 to 6; trunk bend 0 to 1 unit |
| Bush | round / wide and flat / upright | humps 1 to 3; cards 24 to 40; leaf picture 1 of 3; berries 1 in 4 |
| Acacia | one disc / two offset discs / split trunk | discs 1 to 3; fork height 2.5 to 4; disc tilt 0 to 10 degrees |
| Snag | forked / broken stump top / long single spike | stubs 2 to 6; bend 0 to 0.6; hollow scar 1 in 4 |
| Cactus | single column / candelabra / cluster of 3 short | arms 0 to 3; arm height 0.3 to 0.7 of body; ribs 6 to 8 |

## Triangles

Full detail; a card is trimmed and bent, 6 triangles. All within [vegetation](vegetation.md#detail-by-distance).

| kind | wood | leaf cards | full total | middle |
|---|---|---|---|---|
| Conifer | 360 | 240 | 1,800 | 500 |
| Birch | 560 | 240 | 2,000 | 500 |
| Broadleaf | 800 | 200 | 2,000 | 500 |
| Jungle | 1,200 | 300 | 3,000 | 500 |
| Bush | 60 | 40 | 300 | 100 |
| Acacia | 800 | 200 | 2,000 | 500 |
| Snag, cactus | 600 | none | 600 or less | 150 |
| Giant mushroom | opaque | none | 600 | 150 |

Middle: about a third of the cards, 1.7 times as wide, 4 triangles each, same outline and gaps.
Far: 2.

## Giant mushrooms

In the plan (wave 2). Opaque, no cut-outs: a fat curved stem (radius 0.5 to 1.2) and a thick cap
with a visible rim and gills underneath. Nominal 18 units, 10 to 30 after scale (open question 5 of
the [plan](../graphics.md#questions-for-you)); in groves, big over small.

- **Habits:** A dome cap / B flat wide plate / C tall funnel. **Seeds:** cap width 6 to 14, stem
  S-bend 0 to 2 units, small caps at the foot 0 to 3, spot count 0 to 30, cap colour 1 of 3.
- **Readable:** cap far wider than the stem, one saturated colour against green, pale underside.

| part | dark / mid / light |
|---|---|
| red cap | `#7c1810` / `#bc3020` / `#ca6028`, spots `#cac4a8` |
| ochre cap | `#6c4c10` / `#c09420` / `#cab44c` |
| magenta cap | `#681048` / `#b82878` / `#ca5c94` |
| stem and gills | `#806c50` / `#c8b890` / `#cac0a4` |

Stem picture: fibrous vertical streaks. Cap: fine radial grain and freckles.

## Left out

- **Boulders** (reference 6): later work, not plant kinds ([graphics](../graphics.md#future)).
- Grass, ferns, flowers and ground mushrooms stay as they are.
- Texture layers used: about 20 of the stack's 32 (leaves, bark, mushroom), the rest spare.
