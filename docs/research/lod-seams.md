---
status: current
updated: 2026-12-14
---

# Balance the octree, then let transition cells close seams

> **No longer true since 2026-12-14:** that caves are missing at coarse levels (`CAVE_MAX_STEP`,
> `DEEP_MAX_STEP`), and what this note concludes from it. Caves are carved at every level
> (`docs/memory/generator.md`).

The right fix for atlas's seams is the one every careful isosurface method converges on. On a face where a coarse node meets a finer one, the coarse side adopts the fine side's face contour. For a primal marching-cubes mesher like atlas's flying-edges walk, the proven form of that rule is **Lengyel's Transvoxel transition cells**. The coarse node builds them on its faces that border a node exactly one level finer, and the octree must be **2:1 balanced** across faces. Skirts cannot be made correct in 3D, because no direction is always "into the rock". They can only be made less wrong: clipped to solid, and drawn only on faces whose neighbour differs. The uncommitted work in `src/terrain/stream.rs` already hides them toward same-level neighbours. Two findings from the atlas code change the plan. First, `lod::select` does **not** guarantee one level between neighbours today. A temporary probe of the real `select` found 2-level face jumps in 24 of 45 ordinary camera positions, and 3-level jumps when the camera runs ahead of the window. The cause is the forced window split at `crates/world/src/lod.rs:285`. Second, the generator is **not nested across levels**: caves are gated by step (`CAVE_MAX_STEP` = 2, `DEEP_MAX_STEP` = 1). Deep caves therefore exist only on the fine side of every level-0/level-1 boundary. Any correct method, Transvoxel included, will cap such a cave with a wall at the face. The slabs at cave mouths are partly a seam artefact and partly an LOD-selection artefact, and the fix has to address both.

## Skirts fail in 3D because no direction is always into rock

Ulrich's chunked-LOD skirts work for a reason that does not survive the move to volumes. His slide lists the crack fixes as "No perfect answers; lots of different hacks" ([Ulrich SIGGRAPH 2002, p.28](https://tulrich.com/geekstuff/siggraph02-slides/text28.html)). He picked skirts because a **"completely vertical"** skirt "doesn't interfere with neighbor", and because "the chunk knows the edge geometry" and can size it from its own data ([p.29](https://tulrich.com/geekstuff/siggraph02-slides/text29.html)). Both reasons rest on the heightfield. Down is always into the ground. The solid part of any vertical seam plane is a hypograph with no holes. Every viewer is above the surface. Under those conditions a curtain of any length stays buried and is seen only through the crack it fills.

