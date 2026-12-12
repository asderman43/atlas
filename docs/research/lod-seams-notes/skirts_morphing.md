# Skirts, geomorphing, CDLOD morphing, stitching and overlap as LOD seam fixes, and how they fare on volumetric (3D isosurface) terrain

Context for the reader: Atlas meshes 64³ marching-cubes buffers at step 2^L in an octree. Every face of every chunk gets skirts hung from each open edge: a curtain down the vertex normal, plus one in the plane of each nearby chunk face. Where a cave or overhang crosses a chunk face, the in-plane curtains show as flat slabs across the cave mouth. The question is whether skirts can be made correct for 3D terrain or should be replaced.

Source-access notes: Ulrich's 2002 course notes PDF (tulrich.com/geekstuff/sig-notes.pdf) downloaded, but its fonts are broken and no text came out. The mirror (masters.donntu.ru) returned 403. Ulrich is therefore cited from his SIGGRAPH 2002 slide pages, which are readable HTML. Lengyel's thesis PDF on transvoxel.org was blocked to automated fetches (HTTP 406), and I did not get around the block. His thesis claims are listed under Gaps, not cited. The Proven Lands dev log (moddb) returned 403 and is known only from a search snippet.

## 1. The classic heightfield techniques: Ulrich's chunked-LOD skirts, Strugar's CDLOD morphing, de Boer's geomipmapping stitching, and morphing on volumes

### Takeaway
All three were designed for heightfields. Ulrich's skirts work because "down" is always into the ground and a chunk can size its own skirt from its own edge data, independently of its neighbours. Strugar's CDLOD and de Boer's geomipmapping replace skirts with exact geometry: per-vertex morphing toward the coarser grid, or edge re-indexing. Both depend on every fine vertex having a known partner position on the coarser grid. A regular heightfield grid guarantees that partner. An isosurface does not.

