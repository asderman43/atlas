# Transvoxel and transition cells: closing marching-cubes seams between LOD steps

Scope: how Lengyel's transition cells are built, what they assume, where they break, and what they cost. Written for someone adding them to an existing flying-edges marching-cubes mesher. Sources read directly for this note: Lengyel's MIT-licensed tables (`Transvoxel.cpp`, fetched and parsed), Zylann's godot_voxel source (`transvoxel.cpp`, `voxel_mesher_transvoxel.cpp`, the LOD update task) and its docs, the Rust `transvoxel` 2.0.0 crate source, godot_voxel issue #60 and transvoxel.org.

**Access limit.** I could not read the thesis PDF (`transvoxel.org/Lengyel-VoxelTerrain.pdf`). The server's mod_security answered our automated fetch with HTTP 406, and getting past that block was not allowed. The JCGT article (DOI 10.1080/2151237X.2011.563682) is paywalled. Thesis content below comes only from passages that implementers quote verbatim with section and figure numbers (Zylann's code comments say they are "quotes from the Transvoxel paper") and from the comments in Lengyel's own tables. Anything taken from memory of the thesis is marked unverified.

## Q1. How transition cells are built: the 9-sample face, the 13-sample cell, 512 cases in 73 classes, cell shrinking and secondary positions, and per-face enabling at runtime

### Takeaway
A transition cell is a thin slab between a coarse block's regular cells and a face that borders a block twice as fine.
- **Samples.** One side is a full-resolution face of 3×3 = 9 samples, numbered 0–8. The other side is a half-resolution face of 4 samples, numbered 9–C, which are copies of the values of corner samples 0, 2, 6 and 8. That makes 13 sample slots but only 9 independent signs: 2^9 = 512 cases, which fall into 73 equivalence classes. Lengyel's table merges these further into 56 triangulation records, plus a winding-flip bit.
- **Making room.** The coarse block's boundary cells get "secondary" vertex positions. Each boundary vertex is offset by Δ, projected onto its tangent plane: p' = p + (I − nnᵀ)Δ. This shrinks the boundary cells and leaves room for one to three transition cells, depending on whether the cell sits on a face, an edge or a corner of the block.
- **Toggling.** You can rebuild a block when its neighbours change. Or you can bake all six transition meshes plus the secondary positions into the vertex data and pick per face in the vertex shader from a 6-bit "transition mask" uniform. godot_voxel does the latter.

