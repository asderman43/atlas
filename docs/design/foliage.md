---
status: built
updated: 2026-12-22
now: docs/memory/foliage.md
---

# Foliage and trees, with LOD

Agreed 2026-12-04 (step 1 built 2026-12-05): felled trees are gone for good, and forests grow as
real forests do (by climate and terrain: dense where moist and sheltered,
thinning towards the tree line and on dry or exposed ground, edges and
clearings rather than an even scatter). Art direction stays: near, the
Ocarina of Time 3D look (chunky low-poly shapes, flat toon colour, crisp
silhouettes); far, Breath of the Wild (forests that read as masses of
colour all the way to the fog). The models, textures and shaders are our
own, made in code like the terrain textures.

## What grows

- **Trees.** Four kinds, all low-poly with a few blob or cone canopies:
  - broadleaf (round canopy clusters; meadows and valleys);
  - conifer (stacked cones; slopes and high ground);
  - birch-like pale trunks;
  - dead/bare snag (rare, on rock and in the wild region).
  
  Each tree varies by hash: height 0.7–1.4×, rotation, lean, canopy tint.
- **Bushes:** small canopy blobs with no trunk.
- **Grass:** tufts of a few blades, on grass-weighted ground only, on every
  level-0 node, in its trees' mesh; the shader fades it out with distance.
- **Flowers:** sparse tufts of colour among the grass.
- **Rocks:** boulders, as small meshes, optional.

## Where: placement as a pure function

Like the generator, placement is a function of position, so every LOD
level, every chunk and every reload agrees without storing anything.

- **Trees.** A jittered grid of 6-unit cells, one candidate per cell (hash
  → offset, kind, size). A candidate is kept if:
  - the forest density field allows it (slow noise, raised by
    `wild`/region);
  - the ground there is mostly grass (the material weights at the
    surface);
  - the slope is under about 30°;
  - the generator's surface is at that point (no tree on a cave roof
    opening or an overhang).
- **Grass and flowers:** a denser grid (1 unit), decided per frame chunk on
  the GPU from the same hash. No storage at all.
- **Edits win.** A tree stands only if the ground under its root is
  unedited, or still solid at its root after edits. Dig under one and it
  goes. E on a tree trunk fells it: its cell is recorded as removed in the
  edit store and saved (save `VERSION` bump).

## Drawing, by distance

| Ring | Distance | Trees | Ground cover |
|---|---|---|---|
| near | 0–120 | full mesh (~300–600 tris), casts shadows, sways in the wind (vertex shader) | grass tufts and flowers, faded out from 60 to 90 |
| mid | 120–600 | simplified mesh (~60 tris: trunk box and 1–2 canopy blobs), shadows to 300 | none (the grass texture carries it) |
| far | 600–3200 | **impostor**: one camera-facing card per tree, drawn from an atlas rendered at startup from 8 directions | none |

- **Instancing.** Trees are drawn with GPU instancing: one mesh per kind
  and ring, and an instance buffer per LOD node (position, rotation,
  scale, tint). The node gets its trees when it's built, on the same pool
  task, from the placement function over its footprint. Coarse nodes keep
  only every 2nd/4th candidate past 1500 (the density mask keeps forests'
  outlines), so the instance count stays near 100–200 k in view.
- **Crossfade.** Between rings, a dithered fade over 10% of the distance
  (no pop).
- **Culling** comes for free: a node's trees are its children, so the
  culling hides them with it. A tree's own frustum test is
  per node (a node's instances share a box).
- **Grass** is a GPU-generated field of tufts around the camera, in a
  64×64 grid of patches. Each patch is a compute dispatch that reads the
  terrain's height at its tufts (a raycast down through the level-0
  colliders' height grid, baked to a small texture per window). It is not
  in any LOD node. (As built, grass went on the CPU per node instead: see
  step 3 below.)

## Collision

- Trunks are vertical capsules for the character (from the placement, near
  the player only). Canopies don't collide. (Removed with the character on
  2026-12-07: nothing collides now.)

## Cost (to measure)

- Placement: about 0.1 ms per level-0 node on the pool.
- Drawing: about 100–200 k instances, mostly impostor cards. The near ring
  is a few thousand full trees: the shadow cascades are the main cost, so
  shadows stop at 300.
- Grass: 30–60 k tufts in view, one indirect draw.

## Order

1. Trees: placement, near and mid meshes, instancing per node, felling.
2. Impostors and the crossfade.
3. Grass, flowers, wind.

## As built: step 1, trees (2026-12-05)

- **Placement** (`world/foliage.rs`), as above. The forest field was
  tuned by eye against wide views:
  - moisture `0.5 + 0.55·fbm(p/900)`;
  - forest where it passes 0.5–0.56, a short ramp, so edges are edges;
  - tree line 95–160 (land's median height is 27, its 95th percentile
    128);
  - clearings where a 150-unit noise is under −0.5 to −0.32;
  - slopes 0.4–0.75 rise per unit thin it out;
  - rock over 0.1–0.4 clears it;
  - lone trees at 1.2% outside.
  
  Birches a flat 15% share, bushes at edges, snags rare and high, conifers
  up high and on slopes.
- **Ground from the node's buffer**, not the generator alone: the trees
  follow edits and caves, and coarse nodes put trees on their own coarse
  surface. A candidate must also be within 1.5 + step of the generator's
  surface (no trees on cave floors or builds).
- **Instancing became merged meshes per node.** That is the same unit as
  the instance buffer per node in the plan, with no custom pipeline: one
  mesh per node, by level (full to level 1, simple to 3, one shape
  beyond). Packed vertices take about 17 B a triangle: 1.4 M triangles in a
  wide view take about 23 MB.
- **Impostors and the crossfade (step 2):** built 2026-12-05, see
  `docs/design/far-trees.md` "As built": cards from level 4, a 0.4 s dithered
  crossfade at every level change.
- **Felling:** E on a tree, nearer than the ground; saved (v11).
- **Collision:** trunk prisms in the level-0 colliders (removed with the
  character on 2026-12-07).
- **Canopy fade:** `trees.wgsl` dithers canopies within a few units of the
  camera (flying through them). It also faded them on the line of sight to
  the character, until the user found that annoying and it was removed.
  This was not in the plan.
- **Step 3, built the same day:**
  - grass tufts (1.25-unit jittered grid, three blades each) and flowers
    (3.5%), for the window and its ring, in the node's foliage mesh, faded
    out 50–75 units;
  - wind as sway in the colour's alpha, in the shader's own vertex stage
    for every pass, so the prepass and shadows agree.
  
  Grass is per node on the CPU, not a GPU field: about 0.2 ms a node, and
  it comes with edits for free.
- **Step 2** (impostors and the crossfade) followed: `docs/design/far-trees.md`.

## Glowing cave mushrooms (2026-12-06)

`foliage::mushrooms(gen, key, buffer)`, built with the grass (level 0) into
the same mesh: one jittered candidate per 2.5-unit cell,
kept in patches (19-unit noise, about half a patch's cells), on a floor down
the buffer column that has rock over it (solid seen above in the column, or a
node wholly 6 units under the generated surface, for caves crossing a node's
top), flat enough that the +x and +z neighbours are floors at the same sample,
not grass, snow or sand. A cluster is one to three mushrooms: a dim stem
(unswayed tree vertices) under a cap that glows teal, violet or amber by a
61-unit hue field. Glowing vertices have alpha 255 (`trees::GLOW`; sway now
packs into 0..=254): `trees.wgsl` doesn't sway them, fades them like grass, and
adds their colour × 0.9 after lighting. They light nothing round them.