### Cited Findings
**Ulrich, chunked LOD (2002)**
- The crack-fixing slide opens with "No perfect answers; lots of different hacks" and lists the options as "Flanges, zipper/ribbon meshes". — [Ulrich SIGGRAPH 2002 slides, p.28](https://tulrich.com/geekstuff/siggraph02-slides/text28.html)
- His chosen fix is "Back to flanges, with a twist": "For each chunk, make a conservative static 'skirt' mesh around the outside". He gives three reasons:
  - "Skirt is completely vertical – doesn't interfere with neighbor."
  - "Because the chunk knows the edge geometry, it can be safe without being too overconservative."
  - "Texture stretch is totally invisible at the tesselations we use."
  — [Ulrich slides, p.29](https://tulrich.com/geekstuff/siggraph02-slides/text29.html)
- Ulrich's morphing is per chunk. "For every vertex in a chunk's mesh, find its approximated position in the parent chunk", then "Lerp the whole chunk with one parameter". At f == 0 the vertex sits at its position on the parent mesh; at f == 1 it is fully correct. "F is driven off LOD... We split a node when f == 0; the child nodes have f == 1 — NO POPS!" — [Ulrich slides, p.26](https://tulrich.com/geekstuff/siggraph02-slides/text26.html)
- Ulrich's own "Problems & TODO" slide lists collision, preprocessing time, storage and paging stress, but not skirt artifacts. — [Ulrich slides, p.34](https://tulrich.com/geekstuff/siggraph02-slides/text34.html)
- How skirt depth is sized: I found no primary formula. A secondary source summarises Ulrich as filling cracks "using flanges or skirts" on restricted-quadtree chunks built without boundary constraints. — [Schneider & Westermann, GPU-Friendly High-Quality Terrain Rendering (WSCG 2006)](https://www.cs.cit.tum.de/fileadmin/w00cfj/cg/Research/Publications/2006/GPU-Friendly_High-Quality_Terrain_Rendering/wscg06.pdf), via search snippet
- In practice skirt depth is a tuning knob. QGIS's advice is "If there are visible cracks in terrain in the 3D view, try increasing skirt height." Cesium says cracks come from vertical differences between LODs and should stay under the screen-space error (2 px by default). — QGIS repository and [Cesium community forum](https://community.cesium.com/t/skirts-tablecloth-overhangs/1864), via search snippets

**Strugar, CDLOD (2009/2010 paper)**
- Strugar criticises skirts and stitching strips directly. Ulrich's method and Asirvatham et al.'s need "additional connecting ('stitching') strips between different LOD levels. These strips, besides adding to the rendering cost, can cause various issues such as artifacts when rendering shadow maps; unwanted overdraw when the terrain is rendered transparently (which is a problem when rendering terrain water or similar effects)". — [Strugar, CDLOD paper (fstrugar/CDLOD on GitHub)](https://github.com/fstrugar/CDLOD/raw/master/cdlod_paper_latest.pdf)
- He also notes that swapping meshes of different triangle shape causes "popping" of vertex-interpolated effects such as vertex lighting, even when there is no gap. — [CDLOD paper](https://github.com/fstrugar/CDLOD/raw/master/cdlod_paper_latest.pdf)
- How the morph works: each vertex is morphed individually by its own distance, not per chunk as in Ulrich. "every block of eight triangles from the more detailed mesh is smoothly morphed into the corresponding block of two triangles on the less detailed mesh by gradual enlargement of the two triangles and reduction of the remaining six triangles into degenerate triangles... no seams or T-junctions." — [CDLOD paper](https://github.com/fstrugar/CDLOD/raw/master/cdlod_paper_latest.pdf)
- Which vertices move: "A morph vertex is defined as a grid vertex having one or both of its grid indices (i, j) as an odd number". It slides toward its even neighbour, and height is then re-sampled from the heightmap with a bilinear filter. The morph area "usually covers the last 15%-30% of every LOD range." — [CDLOD paper](https://github.com/fstrugar/CDLOD/raw/master/cdlod_paper_latest.pdf)
- The seam guarantee rests on consistency: "in order to prevent seams, the vertices on the node's grid mesh edges must remain exactly the same as the ones on the neighbouring nodes". The distance function driving the morph must be the same on both sides. — [CDLOD paper](https://github.com/fstrugar/CDLOD/raw/master/cdlod_paper_latest.pdf)
- Granularity limit: "a single quadtree node can only support transition between two LOD layers". If the settings break this, "LOD transition problems can appear in the form of seams", and the debug build warns about it. — [CDLOD paper](https://github.com/fstrugar/CDLOD/raw/master/cdlod_paper_latest.pdf)
- For non-heightmap meshes, Strugar proposes pre-simplified meshes where "each vertex can contain additional morph data so that during the LOD transition some vertices can be moved into neighbouring ones". The costs he lists are a lengthy preprocess and harder compression. — [CDLOD paper](https://github.com/fstrugar/CDLOD/raw/master/cdlod_paper_latest.pdf)

**de Boer, geomipmapping (2000)**
- Rejected option: adding vertices to the coarse block's edge. It "must be updated whenever the neighbouring GeoMipMap changes levels", needs a stored copy, and gives a "very noticable 'missing pixels' effect" from floating-point inaccuracies (T-junctions). — [de Boer, Fast Terrain Rendering Using Geometrical MipMapping](https://www.flipcode.com/archives/article_geomipmaps.pdf)
- Chosen option: change only the index connectivity of the finer block's edge. Its extra edge vertices are skipped with triangle fans, so the edge "will seamlessly fit with the lower detail GeoMipMap". "Omitting rather than adding vertices, has the advantage of not having to change anything for any GeoMipMap." — [de Boer](https://www.flipcode.com/archives/article_geomipmaps.pdf)
- "Trilinear geomipmapping": the omitted level-0 vertices are morphed by t = (d − Dn)/(Dn+1 − Dn) until level 1 can replace level 0. — [de Boer](https://www.flipcode.com/archives/article_geomipmaps.pdf)

**Morphing on volumes**
- A common forum and blog claim is that "Transvoxel is the standard solution because geomorphing only works for heightmaps." — [cinevva blog, open world part 09](https://app.cinevva.com/blog/2026-02-25-open-world-browser-part-09-transvoxel-first-cut) (secondary; read only as a search summary)
- Godot Voxel Tools moves Transvoxel vertices in the shader. Meshes "contain extra information in their CUSTOM0 attribute" telling the shader how to move vertices, and "when that transition isn't active we change the position of the vertices so all triangles will be degenerate". — [Zylann, Voxel Tools docs: Smooth terrain](https://voxel-tools.readthedocs.io/en/latest/smooth_terrain/)
- Voxel Farm (Cepero) aims to make LOD swaps sub-pixel instead of hiding them: "Once LOD swaps are sub-pixel, it does not matter what swapping technique you use." Its dual-contouring octree simplification causes "wobbling": "Switching from one configuration to the next is what is perceived a wobbling." — [procworld: Slaying the LOD monster (2016)](https://procworld.blogspot.com/2016/10/slaying-lod-monster.html)

### Inferences
- Ulrich's three reasons all rest on heightfield structure. "Completely vertical" works only because vertical is always into the ground, and "doesn't interfere with neighbor" works only because the curtain lies below the surface. In 3D neither "down" nor "into the ground" is a fixed direction.
- Ulrich's "conservative... without being too overconservative" sizing reflects his central point: a skirt is built from the chunk's own data alone. That independence is the property worth keeping. Any 3D skirt fix that needs the neighbour's level gives up the main reason to choose skirts over Transvoxel-style transition geometry.
- CDLOD-style morphing needs the coarse mesh to be the fine mesh with some vertices collapsed. Marching cubes on nested 2^L lattices does not give that. Topology changes between levels: thin walls vanish, small tunnels close, and diagonal ambiguities resolve differently. A fine vertex has no guaranteed coarse partner, and partners may not exist at all where the topology differs. The closest working analogue in voxels is Transvoxel's moving of boundary vertices to secondary positions, which Godot Voxel Tools does in the shader.
- de Boer's re-indexing needs fine edge vertices to be a superset of coarse ones on the shared edge. On an isosurface that fails too: a coarse crossing on a 2-unit edge generally does not coincide with either fine crossing on its two 1-unit halves.

### Gaps
- Ulrich's course notes, which likely give the skirt-height rule and artifacts in his words, could not be text-extracted. The slides are the only primary source used.
- No source gave a quantitative skirt-depth formula tied to Ulrich's geometric error bound. "Depth ≥ max vertical error between levels" is my inference.
- Lengyel's thesis treatment of morphing and secondary vertex positions could not be fetched (transvoxel.org blocks automated fetches). From memory, not verified: Lengyel shrinks the high-resolution boundary cells to make room for transition cells, moving their vertices to secondary positions only when a transition is active. The Voxel Tools CUSTOM0 behaviour is consistent with this.
- The Voxel Farm post I read does not explain how it closes seams between chunks of different LOD. Its "Seams" and "Skirts" blog labels exist, but I did not reach those posts.

## 2. Skirts on volumetric/isosurface terrain: who uses them, where they fail, and mitigations

### Takeaway
Skirts are used in voxel projects as a cheap fallback, but the developers reporting on them agree they break where caves, overhangs and pillars cross chunk borders. The failures are protruding fins and slabs across openings, plus the general skirt costs: shadow artifacts, overdraw under transparency, and normal disturbance at seams. Most move to Transvoxel, to surface nets with octree-aware seams, or to clipped skirts that exist only where the field is solid ("draping").

### Cited Findings
- A Unity marching-cubes developer reports: "the skirt solution only works with surface terrain". Extended toward cave ceilings, "these protrusions would appear on the mesh, which would look very unsightly". The poster proposed hanging skirts "in the opposite direction to the normal of the triangle... along the edge of the chunk" but was unsure it would work. — [Unity Discussions: How to fix LOD seams with Marching Cubes?](https://discussions.unity.com/t/how-to-fix-lod-seams-with-marching-cubes/1684672)
- In the same thread, a reply says "The draping technique works in caves because the curtain is only where it is solid as it doesn't care about orientation." It also notes the alternative of extra transition shapes ("an additional set of 256 shapes"), where the permutations multiply. — [Unity Discussions](https://discussions.unity.com/t/how-to-fix-lod-seams-with-marching-cubes/1684672)
- Proven Lands (Zee Voxel Engine): skirt-style fixes reportedly won't help with "complex voxel-based overhangs and caves due to the mesh complexity of some caves or pillars". — [ModDB dev update](https://www.moddb.com/games/proven-lands/news/another-week-another-dev-update-zee-voxel-engine-marching-cubes) (page returned 403; quoted from a search snippet only)
- A RaylibGame PR hangs skirts "along the inward normal at far levels", which is the same design as Atlas's normal curtain. It explicitly marks caves and overhangs at far levels as "Not verified". — [DKoelzer01/RaylibGame PR #2384](https://github.com/DKoelzer01/RaylibGame/pull/2384) (search snippet)
- One set of notes calls skirts "ugly but cheap", extruding a little geometry down at boundaries. — [jeromem.dev Marching Cubes notes](https://jeromem.dev/Notes/Marching+Cubes) (search snippet)
- A Godot developer dropped skirts because "The skirts were messing up the normals at the seams slightly." — [Godot forum: Data Aligned CLOD](https://forum.godotengine.org/t/data-aligned-clod/140289) (search snippet)
- Strugar lists the general costs of skirt and stitch geometry: shadow-map artifacts, transparent overdraw, extra rendering cost. — [CDLOD paper](https://github.com/fstrugar/CDLOD/raw/master/cdlod_paper_latest.pdf)
- An alternative chosen by others: surface nets on an octree. "if an edge is shared by just three nodes, one big node and two small ones, I create a triangle instead of a quad", which gives "a mesh that perfectly connects nodes from different levels of detail". The author picked surface nets because marching cubes "relies on a lookup table that expects a uniform grid". — [Joris Rijsdijk, Large-Scale Smooth Voxel Terrain](https://jorisar.nl/blog/SmoothVoxelTerrain/)
- Transvoxel in practice still leaves "occasional sharp little steps" at seams, which Voxel Tools reduces by moving vertices in the shader. — [Voxel Tools docs](https://voxel-tools.readthedocs.io/en/latest/smooth_terrain/)

### Inferences (applied to Atlas's two curtains)
- **The in-plane curtain** is what produces the cave-mouth slabs. Extruded a fixed distance in the face plane from an open edge, it crosses any opening in the face slice narrower than the extrusion. The fix this suggests is a clip, not a removal. Clip each in-plane curtain to the solid region of the face plane, i.e. the cells of the face slice where the samples say solid. That is "draping" applied to the face plane. A curtain clipped to solid lies inside rock everywhere: it can be seen only through a crack and never spans empty space.
- **The normal curtain** (down −n) has two failure modes:
  - It can exit the far side of anything thinner than its length: thin walls, stalactites, cave roofs, ridges. It then shows as a fin in the next space.
  - It can swing out of the solid where the normal is near-tangent to the face.
  The same rule fixes both: clip it to where the field is solid, or limit its length to the distance to the first empty sample along −n. The chunk has its apron samples, so this is local.
- **Seen from inside**: in a heightfield every viewer is above the surface, so a curtain under the surface is never seen face-on except through the crack. In 3D the noclip camera can stand in any empty region, including inside a cave beside the face. Any curtain part in empty space is visible from somewhere. "Stays inside solid" is the only safe condition, and it is exactly the clip above.
- **Shadows**: a curtain clipped to solid lies inside rock. It can still cast or receive in the shadow map, mainly as acne near the seam, but it no longer throws a shadow slab into a cave.
- **"Skirts only toward coarser neighbours"** halves the geometry but needs the neighbour's level at build time, so chunks rebuild when a neighbour changes level. In Atlas, `swap` shows new nodes before or after neighbours change, so this adds rebuild churn and gives up skirts' independence.
- **"Depth-only skirts"** (drawn only into the depth buffer, or coloured to match) were raised in the brief. I found no source describing them for voxel terrain. In theory they hide the background through the crack, but they leave a hole in colour, so they don't fit an opaque PBR pipeline.

### Gaps
- I could not confirm which Minecraft-style LOD mods, early Seed of Andromeda builds or Unity voxel assets use skirts. No primary source turned up in this pass. Distant Horizons uses overlap, not skirts (section 4).
- The Proven Lands quote comes from a search snippet, since the page returned 403.
- No source quantified skirt shadow artifacts for voxel terrain.

## 3. Vertex snapping, stitching, seam strips and zippering

### Takeaway
Exact seam geometry (snapping fine boundary vertices to the coarse edge, or a runtime strip between the two boundary loops) is the general answer. For isosurfaces it reduces to transition cells (Transvoxel) or octree-aware dual methods. Zippering (Turk & Levoy) is the general mesh-merging concept, but it is an offline range-scan tool, not a real-time LOD method.

### Cited Findings
- Ulrich lists "zipper/ribbon meshes" as crack fixes beside flanges, and still chose skirts. — [Ulrich slides, p.28](https://tulrich.com/geekstuff/siggraph02-slides/text28.html)
- de Boer's seam fix: the finer block skips the vertices the coarse neighbour lacks, with triangle fans, and re-indexes when the neighbour changes level. Adding vertices to the coarse side gave T-junction "missing pixels". — [de Boer](https://www.flipcode.com/archives/article_geomipmaps.pdf)
- Strugar: stitching strips add rendering cost, shadow-map artifacts and transparent overdraw. — [CDLOD paper](https://github.com/fstrugar/CDLOD/raw/master/cdlod_paper_latest.pdf)
- Zippering, as described in the abstract: align range meshes with a modified ICP, "zipper together adjacent meshes to form a continuous surface that correctly captures the topology of the object", then "compute local weighted averages of surface positions" for a consensus geometry. The cost was "five minutes of user interaction and a few hours of compute time" for models up to 360k triangles. — [Turk & Levoy, Zippered Polygon Meshes from Range Images (SIGGRAPH 1994)](https://graphics.stanford.edu/papers/zipper/)
- Transvoxel bridges the resolution difference with transition cells along the boundary face. Voxel Tools documents a per-mesh 6-bit mask: "If one of the 6 sides of the mesh has a lower-resolution neighbor, the corresponding bit will be 1." — [Voxel Tools docs](https://voxel-tools.readthedocs.io/en/latest/smooth_terrain/); [transvoxel.org](https://transvoxel.org/)
- A gamedev.net surface-nets thread says that when chunks of different LOD do not share a grid, "all seams have variable size and you definitely need a separately built stitching geometry". A Reddit reply suggests a one-voxel overlap between chunks. — [gamedev.net 719387](https://gamedev.net/forums/topic/719387-surface-nets-lod-chunk-structure); [r/VoxelGameDev mirror](https://lr.in.psf.lt/r/VoxelGameDev/comments/1cvpy9t/surface_nets_seams_across_same_lods_and_different) (search snippets)
- 0fps on 3D LOD: "3D level of detail is quite a bit more complicated" and "what is less clear is if the level of detail transitions can be handled as seamlessly as in the height field case". In comments, a reader reports seams fail when "the data on either end is very different". The author points to multi-component (manifold) dual contouring. — [0fps, Simplifying isosurfaces part 2](https://0fps.net/2012/08/20/simplifying-isosurfaces-part-2/)

### Inferences
- **Snapping** fine boundary vertices onto the coarse mesh's boundary edges closes cracks only where the two boundary loops have the same topology. On an isosurface the fine and coarse slices of a face can have different numbers of loops: a small tunnel mouth exists at step 1 but not at step 2. That leaves loops with no partner, and those need new triangles, not moved vertices.
- **A runtime seam strip** between the two boundary polylines on a shared face is a 2D problem: triangulate the region between two contour sets in a plane. That region is the face-plane symmetric difference described in section 5. It is well defined, but doing it robustly at runtime amounts to reinventing Transvoxel's transition cells, which tabulate it per cell.

### Gaps
- I did not read the full zipper paper's clip-and-retriangulate details, only the project-page abstract.
- No real-time voxel engine was found that uses general zippering for LOD seams.

## 4. Overlapping and blended LOD regions: dithered crossfade and Distant Horizons-style overlap

### Takeaway
Overlap and crossfade hide pops and holes over time, not cracks between neighbours drawn at the same moment. Dithered complementary fades (Voxel Tools) and deliberate overdraw (Distant Horizons) work but show self-shadowing, ghosting after edits and visible rings. They complement a seam fix rather than replace one.

### Cited Findings
- During an LOD swap, Voxel Tools renders parent and children "both... at the same time for a brief period of time". "the parent fades out and the children fade in", with discard patterns "such that pixels of the two meshes will be complementary without overlap". Known limitation: "Shadow maps still create self-shadowing in cases the faded meshes are far enough from each other." — [Voxel Tools docs](https://voxel-tools.readthedocs.io/en/latest/smooth_terrain/)
- Distant Horizons deliberately overlaps LODs with vanilla terrain "to prevent holes in the world while you move", controlled by an "overdraw prevention" value. Raising it pushes LODs out and can leave a visible circle around the camera, and LODs at some point become transparent. Lowering it can bring back ghost LODs after breaking blocks. Later versions added blending and vanilla-to-DH fading. — [DH issue #617: Big LOD circle around the camera](https://gitlab.com/jeseibel/distant-horizons/-/issues/617); [DH 2.3.0 changelog](https://modrinth.com/mod/distanthorizons/version/2.3.0-b-1.21.1); [DH community Q&A](https://www.answeroverflow.com/m/1292279190866886718); [DH issue #809: Ghost blocks](https://gitlab.com/distant-horizons-team/distant-horizons/-/issues/809) (read through search summaries)
- Ulrich's chunk-level morph and de Boer's trilinear morph are time and distance blends that remove popping. Neither removes neighbour cracks: both papers still need flanges or re-indexing. — [Ulrich slides, p.26](https://tulrich.com/geekstuff/siggraph02-slides/text26.html); [de Boer](https://www.flipcode.com/archives/article_geomipmaps.pdf)

### Inferences
- Overlap hides cracks between neighbours of different levels only if a coarser mesh is drawn under the fine one across the seam. In a heightfield the coarse mesh sits under or near the fine one. In 3D, coarse walls stand a fraction of a coarse cell away from fine walls, so they z-fight or poke through, and in caves they block passages. Distant Horizons gets away with it because it overlaps at distance, mostly on surface terrain.
- Atlas already crossfades trees with complementary dither (`MeshTag`, `tree_fade`), so the machinery exists. Applying it to terrain swaps would address popping, not the seam slabs.

### Gaps
- No primary DH documentation was read. The details come from issue and Q&A summaries.

## 5. When skirts are sufficient (heightfields) versus insufficient (general 3D): the topological argument

### Takeaway
I found no published formal proof. The argument below is reasoned from the cited facts: Ulrich's "completely vertical, doesn't interfere" premise, Strugar's need for identical boundary vertices, and the developers' cave failure reports. A skirt is correct if and only if it lies inside the solid region and covers the gap. Heightfields satisfy this automatically. General 3D does so only if each curtain is clipped to the solid region on the chunk face. With that clip, skirts can be made correct for Atlas's case. The remaining question is whether they cover the gap, which depends on curtain length relative to the inter-level error.

### Cited Findings
- Ulrich's rationale assumes the skirt is vertical and so "doesn't interfere with neighbor", and that the chunk "knows the edge geometry". — [Ulrich slides, p.29](https://tulrich.com/geekstuff/siggraph02-slides/text29.html)
- Strugar: seams are prevented only when boundary vertices "remain exactly the same as the ones on the neighbouring nodes". — [CDLOD paper](https://github.com/fstrugar/CDLOD/raw/master/cdlod_paper_latest.pdf)
- 0fps: heightfield-style seamless transitions are not obviously possible in 3D, and isosurface downsampling makes "arbitrarily weird things" happen: features vanish, surfaces shift. — [0fps](https://0fps.net/2012/08/20/simplifying-isosurfaces-part-2/)
- "the curtain is only where it is solid" is given as why draping works in caves. — [Unity Discussions](https://discussions.unity.com/t/how-to-fix-lod-seams-with-marching-cubes/1684672)

### Inferences: the argument
1. **Heightfield case.** The surface is the graph z = f(x, y). On a shared chunk edge, each side's boundary is a curve over the same xy line. The crack is the region of the vertical seam plane between the two curves.
   - The region below the lower of the two curves is solid on both sides.
   - Every viewer is above the surface.
   - A vertical curtain from either curve down to below the other curve fills the crack. Every point of it is under that side's surface, so it is occluded except through the crack.
   - Sufficiency needs only depth ≥ maximum vertical error between levels on that edge, which the chunk can bound from its own error metric.
   - Ulrich's three bullets are this argument.
2. **General 3D case.** Intersect the solid region with the chunk face plane. On the fine side, at step s, that gives a 2D region S_f with boundary contours C_f, which are the fine mesh's open edges. The coarse side, at step 2s or more, gives S_c and C_c.
   - The crack, seen through the face, is the symmetric difference S_f Δ S_c.
   - The exact patch is that region of the face plane. Transvoxel's transition cells produce it, slightly offset, at cell resolution.
   - A face-plane curtain extruded from C_f by a fixed length L covers a band of width L around C_f on one side. It is correct only if that band stays inside S_f ∪ S_c, where at least one side is solid and the curtain is hidden or is the patch.
   - Where S_f has a feature narrower than L, the band crosses empty space on both sides and is visible: a slab across a cave mouth, or a fin past a thin wall or pillar.
   - Topologically, S_f and S_c need not have the same number of components or holes, since tunnels open and close between levels. So a curtain anchored to one side's contours alone cannot be both short enough to stay in solid and long enough to cover every gap.
3. **Why heightfields escape this.** The empty region is always "above" and connected to the viewer, and the solid region is "below", a half-space-like set in every seam plane. Intersecting with any vertical plane gives an epigraph and hypograph pair: the solid slice has no holes and no narrow empty gaps, so a downward extrusion of any length stays solid. Volumes have holes, handles and thin parts in the slice, so no direction and no length is safe everywhere.
4. **Consequence: a sufficient condition for 3D skirts.**
   - Clip each curtain to the chunk's own solid slice, plus the coarse field's solid slice where known.
   - Make it long enough to reach the other side's contour.
   - The curtain then stays in S_f (or S_f ∪ S_c), so it never spans empty space and the slabs vanish.
   - Residual cracks remain only where the coarse surface lies outside S_f and the fine curtain cannot reach (the coarse side is more solid). The coarse chunk's own clipped curtain covers that half.
   - With both sides hanging clipped curtains, the union covers S_f Δ S_c. The coarse side's curtain lies in S_c, and its own surface covers points in S_c \ S_f. Points in S_f \ S_c are covered by the fine curtain, provided it is long enough.
   - The required length is bounded by the Hausdorff distance between C_f and C_c, about one coarse cell at step 2^L under linear interpolation. Topology changes break this bound when a whole tunnel mouth exists on one side only. That mouth is then sealed by the other side's solid curtain: seen from the fine side as a flat cap. That cap is arguably the correct coarse-LOD appearance, since the coarse level has no tunnel there.
   - The normal curtain obeys the same rule: clip it at the first empty sample along −n.
5. **Remaining skirt costs even when clipped**: extra triangles and overdraw, shadow-map acne near seams (Strugar), and normals or lighting discontinuity, since Atlas's skirts hang from one normal per position. Translucent effects through seams would also be a problem, but Atlas has none now that water is removed.

### Gaps
- No peer-reviewed or primary source states this argument formally. It is my synthesis, and the report writer should present it as reasoning, not citation.
- It assumes the fine side's apron samples on the face plane are its own field at its own step. Clipping against the coarse field's solid slice needs the coarse samples on that plane. The generator can supply them (pure function of position), but saved and edited chunks need the `EditStore` overlay at the coarse step.
- Not tested in Atlas: whether clipping reintroduces visible cracks at tunnel mouths that exist only on the fine side.