### Cited Findings
- Transition cells are inserted between regular cells along a boundary where one resolution meets data sampled at exactly half that resolution, and are filled with triangles that close seams, cracks and holes. Considering every combination on both sides would mean about 1.2 million cases. Considering only the nine high-resolution samples leaves 512 cases, in 73 equivalence classes. Each cell needs only local voxel data, which allows fast retriangulation under real-time edits. Lengyel invented the algorithm in 2009 for the C4 Engine. Transvoxel.org states: "The Transvoxel Algorithm is free of patent claims." — [transvoxel.org](https://transvoxel.org/)
- Primary references: Lengyel, "Voxel-Based Terrain for Real-Time Virtual Simulations", PhD diss., UC Davis, 2010; and Lengyel, "Transition Cells for Dynamic Multiresolution Marching Cubes", *JGGGT* 15(2), 2010, DOI 10.1080/2151237X.2011.563682. — [transvoxel.org](https://transvoxel.org/)
- The tables live on GitHub under the MIT License, © 2009 Eric Lengyel. Transvoxel.org says they "are not easy to generate", which is why Lengyel publishes them. — [EricLengyel/Transvoxel](https://github.com/EricLengyel/Transvoxel), [LICENSE](https://github.com/EricLengyel/Transvoxel/blob/main/LICENSE), [transvoxel.org](https://transvoxel.org/)
- What the tables contain, from the comments in `Transvoxel.cpp`:
  - `regularCellClass[256]`: the regular cells use a "modified Marching Cubes" with 18 equivalence classes, stored as 16 because "a couple of them use the same exact triangulations, just with different vertex locations" (thesis §3.2).
  - `regularVertexData[256][12]`: the low byte holds the edge's two endpoint indices; the high byte holds the vertex-reuse code (thesis §3.3, Fig. 3.8).
  - `transitionCellClass[512]`: maps a 9-bit case to a class 0–55. "Even though there are 73 equivalence classes in the Transvoxel Algorithm, several of them use the same exact triangulations, just with different vertex locations." The high bit is set when "the inverse state of the voxel data maps to the equivalence class, meaning that the winding order of each triangle should be reversed."
  - `transitionCellData[56]`: triangulations (thesis §4.3).
  - `transitionCornerData[13]`: corner reuse data (thesis Fig. 4.18).
  - `transitionVertexData[512][12]`: edge endpoints in the low byte and reuse data in the high byte (thesis §4.5, Figs. 4.16 and 4.17).

  — [Transvoxel.cpp](https://github.com/EricLengyel/Transvoxel/blob/main/Transvoxel.cpp)
- Measured from the tables (I parsed `Transvoxel.cpp`):
  - A transition cell has at most 12 vertices and 12 triangles (class `0xCC`).
  - Over all 512 cases, the triangle counts are: 0 → 2 cases, 1 → 8, 2 → 18, 3 → 52, 4 → 99, 5 → 112, 6 → 110, 7 → 76, 8 → 26, 9 → 8, 12 → 1. The unweighted mean is 5.16 triangles.
  - 211 of the 512 cases carry the winding-flip bit.
  - Regular cells have at most 5 triangles.

  — [Transvoxel.cpp](https://github.com/EricLengyel/Transvoxel/blob/main/Transvoxel.cpp) (my count)
- Sample layout as implemented by godot_voxel: full-resolution samples 0–8 in a 3×3 grid (`6-7-8 / 3-4-5 / 0-1-2`), and half-resolution samples 9–C at the corners of the opposite face. The code says "Half-resolution samples 9..C: they are the same", meaning 9 = 0, A = 2, B = 6, C = 8; the code sets `cell_positions[0x9..0xC]` and `cell_gradients[0x9..0xC]` from 0, 2, 6 and 8. It also notes that "the case code here is not ordered the same as the sampling order (as per Transvoxel paper) due to how lookup tables were made". — [godot_voxel transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/transvoxel.cpp)
- A blog by another implementer warns that the transition cell's "vertex numbering scheme is different from regular MC cells, which is a common source of implementation bugs". It also recommends validating one face, such as +X, at a time. — [cinevva blog, part 09](https://app.cinevva.com/blog/2026-02-25-open-world-browser-part-09-transvoxel-first-cut.html)
- Vertex reuse inside a transition face is driven by a nibble in `transitionVertexData`. The comments quote the thesis: "The bit values 1 and 2 in this nibble indicate that we must subtract one from the x or y coordinate, respectively, and these two bits are never simultaneously set. The bit value 4 indicates that a new vertex is to be created on an interior edge where it cannot be reused, and the bit value 8 indicates that a new vertex is to be created on a maximal edge where it can be reused." The vertex position uses an 8-bit fraction, "one of 257 possible positions along the edge". — [godot_voxel transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/transvoxel.cpp)
- **Shrinking the regular cells (thesis wording, quoted in code):** "Secondary vertex positions can be calculated by linearly transforming positions inside boundary cells so that the full-size cell is scaled to a smaller size that allows space for between one and three transition cells, as necessary, depending on the location with respect to the edges and corners of the entire block. This can be accomplished by computing offsets (Δx, Δy, Δz) for the coordinates (x, y, z) in any boundary cell." — [godot_voxel transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/transvoxel.cpp)
- **The offset formula as implemented**, per axis, with p the position in LOD-0 units, k the LOD and s the block size in cells:
  - In the minimum cell (p < 2^k): Δ = (1 − 2^−k·p)·w_k.
  - In the maximum cell (p > 2^k·(s−1)): Δ = (s − 1 − 2^−k·p)·w_k.
  - Elsewhere: Δ = 0.
  - w_k = `TRANSITION_CELL_SCALE`·2^k with `TRANSITION_CELL_SCALE = 0.25`, commented "2 ^ (lod − 2), if scale is 0.25".

  So a vertex on the block face moves inward by a quarter cell, and a vertex on the inner side of the boundary cell does not move. The offset is then projected onto the tangent plane with the matrix [[1−nx², −nx·ny, −nx·nz], [−nx·ny, 1−ny², −ny·nz], [−nx·nz, −ny·nz, 1−nz²]]·Δ. godot_voxel also clamps Δ to ±2^k, because "At very low LOD levels, error can be high and make secondary positions shoot very far. Saw this happen around LOD 8." — [godot_voxel transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/transvoxel.cpp)
- **A simpler alternative shrink, in the Rust crate.** Grid points (not vertices) on a transition face move inward by `shrink_factor()`·cell_size, 0.15 by default ("What portion of a cell space is reserved for placing transition cells (ex/typically 0.15)"). Vertices then interpolate along the moved edges. `can_shrink` refuses to move a grid point that lies on any face that is *not* a transition side: "Do not shrink grid point (in any direction) if it's close to a face where the other block is rendered at the same (or lower) level of details". — [transvoxel crate src/structs/block.rs, src/traits/coordinate.rs](https://docs.rs/crate/transvoxel/2.0.0/source/src/structs/block.rs)
- **Runtime enabling in godot_voxel:**
  - The engine sets a per-block uniform `u_transition_mask` (bits −X, +X, −Y, +Y, −Z, +Z): "A bit is set when that side has a lower-resolution neighbor."
  - Each vertex carries `CUSTOM0`. `.xyz` is the secondary position. `.a` holds an int (read with `floatBitsToInt`): bits 0–5 are `cell_border_mask`, bits 8–13 `vertex_border_mask`, and bits 16–23 a flag for which transition face the vertex belongs to.
  - The shader moves a vertex if `transition_mask & cell_border_mask` is nonzero, unless the vertex lies on a side with no coarser neighbour: `t *= float((vertex_border_mask & ~transition_mask) == 0)`. The position is `mix(vertex_pos, secondary_position, t)`.
  - Transition-mesh vertices of inactive faces are collapsed to the origin (`pos *= transition_cull`), so their triangles become degenerate.

  The code comments say: "This is an alternative to rendering them separately, which has less draw calls and less mesh resources to create in Godot. Ideally I would tweak the index buffer like LOD does but Godot does not expose anything to use it that way." — [voxel-tools docs: Smooth terrains](https://voxel-tools.readthedocs.io/en/latest/smooth_terrain/), [smooth_terrain.md source](https://github.com/Zylann/godot_voxel/blob/master/doc/source/smooth_terrain.md)
- godot_voxel builds all six transition meshes whenever the block has a LOD hint, and appends them to the regular mesh's arrays: "We combine transition meshes with the regular mesh, because it results in less draw calls than if they were separate. This only requires a vertex shader trick to discard them when neighbors change." — [voxel_mesher_transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/voxel_mesher_transvoxel.cpp)
- In godot_voxel, a change of transition mask is applied as a uniform update with no remesh: the LOD task queues `mesh_blocks_to_update_transitions`, and the block calls `set_transition_mask`. The terrain can also crossfade a block whose mask changed (the `_lod_fade_duration` path). — [voxel_lod_terrain_update_task.cpp](https://github.com/Zylann/godot_voxel/blob/master/terrain/variable_lod/voxel_lod_terrain_update_task.cpp), [voxel_lod_terrain.cpp](https://github.com/Zylann/godot_voxel/blob/master/terrain/variable_lod/voxel_lod_terrain.cpp)
- The Rust crate cannot toggle faces: "it is not possible to 'flip' a transition face status on a block" without re-extracting it, so changing one block's resolution can force its neighbours to be regenerated. — [transvoxel crate docs](https://docs.rs/transvoxel/latest/transvoxel/)

### Inferences
- The secondary-position step is what keeps the coarse block's own shape: moving a vertex within its tangent plane slides it along the surface rather than off it. The transition cell then fills the strip [0, w_k] next to the face. Its full-resolution side lies exactly on the block face, meeting the finer neighbour. Its half-resolution side meets the shrunk boundary cells, whose face vertices now sit at depth w_k.
- In a flying-edges mesher the transition pass is a separate 2D sweep per active face: 60×60 coarse face cells, each reading 9 fine samples on the face plane plus that cell's 4 coarse corners. It does not touch the 3D slab walk. The regular pass needs only one change: vertices in the outermost cell layer also emit a secondary position, or carry a delta and border masks.
- Since |Δ| ≤ w_k ≤ one cell, the secondary position can be stored as a small delta. For example, a Snorm8×3 delta in units of 2^k cells next to the existing 24-byte packed vertex, plus 6 + 6 + 3 mask bits. That costs about 4–8 bytes per vertex, and only boundary-layer vertices need nonzero values. I have not checked this against an implementation.
- Atlas already uses a per-entity `MeshTag` for the tree crossfade. That fits the godot_voxel scheme: a per-entity integer read in the vertex stage could carry the 6-bit transition mask. Only the tag changes when a neighbour's level changes. Atlas's CLAUDE.md reserves child `Visibility` and `RenderLayers` for culling, so toggling transition meshes as separate child entities by visibility would conflict with the culling. A shader mask avoids that.

### Gaps
- I could not confirm Lengyel's own value of w_k, or whether the thesis applies Δ per axis only for faces that carry a transition. Zylann's 0.25·2^k is a comment-documented implementation choice, and the Rust crate uses 0.15. My recollection that the thesis gives w(k) = 2^(k−2) is unverified.
- Whether C4 stores both positions per vertex and selects them in the shader, as godot_voxel does, is not verified.
- I found no source that explains how the 73 classes collapse to 56 records beyond the table comment.

## Q2. Requirements: is a restricted (2:1) octree needed? What happens at block edges and corners? Which side builds the transition?

### Takeaway
Yes. Transition cells handle exactly a 2:1 resolution step across a face, so neighbouring blocks may differ by at most one level, and the LOD selection must enforce that.
- **Who builds.** In Lengyel's formulation the coarser block builds the transition cells on its faces that touch finer blocks. godot_voxel reverses this and builds them in the finer block, because the half-resolution samples there are "free" as subsamples of its own data.
- **Edges and corners.** One block's own edges and corners are handled by shrinking its boundary cells along every active axis ("one to three transition cells"). Faces with no coarser neighbour are not shrunk.
- **Gap.** No source I could read explains what happens where the fine region meets the coarse one only along an edge or at a corner (diagonal neighbours). That case needs testing.

### Cited Findings
- Adjacent rendered blocks must "either share a resolution or differ by a factor of two", and the low-resolution block needs a transition face toward the high-resolution one. — [transvoxel crate docs](https://docs.rs/transvoxel/latest/transvoxel/)
- Transvoxel.org frames the algorithm only for a boundary between one resolution and "exactly half that resolution". — [transvoxel.org](https://transvoxel.org/)
- The transition sides are those to "be rendered at higher resolution" (`extract_from_field` docs in `extraction.rs`). The crate's transition cells read the low-resolution face from the block's own regular grid points (`transition_grid_point_on_low_res_face`) and the high-resolution face from the neighbour's data (`transition_grid_point_on_high_res_face`). — [transvoxel crate source](https://docs.rs/crate/transvoxel/2.0.0/source/src/implementation/algorithm.rs)
- godot_voxel reverses the orientation: "Instead of making transition meshes go from low-res blocks to high-res blocks, I do the opposite, going from high-res to low-res. It's easier because half-res voxels are available for free, if we compute the transition meshes right after the regular mesh, with the same voxel data. TODO One issue with this change however, is a 'bump' of mesh density which can be noticeable." In that orientation the half-resolution side lies on the block face and is never moved ("we make the mask 0 so that the vertex is never moved"). Only the full-resolution side moves inward to meet the shrunk regular mesh. — [godot_voxel transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/transvoxel.cpp)
- godot_voxel computes the transition mask only against the next coarser level. Its comment reads: "Based on octree rules, and the fact it must have run before, check neighbor blocks of same LOD: If one is missing or not visible, it means either of the following: the neighbor at lod+1 is visible or not loaded (there must be a transition); the neighbor at lod-1 is visible (no transition)". Also: "We do transitions on higher-resolution blocks. Therefore, lowest-resolution blocks never have transitions." The code assumes a one-level difference and never checks for two. — [voxel_lod_terrain_update_task.cpp](https://github.com/Zylann/godot_voxel/blob/master/terrain/variable_lod/voxel_lod_terrain_update_task.cpp)
- Edge and corner handling inside one block: the boundary cell is scaled "to allow space for between one and three transition cells … depending on the location with respect to the edges and corners of the entire block" (thesis wording quoted in code). — [godot_voxel transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/transvoxel.cpp)
- In both implementations a vertex or grid point that lies on a face without a transition is not displaced in any direction:
  - godot_voxel: `(vertex_border_mask & ~transition_mask) == 0`.
  - Rust crate: `can_shrink`.

  This keeps faces shared with same-level neighbours matching exactly. — [smooth_terrain.md](https://github.com/Zylann/godot_voxel/blob/master/doc/source/smooth_terrain.md), [transvoxel crate block.rs](https://docs.rs/crate/transvoxel/2.0.0/source/src/structs/block.rs)
- An implementer lists "mixed LOD corners" among the bugs they hit, for a later post. The post I read does not describe them. — [cinevva blog, part 09](https://app.cinevva.com/blog/2026-02-25-open-world-browser-part-09-transvoxel-first-cut.html)
- A search snippet attributes to Lengyel, on gamedev.net, that the algorithm needs no multiple octrees and that he uses a single octree whose LOD block sizes are integer multiples of each other. I could not open the thread (HTTP 403 and a DNS failure), so this is unverified. — [gamedev.net thread 708711](https://gamedev.net/forums/topic/708711-required-to-use-multiple-octrees-for-transvoxels/)

### Inferences
- **Atlas does not appear to enforce 2:1 balance.**
  - `lod::select` splits by distance (`SPLIT` = 1.0, `MERGE` = 1.25). On top of that, it always splits nodes touching the window to level 0.
  - Grepping `crates/world/src/lod.rs` and `docs/design/world-and-lod.md` for balance or one-level constraints found nothing. The skirt design note itself assumes "a neighbour one level coarser strays up to 2 of this chunk's cells".
  - Forcing level 0 at the window could put a level-0 node next to a level-2-or-coarser node at the window edge.
  - Transition cells would need a balancing pass in `select`: split any wanted node whose face neighbour is more than one level finer, repeated to a fixed point. `swap`'s overlap rules would have to respect that during transitions too.

  (Local files: /home/toth/projects/atlas/crates/world/src/lod.rs, /home/toth/projects/atlas/docs/world-and-lod.md)
- **The diagonal-neighbour case, my reasoning, untested.** Take a coarse block C with a fine neighbour across its −X face, and a same-level neighbour D across its −Y face. Suppose D's own −X neighbour is coarse. Along the edge line both faces share, C's transition cell side face, lying in D's plane, has a vertex at the fine midpoint of the edge and a coarse vertex displaced to depth w. D's regular cell meets the same plane with an unshrunk coarse contour. Those polylines differ, which risks a sliver crack in [0, w].
  - Possible fixes: balance the octree across edges and corners as well as faces, so that edge-adjacent fine regions also make D transition; or handle the edge strip specially.
  - Lengyel's thesis may address this, but I could not verify it.
- **Choosing which side builds, for Atlas:**
  - Lengyel's orientation, where the coarse node builds, needs fine samples on the coarse node's faces. Atlas's generator is a pure function of world position and edits sit in the `EditStore`, so the coarse node can generate that 121×121 face sheet at step 2^(L−1) on its own. Those values equal the fine neighbour's boundary samples as long as the fine neighbour was filled the same way.
  - godot_voxel's orientation, where the fine node builds, requires the coarse node's samples to be exactly the fine samples subsampled. Atlas does not have that (see Q3).

  Lengyel's orientation therefore fits Atlas better.

### Gaps
- No primary source available to me states Lengyel's own rule for edge and corner neighbours, or whether the octree must be balanced across edges and corners as well as faces.
- I did not check how C4 or Voxel Plugin enforce balance.

## Q3. Correctness on caves, overhangs, thin features and arbitrary topology. Known failure cases.

### Takeaway
Transition cells are real marching-cubes-style cells. They make closed, consistently wound surfaces of any topology that agree with both neighbours' face contours, so they put no curtains or slabs across cave mouths or overhangs. Watertightness rests on three conditions:
1. The transition table and the regular table resolve ambiguous faces the same way.
2. The fine samples on the shared face are bit-for-bit the ones the fine neighbour meshed.
3. At the four coincident corners, the coarse samples have the same sign as the fine samples.

Atlas's coarse nodes break condition 3 for step-1-only features such as stalactites, and possibly for density rescaling. Lengyel's table also resolves ambiguity with the opposite solid/empty convention to Atlas's mesher. Remaining visual artefacts are small steps and shading discontinuities at seams.

### Cited Findings
- **Sign convention.** In the reference implementations a case bit is set for an *inside* sample:
  - Rust crate: "Values over the threshold are considered inside the volume"; `regular_cell_case` and `transition_cell_case` set the bit when `inside`.
  - godot_voxel: "SDF values considered negative have a sign bit of 1"; negative SDF means matter.

  — [transvoxel crate source](https://docs.rs/crate/transvoxel/2.0.0/source/src/implementation/algorithm.rs), [godot_voxel transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/transvoxel.cpp)
- **Lengyel's regular table keeps "set" (inside) corners apart.** I parsed `regularCellClass`:
  - Case 9 (corners 0 and 3, diagonal on one face) maps to class 2, with 6 vertices and 2 triangles: two separate corner caps.
  - Its complement, case 246 (only corners 0 and 3 clear), maps to class 13, with 6 vertices and 4 triangles: one joined band.
  - The body diagonal, case 129, is also separated.

  — [Transvoxel.cpp](https://github.com/EricLengyel/Transvoxel/blob/main/Transvoxel.cpp) (my analysis)
- The modified MC has 18 classes, not 15: the table comment says "Even though there are 18 equivalence classes in our modified Marching Cubes algorithm…". The transition table does use inversion symmetry, with a winding flip, in 211 of the 512 cases. — [Transvoxel.cpp](https://github.com/EricLengyel/Transvoxel/blob/main/Transvoxel.cpp)
- **Data assumption.** "Transvoxel assumes we obtain a lower LOD by skipping half voxels in the grid" (Zylann). Filtered downsampling, such as a linear filter, is rejected. With a separately generated or filtered coarse grid, Zylann writes: "When the paper says voxels at the sides of transition cells are equal, this is no longer true either", and "Voxels lying at corners cannot be assumed to have the same values in different LODs", which can produce cracks even with transition meshes. — [godot_voxel issue #60](https://github.com/Zylann/godot_voxel/issues/60)
- **Vertices on coarse edges from finer data.** Phyronnaz suggested in #60 that terrain should never store generated values and should query the generator again, which "allows unaltered values and the binary search Transvoxel proposes": vertices on coarse edges placed by searching the finer data. Zylann tried it on a `transvoxel_binary_search` branch. Far meshes "no longer look blocky", but terracing remained, which he attributed to normals. A comment in his source agrees: "Binary search gives better positional results, but does not improve normals… if we sample low-detail normals, we get a 'blocky' result due to SDF clipping. If we sample high-detail gradients, we get details, but if details are bumpy, we also get noisy results." — [godot_voxel issue #60](https://github.com/Zylann/godot_voxel/issues/60), [godot_voxel transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/transvoxel.cpp)
- **Residual artefacts.** "Transvoxel uses special meshes to stitch blocks of different level of detail. However the seams may still be visible as occasional sharp little steps." The secondary-position shader "smooth[s] this out a bit". — [voxel-tools docs: Smooth terrains](https://voxel-tools.readthedocs.io/en/latest/smooth_terrain/)
- **Degenerate geometry when samples equal the isolevel.** Triangles of zero area appear when corner samples are exactly at the isolevel. A thesis passage quoted in godot_voxel says they "are eliminated after a simple area calculation indicates that they are degenerate". godot_voxel removes them because Jolt physics rejects them. Zylann skips the thesis's reuse of vertices sitting exactly on an endpoint "because of ambiguous cases that makes artifacts appear". The comparison operator must match the case selection, or grid-aligned surfaces vanish. — [godot_voxel transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/transvoxel.cpp)
- Winding: transition triangles must match the main mesh's winding, or back-face culling removes them. Another listed bug is "partial overdraw ghosts". — [cinevva blog, part 09](https://app.cinevva.com/blog/2026-02-25-open-world-browser-part-09-transvoxel-first-cut.html)
- A forum user reported seams in the transition area with Voxel Plugin's "Compute Transitions" option and its noise generator, around 2018. I know this only from a search snippet and have not verified it. — [Unreal forum, Voxel Plugin thread](https://forums.unrealengine.com/t/voxel-plugin/98080?page=10)

### Inferences
- **Ambiguity convention versus Atlas.** Atlas's mesher sets a case bit for an *empty* corner and keeps empty corners apart, so solid joins diagonally. Lengyel's tables set the bit for *inside* and keep inside corners apart.
  - Using Lengyel's tables with Atlas's own bits (set = empty) gives Atlas's separation rule, but every triangle comes out wound backwards. Reverse all winding, with the 0x80 flip still applied on top.
  - The transition cell's faces must agree with Atlas's own regular table, not Lengyel's. Each of the four 2×2 sub-faces of the full-resolution face must give the contour the fine neighbour's flying-edges cells give there. The half-resolution face must give the contour the coarse node's shrunk boundary cells give.
  - The transition table uses inversion in 211 cases, and inverting a case flips how its ambiguous faces resolve. I could not confirm that every inverted class still agrees with the "set apart" rule on all its faces.
  - Recommended exhaustive test before relying on it: for all 512 cases, check closure against the regular cells on both sides with Atlas's table, much like the existing `chunks_mesh_seamlessly` style of check. The alternative is to generate a transition table from Atlas's own rule.
- **Coarse samples versus fine samples in Atlas.** From CLAUDE.md: density is `density_from_distance(distance / step)`; layers under the surface are measured less `step − 1`; stalactites and stalagmites are added "at step 1" only; coarse nodes lay edits with ramps rescaled to their step and lay only the masked samples of saved chunks.
  - Stalactites, and any step-1-only feature, make the sign at coincident points differ between levels. Transition cells assume 9 = 0, A = 2, B = 6, C = 8. If the coarse node's own corner signs differ from the fine signs at those points, the coarse node's shrunk boundary cells and the transition cell's half-resolution face disagree, and holes appear.
  - Fix: build the coarse node so its samples at fine-lattice points agree in sign with the fine field, at least on faces that border a finer level. Or have the transition's half-resolution face and the coarse boundary cells both read one agreed set of corner values.
  - The ramp rescale by step should keep the sign of distance, provided `density_from_distance` is monotone around ISO. It changes crossing positions, not topology. That only matters if both sides of a shared edge are not computed from the same two samples.
- **No more slabs.** The transition mesh lies within one quarter cell (or 0.15 cell) of the face and follows the actual surface, so cave mouths and overhangs crossing a node face get real geometry instead of a curtain. Thin features below the coarse sampling rate still appear on the fine side and vanish on the coarse side. The transition cell interpolates between those two answers inside its thin strip, which can look like a small step or pinch: the "sharp little steps".
- **Exact vertex matching.** Atlas's vertex is a function of its edge's two samples (`crossing_t`). Transition vertices on fine face edges will therefore be bit-identical to the fine neighbour's if both use the same formula on the same samples. Vertices on coarse edges likewise match the coarse node's regular mesh.

### Gaps
- I could not verify the thesis's own statement on table consistency or ambiguity handling. My memory is that Lengyel's regular table deliberately avoids inversion symmetry so faces stay consistent, but that is unverified.
- No source quantifies how often residual steps or cracks appear.

## Q4. Costs: triangles, build work, memory, and remeshing when a neighbour's level changes

### Takeaway
- **Triangles:** at most one strip of transition cells per active face, up to 12 triangles per cell (mean 5.16 over all 512 cases, unweighted), and only in cut cells. Extra triangles are a few per cent of a node's mesh. Skirts add curtains on every open edge of every face.
- **Build work:** a 2D sweep per face, plus fine sampling of the face plane if the coarse node builds.
- **Two policies for neighbour changes.** Rebuild the affected nodes when a neighbour's level changes (Rust crate). Or prebuild all six faces and toggle them in the vertex shader with a per-node mask (godot_voxel). Toggling costs extra vertex data, the secondary position plus masks, and always building all six strips, but neighbour changes become free.

### Cited Findings
- Table bounds: transition cells have at most 12 vertices and 12 triangles, regular cells at most 5 triangles. Across the 512 transition cases the unweighted mean is 5.16 triangles. — [Transvoxel.cpp](https://github.com/EricLengyel/Transvoxel/blob/main/Transvoxel.cpp) (my count)
- Rust crate example: a sphere block gives 103 triangles with no transitions, 131 with a LowX transition, and 103 with HighZ, because the surface does not cross that face. — [transvoxel crate docs](https://docs.rs/transvoxel/latest/transvoxel/)
- godot_voxel always builds the six transition meshes and merges them into the block mesh to save draw calls. Vertices carry `CUSTOM0`, four floats: secondary xyz and an int bitfield. Inactive transition faces become degenerate in the shader. — [voxel_mesher_transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/voxel_mesher_transvoxel.cpp), [smooth_terrain.md](https://github.com/Zylann/godot_voxel/blob/master/doc/source/smooth_terrain.md)
- Without toggling, every block whose transition status flips must be re-extracted, "therefore, changing one block's resolution can force other blocks to be regenerated". The crate warns that the density function can be called many times per voxel without caching, and recommends caching blocks externally so neighbouring extractions can share data. — [transvoxel crate docs](https://docs.rs/transvoxel/latest/transvoxel/)
- A gamedev.net poster reportedly found Transvoxel hard to make fast enough and switched to surface nets. I know this only from a search snippet and could not verify it. — [gamedev.net thread 719387](https://gamedev.net/forums/topic/719387-surface-nets-lod-chunk-structure)

### Inferences
- **Sampling cost for Atlas, if the coarse node builds.** One face needs the 121×121 fine samples on the face plane. Central-difference normals at those samples, matching the fine neighbour's normals, also need one fine layer each side of the face. That is about 3 × 121² ≈ 44 k samples per active face, against 64³ ≈ 262 k for the node buffer: roughly 17% per face.
  - Most coarse nodes with a finer neighbour have one to three active faces.
  - Prebuilding all six faces for shader toggling roughly doubles generation work per node. Prebuilding only faces whose neighbour is currently finer, and rebuilding on changes, avoids that.
  - These are estimates and not measured.
- **Mesh build cost.** 3600 cells per face, most of them rejected by a 9-sample sign check, as godot_voxel's early-out does. That is small next to the 60³ regular walk.
- **Memory with toggling.** About 4–8 extra bytes per vertex, unused except in the boundary layer, or a separate small attribute stream. The transition strips themselves are small.
- **Remesh churn in Atlas.**
  - `swap` already shows a new node only once the old overlapping nodes are gone. Neighbour level changes happen in exactly those swaps.
  - With shader toggling, a level change needs only the neighbours' masks updated in the frame of the swap, through the `MeshTag` or uniform. No remesh is needed, so the `OVERLAP_FRAMES` rule still holds.
  - Without toggling, every swap would queue remeshes of face neighbours, and the old meshes would have to stay drawn until those land.
- **Interaction with culling.** Atlas assigns triangles to spaces by centroid cell (`triangle_spaces`) and splits level-0 parts into pieces. Transition triangles lie within the boundary cell layer and would be assigned like other boundary triangles. The node's `CullData::bounds` stays the same, because the strip lies inside the node box.

### Gaps
- No measured per-chunk timings for Transvoxel transition generation were found in sources I could read.
- I did not find how C4 stores or toggles transitions.

## Q5. Implementations and their notes; flat shading, material blending and per-vertex data

### Takeaway
Three reference points:
- **Lengyel's MIT tables:** authoritative, thesis-referenced comments.
- **godot_voxel:** the most complete open implementation. It builds transitions on the fine side, uses Δ projected on the tangent plane with w = 0.25 cell, and selects per vertex in the shader from `CUSTOM0` and `u_transition_mask`. It carries per-vertex texture data through transition cells.
- **The Rust `transvoxel` crate (v2.0.0):** builds on the coarse side as in the paper, shrinks grid points by 0.15 cell, and has no runtime toggling.

Material blending and flat shading carry over per vertex and per triangle as in the regular cells. Vertex normals on the two faces come from different-resolution gradients, which causes a visible shading seam unless handled.

### Cited Findings
- godot_voxel's transition builder passes texture indices through a `material_processor.on_vertex(index_vertex_a, index_vertex_b, t1)` callback per vertex. Reuse across cells is allowed only if `prev.packed_texture_indices == current_reuse_cell.packed_texture_indices`. In other words, vertices are not shared across cells whose texture palettes differ. — [godot_voxel transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/transvoxel.cpp)
- In godot_voxel's transition cells, normals are the interpolated, normalized central-difference gradients of the edge's endpoints. The half-resolution corners reuse the gradients of full-resolution samples 0, 2, 6 and 8 (`cell_gradients[0x9..0xC]`). — [godot_voxel transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/transvoxel.cpp)
- The Rust crate takes high-resolution-face gradients from fine central differences, except at points on the regular grid, where it uses the block's regular gradient. The code adds: "This might not be correct, and we might want to only use high-res steps for the gradients, even for voxels at the corners of the face (to better match normals with the neighbouring block)". — [transvoxel crate algorithm.rs](https://docs.rs/crate/transvoxel/2.0.0/source/src/implementation/algorithm.rs)
- The Rust crate exposes `extract_from_field(&density, FieldCaching, block, transition_sides, threshold, builder)`, `Block::new(base, size, subdivisions)`, a `TransitionSide` flag set (`LowX…HighZ`) and a `MeshBuilder` trait; there is a Bevy example. — [transvoxel crate docs](https://docs.rs/transvoxel/latest/transvoxel/)
- godot_voxel's meshoptimizer simplification of transvoxel meshes has a "crucial for chunk borders" note, and the source says simplifying with voxel texturing "will decrease quality a lot". — [voxel_mesher_transvoxel.cpp](https://github.com/Zylann/godot_voxel/blob/master/meshers/transvoxel/voxel_mesher_transvoxel.cpp)
- Voxel Plugin (Phyronnaz) has a "Compute Transitions" option for marching cubes, known only from a forum snippet, and its authors later reportedly moved to surface nets, also only from a forum snippet. Neither is verified. — [Unreal forum](https://forums.unrealengine.com/t/voxel-plugin/98080?page=10), [gamedev.net 719387](https://gamedev.net/forums/topic/719387-surface-nets-lod-chunk-structure)

### Inferences
- **Flat shading (Atlas: stone and deep stone).** Atlas flat-shades per triangle when all three corners are flat-shaded materials, and takes the face normal from `dpdx`/`dpdy` in the shader. That carries straight over to transition triangles.
  - With secondary positions applied in the vertex shader, the derivative normal is computed after the move, which is correct.
  - Vertex-shader displacement also means the depth and shadow prepasses must apply the same move. Atlas's terrain prepasses currently use Bevy's own shader, so they would need a custom prepass vertex stage, as `trees.wgsl` already has. Otherwise depth will not match colour at seams.
- **Smooth normals.** At the full-resolution face, transition vertices should use the same fine gradient the fine neighbour used, which needs the fine off-face samples. At the half-resolution face they should use the coarse node's gradient. The remaining shading change sits inside the thin strip and is inherent to the method; Zylann's terracing remark points the same way.
- **Material weights.** One-hot weights of the solid end per edge vertex work unchanged on transition edges, because each vertex is still on one edge between two samples. On the full-resolution face, the material must come from the fine samples, as on the fine side, so seam colours match.
- **Sky light.** Atlas's per-vertex sky light (normal w) is computed per node buffer. Transition vertices on the full-resolution face would need light values matching the fine neighbour's at those samples, or the seam shows a lighting step. I did not find this covered in any source.
- **Skirts can mostly go.** With transitions on every coarse face that touches a finer node, plus 2:1 balancing, no curtains are needed. The only remaining candidates are the diagonal edge and corner case (Q2), unless it is solved, and frames where a neighbour isn't built yet. Atlas's swap rules already keep old nodes until replacements are built.

### Gaps
- I did not read Voxel Plugin source; its current mesher is not open in the form I could check.
- The thesis's chapter on texturing and materials for transition cells (my recollection: chapter 5) could not be checked.
- Other Rust implementations beyond the `transvoxel` crate were not surveyed.
