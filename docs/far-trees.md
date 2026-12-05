# Far trees: impostor cards and the crossfade (proposal)

Status: **proposal, not built.** It needs agreement before implementation.
This is step 2 of `docs/foliage.md`.

## Where things stand

- Trees are merged into one mesh per LOD node (`render/trees.rs`). The detail
  depends on the node's level:

  | Level | Detail | Trees per node | Triangles per node |
  |---|---|---|---|
  | 0–1 | full shapes | 47 | ~6 k (with grass) |
  | 2–3 | simplified | 666 | ~9 k |
  | 4+ | one octahedron or 4-sided cone (about 8 triangles) | 411 | ~3 k |

  The counts come from the bench (`-- foliage`, 2026-12-05). A wide view
  holds 1.0–1.5 M tree triangles in 200–235 nodes.
- **What's wrong with it:**
  - **Pop.** When a node changes level, its trees swap shape, count
    (`thinning`) and width in one frame. On a slow flight it's the most
    visible LOD seam left.
  - **Far forests.** Past about 1 km, a forest is a field of identical
    octahedra and cones. Each is flat-shaded and lit facet by facet, so a
    distant forest glitters with facets instead of reading as soft masses
    of canopy.
- **What's not wrong:** cost. Level 4+ is only about a third of the tree
  triangles, so cards save perhaps 0.3–0.4 M triangles in a wide view. On
  this GPU triangles aren't the bottleneck (see the culling numbers in the
  README). Cards are for the look, not the frame time.

## Proposal

### 1. Crossfade between levels (do first)

- When the swap replaces a node, the old node's trees and the new node's
  trees overlap for `FADE` (0.4 s):
  - the new ones dither in;
  - the old ones dither out on the complementary pattern;
  - so every pixel shows exactly one of them, never both or neither.
- **Per-entity fade.** The tree entity gets Bevy 0.16's `MeshTag`: a `u32`
  the shader reads per instance (`mesh_functions::get_tag`). It holds the
  fade's start time and direction. One shared material, no new pipeline.
- **The swap.** `swap` already keeps old nodes until the new ones are
  built. The change is in the order:
  - new nodes are shown at once, fading in;
  - the old nodes' trees retire `FADE` later;
  - the terrain itself still swaps at once (skirts hide its seam).
- **Shadows.** In shadow passes, use the dither too, or the shadow pops
  instead. Shadow views are orthographic, and today `trees.wgsl` skips the
  dither there. The fade test would run in every pass; the canopy fade near
  the camera stays main-pass only.
- Cost: one integer per entity, one compare in the shader.

### 2. Impostor cards for level 4+

- **The atlas, baked at start.** Each kind's far shape is rendered once into
  an atlas by an offscreen camera:
  - kinds: broadleaf, conifer, birch, bush, snag;
  - 8 directions round it, plus one from 30° up;
  - two layers:
    - albedo with alpha;
    - normal, packed.

  At 128 px a view, that's 5 kinds × 9 views ≈ 0.7 MB per layer. It takes one
  frame at start-up, and the atlas is kept as an `Image`.
- **The card mesh, merged per node as now.** Each tree becomes two triangles:
  - four vertices that share the tree's root position;
  - a corner index and size in the colour attribute.

  The vertex shader turns the card toward the camera about its upright axis
  (a cylindrical billboard), and picks the two nearest atlas views by the
  view's azimuth relative to the tree's rotation.
- **Lighting from the baked normals.** The fragment shader reads the normal
  layer and lights it with the same toon ramp and hemisphere fill as the
  meshes. A card then shades like the octahedron it replaces from its sunny
  and shaded sides, without the facet glitter. `AlphaMode::Mask`, as now,
  so the depth prepass and shadows cut the same silhouette.
- **Shadows.** Cards cast no shadows. Today level ≥ `TREE_SHADOW_LEVELS` (2)
  casts none already.
- **Crossfade** level 3 → 4 with step 1: there the shape changes most.

### Not proposed

- **Octahedral impostors** (views over the whole sphere, blended by three
  samples). They're needed for a camera that flies over forests close up.
  Here cards start at level 4, about 1 km out, where the view is within 30°
  of the horizon, so 8 + 1 views suffice.
- **Cards at levels 2–3.** At 250–1000 units a card's flatness shows when
  the camera moves. The simplified meshes stay.

## Risks

- **Matching the toon look.** A baked card must light like the meshes next
  to it, or the level 3 → 4 seam becomes a colour change. Mitigation: bake
  normals, not lit colour, and light with the same function. Then check at
  the seam with screenshots, still and moving.
- **Alpha-tested edges shimmer** at a distance. Mitigation: mips of the
  atlas with alpha coverage kept (alpha scaled per mip so the coverage stays
  the same).
- **Bake at start** needs an offscreen render before the first frame that
  needs it. Until it lands, far nodes keep today's shapes; it doesn't hold
  up loading.

## Tests and checks

- **Unit tests:**
  - a card mesh has 4 vertices and 2 triangles per tree;
  - its box holds every turned card (the culling's `CullData::bounds` grows
    by the card radius).
- **Crossfade:** in every frame of a fade, each pixel shows one of the two
  dither patterns. Check with a frame sequence (`BEVY_VERSE_FRAMES`) on a
  slow fly, comparing against fade-off frames.
- **Screenshots** at the level 3 → 4 distance, before and after, by eye.

## Order and size

1. Crossfade: about a day. Most of it is the swap's order and the shadow
   pass dither.
2. Atlas bake and cards: two to three days, most of it matching the look.

My recommendation is to build step 1, then judge far forests by eye before
starting step 2.
