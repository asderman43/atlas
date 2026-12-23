---
status: built
updated: 2026-12-22
now: docs/memory/foliage.md
---

# Far trees: impostor cards and the crossfade

Status: **built (both steps, agreed 2026-12-05).** See "As built" at the end:
the atlas is baked on the CPU, not by an offscreen camera. This is step 2
of `docs/design/foliage.md`.

## Where things stand

- Trees are merged into one mesh per LOD node (`render/foliage/trees.rs`). The detail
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
  - the terrain itself still swaps at once.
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
  dither patterns. Check with a frame sequence (`ATLAS_FRAMES`) on a
  slow fly, comparing against fade-off frames.
- **Screenshots** at the level 3 → 4 distance, before and after, by eye.

## Order and size

1. Crossfade: about a day. Most of it is the swap's order and the shadow
   pass dither.
2. Atlas bake and cards: two to three days, most of it matching the look.

My recommendation is to build step 1, then judge far forests by eye before
starting step 2.

## As built

### Crossfade

- **Tag.** `terrain/stream.rs` `fade_tag`: a `MeshTag` holding the fade's start in
  ms of `globals.time` (which wraps at 3600 s) plus 1, with bit 31 set when
  fading out. Tag 0 means no fade. Both `trees.wgsl` and `cards.wgsl` read
  it with `get_tag`. `fade()` gives how far along the fade is, and `faded()`
  hides a pixel on the 4×4 bayer pattern: below `f` fading in, at or above
  `f` fading out. Every pass runs it, shadows included.
- **Swap.** When `swap` retires a shown node, its tree part is detached
  (`remove::<ChildOf>`, given the node's transform) and tagged to fade out.
  The new node's tree parts are tagged to fade in. `TerrainLod::fading`
  despawns the old trees, and resets the new ones' tag to 0, after
  `tree_fade()` (0.4 s, or `ATLAS_TREE_FADE`). The terrain still swaps
  at once.
- Once the fades finish, screenshots are pixel-identical to those from
  before the change.

### Cards

- **Atlas** (`render/foliage/impostors.rs`). Each kind's level 2–3 shape (the
  shapes `trees.rs` builds) goes through a small CPU rasteriser, from 8
  azimuths:
  - `TILE` 64 px per view, 4×4 supersampled;
  - colour dilated into the transparent texels;
  - mips halved with alpha rescaled, so each mip keeps the coverage at the
    alpha test (0.5);
  - two 2D-array images of 56 layers (kind·8 + view; 7 kinds in `KINDS`
    since cactus and acacia joined with the biomes, 5 at first): albedo
    `Rgba8UnormSrgb` and the card-space normal `Rgba8Unorm`.

  The bake takes about 40 ms at load, is deterministic and is tested. The
  proposed 30°-up view was dropped: cards start at level 4, about 1.4 km
  out, where the view is close to the horizon.
- **Mesh.** `cards_mesh`: 4 vertices per tree, all at its root:
  - `ATTRIBUTE_CARD` holds half width, height, yaw and tint;
  - `ATTRIBUTE_CARD_CORNER` holds the corner and the kind.

  Its `Aabb` grows by each card's radius, and so do the culling bounds.
- **Shader** (`cards.wgsl`).
  - The vertex stage turns the card about its upright axis toward the
    camera. It picks the two nearest views by `atan2` of the view
    direction less the tree's yaw, and passes the blend.
  - The fragment blends the two samples and alpha-tests them, with the
    crossfade dither.
  - The main pass lights the baked normal with Bevy's PBR, as the meshes
    are lit, and applies the tree's tint.
- **Shadows.** Cards cast none: no tree past level 1 does.
- `ATLAS_NO_CARDS=1` keeps the single shapes, to compare.

### Results (2026-12-05, release, 2560×1440)

- A horizon view from 140 up differs from the single shapes in about 3800
  pixels, all of them distant canopy outlines. There is no colour step at
  the level 3 → 4 band.
- Tree triangles in two wide views: 1554 k instead of 1626 k, and 1377 k
  instead of 1445 k. As expected, the gain is the look, not the count.
- Moving: flying at 120 units/s with a 4 s fade (`ATLAS_TREE_FADE=4`,
  `ATLAS_FRAMES=3`), the swapping nodes' trees show the dither in place,
  in consecutive frames, with no tree doubled or missing. No frame went over
  60 ms.
- With `CARD_LEVEL` set to 1 for a close check, cards beside meshes were
  hard to tell apart in a still frame.
- Tests:
  - `impostors::tests::the_atlas_holds_every_view_with_its_coverage`;
  - `impostors::tests::a_card_is_two_triangles_inside_its_box`.