A cave-capable volume breaks every one of these premises. Here is the argument (reasoned from the sources, not quoted from them). Slice the solid region with the shared face plane. The fine node's slice S_f and the coarse node's slice S_c can have different numbers of components and holes, because tunnels open and close between levels. The crack is their symmetric difference. A curtain extruded a fixed length from the fine contour crosses empty space wherever a feature is narrower than the curtain, which produces a slab across a cave mouth or a fin past a thin wall. No single length is both short enough to stay in rock and long enough to cover every gap. Practitioners report exactly this. One Unity marching-cubes developer found "the skirt solution only works with surface terrain", with "unsightly" protrusions in caves. The reply in that thread names the only robust variant: draping, where "the curtain is only where it is solid" ([Unity Discussions](https://discussions.unity.com/t/how-to-fix-lod-seams-with-marching-cubes/1684672)). Cepero used skirts in Voxel Farm for years. He notes they "protrude through the mesh" in 3D clipmaps unless carefully oriented, and that their z-fighting fix "works only if the geometry is opaque" ([procworld 2013](https://procworld.blogspot.com/2013/07/emancipation-from-skirt.html)). Strugar adds shadow-map artefacts and overdraw as general costs of stitching geometry ([CDLOD paper](https://github.com/fstrugar/CDLOD/raw/master/cdlod_paper_latest.pdf)).

Atlas's skirts already do more than most. `trim` (`crates/mesh/src/skirt.rs:188–205`) cuts a curtain half a cell before the buffer turns to air. The code shows why slabs still appear:

- **The trim has a floor.** It never trims below **0.75 cell** (`skirt.rs:200`), so a curtain still pokes into air at least that far.
- **The trim samples points, not volume.** It tests rounded sample points every half cell, so it can slip past diagonal openings.
- **Rock is assumed past the buffer.** The trim treats everything beyond the buffer as rock (`skirt.rs:198`).
- **In-plane curtains are long.** They run up to **4 × `SKIRT_CELLS` = 12 cells** where the surface grazes the face (`skirt.rs:224`). That is 96 units at level 3.
- **Every quad is two-sided.** Each quad is emitted as four triangles (`skirt.rs:149`), so all of it is drawn both ways.
- **Same-level faces were skirted too.** Until the uncommitted work, every face of every node outside the window was skirted (`lod.rs:212–228`), including the majority whose neighbour is the same level and meets exactly.

The clipping idea is right; the implementation is approximate. Even perfect draping, though, cannot remove a cap where only one side has a cave, and that case turns out to be built into atlas's generator.

## Every correct method makes the coarse side copy the fine face

The literature agrees on why cracks occur and on how to close them. Westermann puts it plainly: "the continuity of the scalar field does not guarantee the continuity of the iso-surface". On a shared face the iso-curve is "a straight line from the coarser side while it is a broken line with several segments on the finer side" ([Westermann, Kobbelt, Ertl 1999](https://www.cs.cit.tum.de/fileadmin/w00cfj/cg/Research/Publications/1999/visual99.pdf)). Kazhdan's cure is "replacing the edge defined by f with the edges defined by the finer faces" ([Kazhdan et al. 2007](https://hhoppe.com/unconstrainediso.pdf)). Every watertight scheme is a version of that sentence: Westermann's coarse-cell re-fan, Kazhdan's edge-trees, Ho's Cubical Marching Squares, Lengyel's transition cells. Shekhar-style projection keeps the coarse topology, and so do skirts. Those leave T-vertices, or they paper over openings the coarse lattice never saw.

| Method | Closes cave mouths with real geometry? | Neighbour coupling | Fit for atlas |
|---|---|---|---|
| Skirts (Ulrich) | No; at best clipped curtains hidden in rock | None: built from own data | Current; patch, don't extend |
| **Transvoxel transition cells** (Lengyel 2010) | Yes; follows the fine contour within a fraction of a cell | Needs fine **samples** (atlas can generate them) and the neighbour's **level** | **Best**: primal, edge-vertex, same contract as the mesher |
| Westermann re-fan (1999) | Yes | Same as Transvoxel, plus its own 256-case table and centroid fans | Viable, no shipping precedent found |
| Kazhdan edge-trees (2007) | Yes, any depth jump | Global octree view, polygons to triangulate | Poor: chunks built independently |
| Octree DC + Gildea seams | Yes, but seams need 7 neighbours' leaves | Rebuild seams on any neighbour change | Poor: rewrite, and seams still needed |
| Surface nets LOD stitch | No published working stitcher | Samples from up to 9 chunks per face | Poor |
| CDLOD / geomorphing | Not for isosurfaces: no coarse partner per vertex | Shared morph factor | Pop hiding only |
| Overlap (NMS, Distant Horizons) | No; z-fighting, rings | None | Rejected |

Transvoxel's numbers are concrete. A transition cell joins a 3×3 full-resolution face to a 2×2 half-resolution face whose four samples copy corners 0, 2, 6 and 8. That gives **512 cases in 73 classes**, and "only local voxel data is required for each transition cell" ([transvoxel.org](https://transvoxel.org/)). The MIT-licensed tables ([EricLengyel/Transvoxel](https://github.com/EricLengyel/Transvoxel)) reveal more when parsed:

- **Size bounds.** A cell has at most **12 vertices and 12 triangles**, and the unweighted mean over the 512 cases is 5.16 triangles.
- **Winding flip.** 211 cases carry a winding-flip bit, because the table uses inversion symmetry.
- **Vertex positions.** The coarse block's boundary vertices move to "secondary positions", projected onto their tangent plane, to make room for the thin transition strip.
- **Strip width.** godot_voxel uses a strip a quarter cell wide, w = 0.25·2^k, and clamps Δ because positions "shoot very far" around LOD 8 ([godot_voxel transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/transvoxel.cpp)). The Rust `transvoxel` crate instead shrinks grid points by 0.15 cell ([crate source](https://docs.rs/crate/transvoxel/2.0.0/source/src/structs/block.rs)). Lengyel's own value could not be verified, because the thesis PDF blocked automated fetches.

Dual methods do not escape the problem in a chunked engine. DC on one octree "requires no 'crack patching'" ([Ju et al. 2002](https://www.cs.wustl.edu/~taoju/research/dualContour.pdf)), but that guarantee holds only when both sides of a face are contoured in one pass. Gildea's chunked DC needs a seam octree built from leaves of up to **7 neighbours at their current LOD**. He is "not 100% happy" with it, and ports report holes in the seams ([Gildea 2014](https://ngildea.blogspot.com/2014/09/dual-contouring-chunked-terrain.html), [2015](https://ngildea.blogspot.com/2015/03/engine-overview.html)). Bonsairobo's surface-nets LOD proposal was never implemented, and the repository is archived. In that discussion Transvoxel was judged "probably easier" ([building-blocks#26](https://github.com/bonsairobo/building-blocks/issues/26)). Kazhdan also shows that primal methods guarantee the surface crosses every sign-changing edge, while dual extraction can lose topology ([Kazhdan et al. 2007](https://hhoppe.com/unconstrainediso.pdf)). That matters for terrain full of caves. Switching meshers would cost atlas its edge-exact vertices, the `crossing_t` contract that culling and the cursor rely on, and its welded flat stone, and it would still need seams.

## Shipping engines toggle per-face seams; none rebuild on neighbour changes

The few engines that document their approach have one thing in common. Seam geometry is cheap to switch off on faces whose neighbour is the same level, and nobody remeshes a whole chunk when a neighbour changes level.

| Engine | Mesher | Seam method | On neighbour LOD change |
|---|---|---|---|
| Godot Voxel Tools | Transvoxel | Transition meshes for all 6 sides baked into the block mesh; secondary positions in `CUSTOM0` ([docs](https://voxel-tools.readthedocs.io/en/latest/smooth_terrain/)) | 6-bit `u_transition_mask` uniform; inactive transition triangles collapsed in the vertex shader |
| Roblox (2020) | Dual, one vertex per cell | Short "overhang" skirts ("Just one extra triangle is enough!"), depth-biased so they show "only in gaps" ([SIGGRAPH 2020](https://zeux.io/data/siggraph2020.pdf)) | Stitches built for every chunk, picked by index-buffer range `[stitchX][base][stitchZ][stitchY]` |
| Voxel Farm | Modified DC | Skirts first, then real seam strips ([2013](https://procworld.blogspot.com/2013/07/emancipation-from-skirt.html), [2017](https://procworld.blogspot.com/2017/01/prettier-faster-terrains.html)) | Stores neighbour boundaries; aims for sub-pixel LOD error ([2016](https://procworld.blogspot.com/2016/10/slaying-lod-monster.html)) |
| Voxel Plugin 1.x | Marching cubes | "transition meshes are used" ([docs 1.2](https://voxelpluginvitedocs.pages.dev/1.2/core-systems/voxelworld/world-size-and-level-of-details)) | Undocumented; users reported residual seams ([forum](https://forums.unrealengine.com/t/voxel-plugin/98080?page=10)) |
| No Man's Sky | DC, dual marching cubes since 2024 ([notes](https://www.nomanssky.com/worlds-part-I-update/)) | Overlap, second-hand only; Zylann's attempt to reproduce it "resulted very often in Z-fighting" ([issue #24](https://github.com/Zylann/godot_voxel/issues/24)) | Unknown |
| Distant Horizons | Block columns, not isosurface | Overlap with vanilla, tuned by "overdraw prevention" ([Q&A](https://www.answeroverflow.com/m/1362510014815666307)) | Distance-based; rings and ghosts reported ([issue 617](https://gitlab.com/jeseibel/distant-horizons/-/issues/617)) |
| Space Engineers | DC default in released source ([source](https://github.com/Tyrsis/SpaceEngineers-1/blob/master/Sources/Sandbox.Game/Game/MyPerGameSettings.cs)) | Undocumented | Players see LOD lines ([blog](https://blog.marekrosa.org/2014/12/space-engineers-super-large-worlds_17/)) |

Godot is the closest analogue to what atlas would build. Zylann reversed Lengyel's orientation and builds transitions on the fine side, because there "half-res voxels are available for free" ([transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/transvoxel.cpp)). That orientation requires coarse samples to be exact subsamples of fine ones. Atlas violates this, so atlas should use Lengyel's coarse-side orientation instead. Even done well, Transvoxel leaves "occasional sharp little steps" at seams ([docs](https://voxel-tools.readthedocs.io/en/latest/smooth_terrain/)). Godot's optional dithered LOD crossfade still self-shadows. The Roblox lesson is that skirts can work in a cave-capable engine only if they are tiny (one triangle over the gap), drawn only on faces that need them, and depth-biased. A depth bias hides a skirt only where real surface lies in front of it, though. Across an open cave mouth nothing does, so bias alone would not fix atlas's slabs.

## Atlas's selection allows two- and three-level jumps today

`select` (`crates/world/src/lod.rs:251–277`) visits roots and recurses in `visit` (`lod.rs:279–293`). A node splits if `d < SPLIT·size` (×`MERGE` when it was split last time), **or if it touches the window** (`lod.rs:285`). The distance rule alone is provably face-balanced. For face-adjacent nodes A at level L and P at level L−1, distance to the camera (or to any set) is 1-Lipschitz, and P's face lies inside A's face, so d_A ≤ d_P + size_P. If P splits, then d_P < size_P, so d_A < 2·size_P = size_A, and A splits too, given `SPLIT` ≥ 1 (`lod.rs:33`). With hysteresis the same induction holds as long as the previous selection was balanced. The forced window split breaks this rule. A level-1 parent that touches the window yields level-0 children *outside* it, and those can sit against a level-2 node that is a leaf by distance.

A temporary integration test called the real `select` and checked every leaf's face neighbours; it has since been deleted. Window origin was (1,0,1), with cameras at ±90 units of the window centre (the `FOLLOW` range) and y = 20/60/110:

| Scenario | Worst face jump | Worst edge/corner jump |
|---|---|---|
| Camera within the window's follow range (45 positions) | **2** in 24 of 45 (300 pairs), e.g. level-2 node (0,0,−1) against level-0 node (0,0,0) | 2 |
| Camera 700 units from the window (window lagging a fast flight) | **3** (73 pairs) | 3 |
| Pure distance (window far away) | 1 | **2** |
| Moving camera, hysteresis fed back, 400 steps | 1 | not measured |

**So `select` does not guarantee neighbours within one level.** The skirt's 3-cell sizing, which assumes "a neighbour one level coarser", is already too short at the window's edges. Transition cells would have no valid case there. Even pure distance leaves edge and corner neighbours two levels apart, because edge balance would need `SPLIT` ≥ √2.

The generator causes the second problem. Transvoxel's watertightness rests on three conditions. Both tables must resolve ambiguous faces the same way. The fine face samples must equal, bit for bit, the ones the fine neighbour meshed. And coarse samples must have **the same sign** as fine samples at the coincident points, since the half-resolution corners are defined as copies of the fine ones ([godot_voxel issue #60](https://github.com/Zylann/godot_voxel/issues/60)). Atlas's ramp rescale `density_from_distance(distance / step)` keeps the sign, so it is harmless. Other parts of the generator break the third condition:

- **Tunnels.** They are dropped above step 2 (`crates/world/src/generator.rs:65`, `:706`).
- **Deep caves.** Caverns, tunnels and crawlways exist only at step 1 (`generator.rs:76`, `:830`, `:903–906`). (The gates were removed 2026-12-14: every cave kind is carved at every step.)
- **Formations.** Stalactites and stalagmites are added only at step 1 (until 2026-12-14).
- **Saved chunks.** Coarse nodes lay only the edited samples of saved chunks.

Every level-0/level-1 face that a deep cave crosses therefore has a hole on one side and rock on the other. Even a perfect seam must cap that hole at the face. The "slab across a cave mouth" is in part the correct appearance of a coarse level with no cave. Making it invisible is a selection problem. Today the cave walk's `hot` set only stops nodes from becoming solid stand-ins (`src/terrain/stream.rs:773`), and `select` ignores it.

Lengyel's tables also use the opposite convention from atlas. They set a case bit for an inside corner and keep inside corners apart, while atlas sets the bit for an empty corner and keeps empty corners apart ([Transvoxel.cpp](https://github.com/EricLengyel/Transvoxel/blob/main/Transvoxel.cpp), parsed). Fed atlas's bits, Lengyel's tables should reproduce atlas's separation rule with every triangle wound backwards. That has not been verified for all 211 inverted cases, so it must be proven exhaustively before any rendering work starts.

## Recommendation and implementation outline for atlas

| Rank | Option | What it fixes | Cost | Verdict |
|---|---|---|---|---|
| 1 | **2:1 balanced `select` + Transvoxel transition strips built by the coarse node** (Lengyel orientation, atlas-convention table), with a sign-consistent face sheet. Phase 1: zero-width strips as separate parts. Phase 2: secondary positions in the vertex shader | Cracks closed by real geometry that follows the fine contour; no curtains; no slabs except true caps | Large: table validation, balance pass, strip builder, ~17% extra samples per active face, optional shader work | **Do it** |
| 2 | **Interim:** finish the uncommitted same-level skirt hiding, add the balance pass, drape the in-plane curtain to the face plane's solid cells, drop the 0.75-cell floor and 4× extension, and keep cave-walk-hot nodes at level 0 | Most slabs (same-level faces, over-long curtains, caves crossing the level-0 boundary in view) | Small to medium | Do first; it is also rank 1's fallback |
| 3 | Westermann coarse-side re-fan | Same as rank 1 | Same prerequisites plus a new table | Only if the Transvoxel table fails validation |
| 4 | Switch to DC or surface nets | Nothing seam-related | Mesher, culling and tests rewritten; still needs seams | Reject |
| 5 | Overlap, geomorph or crossfade | Popping, not cracks | Overdraw, z-fighting, shadow self-shadowing | Reject for seams |

### LOD selection: make balance a guarantee, then test it

There are two ways to fix the forced window split at `lod.rs:285`. The simplest replaces "touches the window" with distance to the window box: split if `min(d_camera, d_window_box) < reach`. That stays 1-Lipschitz, so face balance follows from the argument above. The more general fix adds a post-pass after `visit`. It splits any leaf with a face, edge or corner neighbour two or more levels finer, repeating finest-first until nothing changes, and adds the new splits to `Selection::split` so hysteresis sees them. The post-pass also covers the `hot` cave set, which should then force reached cave nodes and a ring around them to level 0, so cave mouths in view never meet a cave-less node. Edge and corner balance is cheaper than raising `SPLIT`, and it removes the level L/L−2 edge configuration in which two transition strips with different full-resolution spacings meet along a line. Kazhdan measured restricted octrees at "20% more vertices" and roughly double the nodes in curvature-adaptive trees ([Kazhdan et al. 2007](https://hhoppe.com/unconstrainediso.pdf)). Distance-driven trees should cost far less, but measure it. `swap` shows mixed old and new nodes during transitions, so the shown set can briefly violate balance even when the wanted set doesn't. Per face, the runtime state therefore needs three values: same level (draw nothing), one level finer with a strip built (draw the strip), or anything else (draw the draped skirt). The uncommitted `TerrainLod::meets` / `update_skirts` machinery is the right place to hold that state.

### Mesher: a 2D sweep per active face, validated exhaustively

Add a `crates/mesh/src/transition.rs` module next to `skirt.rs`. Its input is a coarse node's buffer plus a **face sheet**: 121×121 fine samples on the face plane, with one fine layer on each side for central-difference gradients that match the fine neighbour's normals. The sweep covers 60×60 face cells. Each cell reads 9 fine signs (an early-out when all agree) and emits Lengyel's triangulation with winding reversed for atlas's convention. Full-resolution vertices use `crossing_t` on fine samples, so they are bit-identical to the fine node's boundary vertices. Half-resolution vertices use the coarse node's own samples, so they match its regular mesh. Only signs must agree at the corners, not values. Before any rendering work, write the exhaustive test. For all 512 cases, mesh a 2×2×1 fine block and a coarse cell with its strip, then assert that the union is closed (every edge shared by two triangles, matched by position as `open_edges` does) and consistently wound under atlas's own regular table. If any case fails, generate the transition table from atlas's ambiguity rule instead of using Lengyel's. A cinevva implementer warns that the transition-cell vertex numbering differs from regular marching cubes and causes bugs, and recommends validating one face at a time ([cinevva part 09](https://app.cinevva.com/blog/2026-02-25-open-world-browser-part-09-transvoxel-first-cut.html)).

**Phase 1** is an option synthesised from the sources, not one they describe: zero-width strips (w = 0). In that limit the strip lies flat in the face plane and fills exactly the symmetric difference S_f Δ S_c. In effect it is a perfect draped skirt: it never spans empty space and never protrudes. The coarse node's regular mesh does not change at all, so strips can be separate parts built and toggled per face, with no shader or prepass changes. The costs are visible vertical micro-steps of up to about one coarse cell, and possibly coplanar folded triangles. Both need checking on screenshots before the approach is trusted. Flat-shaded stone patches will read as vertical facets, so give strip triangles smooth gradient normals.

**Phase 2** adds Lengyel's secondary positions. Boundary-cell vertices move by the tangent-projected Δ, using godot_voxel's per-axis formula and clamp, so the strip gets a real width and the steps become slopes.

### Node building: generate the face sheet, keep signs consistent

Use the coarse-side orientation. The generator is pure and edits live in the `EditStore`, so a coarse node can generate its face sheet at the fine neighbour's step through the same `node_buffer` / `Overlay::lay_over_step` path, without waiting for the neighbour. The sheet is about 3 × 121² ≈ 44 k samples per active face, against 262 k for the node buffer, or roughly **17% per face** (an estimate, not measured). Build strips at node-build time for faces whose *wanted* neighbour is finer. When a neighbour changes level later, run a small seam job per (node, face) on the async pool, and draw the draped skirt until it lands. Edits must mark the strips of coarse neighbours stale as well as their nodes; `TerrainLod::edited` already marks coarse nodes stale. For sign consistency, overwrite the coarse buffer's face-plane samples wherever their sign disagrees with the subsampled sheet, before meshing. That is where deep caves, formations and saved chunks enter the coarse face. A same-level node that touches the fine region only along an edge must apply the same override on that shared line, or a crack one cell wide opens at the fine region's edges. No source available here explains how Lengyel handles this diagonal case, so it is the main implementation risk. Write a test for it, and keep the draped skirt as a fallback on those edges until the test passes. Sky light per vertex (`light_at`) for strip vertices on the full-resolution face should come from the fine side's light at those samples, or the seam will show a lighting step.

### Vertex format, shaders and entities

Phase 1 needs no format change: strips use the existing 24-byte packed vertex (`src/render/terrain/material.rs:40–80`). Phase 2 needs per-vertex border data: a Snorm8x3 secondary offset plus a mask word, about **4–8 extra bytes** per vertex. It also needs a per-node 6-bit transition mask. `MeshTag` is the natural carrier: terrain parts don't use it, while trees already do for crossfades. Terrain currently specialises only the main-pass vertex shader (`material.rs:108`). Vertex displacement therefore requires a custom terrain `prepass_vertex_shader`, as `src/render/foliage/trees.rs:452` already does, so that depth, shadows and colour agree. Flat-shaded triangles take their normal from `dpdx`/`dpdy` after displacement, which is correct. Displaced vertices can leave the node box by up to w along a tangent axis, so pad each part's `Aabb` and `CullData::bounds` by a quarter coarse cell.

Toggling by `MeshTag` and shader also keeps strips out of the components that culling owns. The uncommitted skirt code toggles child `Visibility` on `NO_SPACE` skirt parts. That works today only because culling writes `Visibility` solely to `dark` parts that have a space (`src/terrain/stream.rs:1547`, `:1555–1564`). It is an implicit contract that CLAUDE.md asks new drawing to avoid, so document it, or move the toggle into the shader. Strip parts should stay `NO_SPACE`, so the cave walk never hides a seam that closes a visible crack, and on/off culling screenshots must stay identical (`image_diff`).

### What to measure

There are two correctness gates. First, a property test that `select` (and the post-pass) never yields neighbours more than one level apart across faces, edges and corners, over many cameras, window placements, lagging windows and hysteresis sequences. The deleted probe is a template. Second, the 512-case closure test, plus `skirts_close_the_seams_between_levels` extended into a seam test with no skirts, run on a cave-heavy and an overhang-heavy box.

For cost, measure:

- leaf count and drawn triangles before and after balancing;
- per-node build milliseconds under new `span!`s (`node: sheet`, `node: transition`) against the current `node: skirts`;
- strip triangles against the two-sided skirt triangles they replace;
- vertex memory if Phase 2 lands;
- GPU frame time with `scripts/perf.py` on the spike flight. The GPU is fragment-bound, so removing two-sided curtains may be a net win.

For visuals, take before/after screenshots at fixed `ATLAS_VIEW`s on cave mouths, overhangs and window-edge slopes; run `ATLAS_FRAMES` sequences across level swaps through `pops`; and compare Phase 1 with Phase 2 to decide whether the micro-steps justify the shader work.

## Conclusion

The research reframes the bug. Atlas's slabs have three sources: skirts that are too long, skirts on faces that need none, and caves that exist on only one side of a level boundary. Transition cells fix only the first two. The third is a property of the generator and of `select`, and no meshing technique can repair a cave that one level does not contain. The work therefore splits in three: make selection balanced and cave-aware, make face samples sign-consistent across levels, then mesh the seam exactly. Balance is the prerequisite that is cheapest to get wrong. It is missing today, and it also explains why 3-cell skirts sometimes leave cracks at the window's edge.

The zero-width strip is the most useful bridge between the current code and the textbook answer. It uses Transvoxel's topology without its vertex-shader machinery, leaves the coarse mesh untouched, and reuses the per-face toggle the uncommitted work already introduces. If its micro-steps prove invisible at `SPLIT` = 1 (18–27 px per triangle), atlas gets correct seams without changing the vertex format at all.
