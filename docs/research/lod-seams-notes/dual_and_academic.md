# Dual and octree isosurface methods, and the academic literature on crack-free multiresolution isosurfaces

Context for the reader: the engine meshes 64³ sample buffers (60³ owned cells) at step 2^L with primal marching cubes (flying edges, one welded vertex per cut grid edge). Chunks are built independently on worker threads, and skirts currently close the seams between levels (they show as flat slabs across cave mouths). The generator is a pure function of world position, so any chunk can sample its neighbour's lattice itself. Primary PDFs were read in full text where noted (Kazhdan 2007, Schaefer & Warren DMC 2004, Ho CMS 2005, Westermann 1999, Ju DC 2002, Schaefer/Ju/Warren MDC 2007).

## 1. Octree dual contouring (Ju et al. 2002) and its seam handling (Gildea, Schaefer/Ju/Warren manifold DC)

### Takeaway
Inside one octree, DC is crack-free by construction: it emits one polygon per sign-changing *minimal edge*, joining the vertices of the leaves around it, whatever their sizes. That guarantee does not cover independently built chunks. There, a separate seam mesh needs leaf nodes (vertices plus signs) from up to 7 neighbours at their current LOD, and it must be rebuilt whenever a neighbour's LOD or data changes. Gildea, the main practitioner source, describes his own implementation as unsatisfying, and ports report holes in the seams.

### Cited Findings
**Ju et al. 2002, the base method**
- DC on an adaptive octree "imposes no constraints on the octree (such as being a restricted octree) and requires no 'crack patching'". — [Ju, Losasso, Schaefer, Warren 2002, Dual Contouring of Hermite Data](https://www.cs.wustl.edu/~taoju/research/dualContour.pdf)
- Ju's account of earlier cube-based octree methods (Bloomenthal 88, Wilhelms & Van Gelder 92, Shekhar 96, Westermann 99, Frisken 00, Cignoni 00): they "restrict the octree to have neighboring leaves that differ by at most one level (i.e; 'restricted' octrees) and usually perform some type of crack repair to ensure a closed contour." — [Ju et al. 2002](https://www.cs.wustl.edu/~taoju/research/dualContour.pdf)
- How DC generates polygons: "For each edge that exhibits a sign change, generate all triangles that connect the vertices associated with any three distinct cubes containing the edge."
  - Only minimal edges count: "only those edges of leaf cubes that do not properly contain an edge of a neighboring leaf should generate a polygon."
  - They are enumerated by the mutually recursive cellProc / faceProc / edgeProc. edgeProc terminates "at minimal edges of the octrees where all of the qi's are leaves", and the run time is linear in octree size.
  - Source: [Ju et al. 2002](https://www.cs.wustl.edu/~taoju/research/dualContour.pdf)
- The earlier octree SurfaceNets variant of Perry & Frisken 2001 "occasionally yields contours with cracks". The authors avoided those configurations by extra subdivision, and DC's minimal-edge rule removes that need. — [Ju et al. 2002](https://www.cs.wustl.edu/~taoju/research/dualContour.pdf)
- Hermite data (exact edge intersections plus normals) assumes a fixed isovalue. DC can also produce non-manifold and self-intersecting surfaces, which later work addresses ([SJW07], [JU06]). — [Kazhdan et al. 2007, §2](https://hhoppe.com/unconstrainediso.pdf)

**Schaefer, Ju & Warren 2007, manifold DC**
- "DC always produces crack-free contours on any octree grid". In contrast, "extending MC and its variants onto octree grids often results in cracks … which need to be resolved using special crack-patching strategies".
- The "major drawback" of DC: "unlike MC … DC may generate non-manifold surfaces. That is, an edge on the contour may be shared by more than two polygons".
- Earlier variants (Zhang et al., Varadhan et al.) still produce non-manifold edges in the adaptive setting, for example a thin cylinder clustered across two neighbouring cells.
- MDC adds (1) octree vertex clustering that allows several contour components, and so several vertices, per cell, and (2) a topology test that guarantees 2-manifold output "even under adaptive simplification".
- Its verdict on dual marching cubes (Schaefer et al. 2004): "guaranteed to be a 2-manifold, but is very expensive to compute."
- It also notes that one of DC's limitations "is that it allows no more than one vertex" per cell.
- Source: [Schaefer, Ju, Warren, Manifold Dual Contouring, IEEE TVCG 2007](https://people.engr.tamu.edu/schaefer/research/dualsimp_tvcg.pdf); [slides](https://people.engr.tamu.edu/schaefer/research/slides/manifoldDC.pdf)

**Gildea 2014 seam stitching (dual contouring chunked terrain)**
- Cause of the cracks: they are "caused by the contouring each chunk's octree without considering the neighbouring octrees."
- `FindSeamNodes` collects leaves from the chunk itself and the 7 neighbours that share a face or edge with it (+x, +y, +z and their combinations).
  - From the chunk itself it takes leaves on its max-x/y/z faces.
  - From each neighbour it takes leaves whose min coordinates lie on the shared boundary, using a table of 8 selection lambdas.
  - The author later corrected a copy-paste error in that table.
- The collected leaves are built upward into a temporary seam octree whose root "will be twice the size of a chunk". Parent position is computed directly as `parentPos = node->min - ((node->min - chunkMin) % parentSize)`. The seam is contoured with ordinary DC, and the seam octree is then discarded.
- Mixed LOD: "we don't need to do anything different at all", because DC already handles leaves of different sizes. Neighbour leaves must be selected at the neighbour's current LOD.
- LOD itself: each level drops the leaves and makes their parents the new leaves. Later versions precompute QEFs up to size 16 and mark nodes active per LOD instead of rebuilding trees.
- Dependency: when a chunk changes, a neighbour's seam "may need to be updated too". Edits are bounding-box limited. Edits and LOD switches run on a background thread.
- Cost: seam octree construction is "not free" but "shouldn't be too expensive".
- A commenter reported z-fighting where skirts overlap contoured triangles on flat chunk boundaries.
- Source: [Gildea, "dual contouring chunked terrain", 2014](https://ngildea.blogspot.com/2014/09/dual-contouring-chunked-terrain.html)

**Gildea 2015 engine overview (leven)**
- Structure: clipmap LOD; each chunk is a 64³ voxel octree. "Each chunk is responsible for drawing a portion of the seam" by selecting neighbour nodes "using the neighbouring chunk's minLeafSize". This yields mixed node sizes, from which a temporary octree "is constructed upwards".
- Edits use "a slightly padded bounding box around the CSG operation" so that neighbours' seams refresh too.
- Problems he lists:
  - Edge-collapse simplification must "avoid any edges which are part of the mesh border", so triangles crowd at seams.
  - Extending seam voxels per LOD "only partly solves the interdependence problem", because neighbour LODs must still be known.
  - "the chunk's octree no longer fits in the chunk's bounding box".
  - "the most expensive part is creating the additional pseudo nodes".
- He is "not 100% happy" with the seams. A commenter reported "3 holes only in seams" in a port, unresolved.
- Source: [Gildea, "Engine overview", 2015](https://ngildea.blogspot.com/2015/03/engine-overview.html)
- leven itself is "a dump of the project in its current state rather than a real release". It uses OpenCL meshing with OpenGL rendering (interop blocking, hitches) and fixed-size global arrays that "will occasionally become full, causing crashes". — [nickgildea/leven README](https://github.com/nickgildea/leven)
- A Java port lists fixes for holes in the seams and for seam/chunk-mesh overlap. This comes from a search snippet; the repo was not read. — [proton2/java-leven](https://github.com/proton2/java-leven)

### Inferences
- **The dual guarantee is global.** It holds only when all leaves on both sides of a face are contoured in one pass. Chunking breaks that pass, so a chunked DC engine needs a cross-chunk seam pass anyway, structurally the same dependency as a transition mesh, but on more data: whole neighbour leaves with QEF vertices, from 7 neighbours. DC does not let chunks stay independent.
- **Caves and overhangs.** The seam polygons come from the same minimal-edge rule, so the seam follows real topology through cave mouths, with no slabs. The risk sits elsewhere: coarse DC levels with one vertex per cell merge cave walls thinner than a cell. That gives non-manifold edges or sealed and holed tunnels, which is exactly MDC's motivating case, and fixing it needs MDC's multi-vertex cells and clustering test.
- **DC vertex placement is not local to edges.** The QEF minimiser can leave the cell unless clamped. Our chunk-seam invariant (a vertex is a function of its edge's two samples and their neighbours, within `APRON`) would be replaced by a cell-local invariant plus seam meshes.

### Gaps
- I could not identify which "Lin et al." paper the brief means. Candidates include Lin20's BinaryMeshFitting project, but none was verified, so it is not covered.
- No source gave timing numbers for Gildea's seam construction.
- The java-leven fixes were not read in detail.

## 2. Surface nets (naive surface nets) with LOD seams: Lysenko, fast-surface-nets, Building Blocks / feldspar

### Takeaway
Surface nets is DC without QEFs: the vertex is the mean of the cell's edge crossings. Same-LOD chunk seams are solved by padding plus face ownership. Cross-LOD seams are solved in no bonsairobo library: the proposal (core mesh plus boundary/stitch meshes needing samples from up to 9 chunks per face) was never implemented, and the repo is archived. Practitioners report that skirts behave oddly with surface nets.

### Cited Findings
**Lysenko (0fps.net)**
- Naive surface nets: "take their center of mass as the vertex for each cube". The result is "similar to marching cubes, only with fewer vertices and faces".
- Dual topology "is completely determined by the sample complex (so there are no ambiguities)", but "you may sometimes get non-manifold vertices".
- The post covers no chunk seams or LOD. In the comments, the author says he is "working on writing up something about level of detail".
- Source: [Lysenko, Smooth voxel terrain part 2](https://0fps.net/2012/07/12/smooth-voxel-terrain-part-2/)

**fast-surface-nets (bonsairobo)**
- Same-LOD chunks "fit together seamlessly … because faces are not generated on the positive boundaries of a chunk". Chunks "must be padded with a 1-voxel border copied from neighboring voxels".
- In `make_all_quads`, faces are skipped at the min edge and, unless the `eval-max-plane` feature is on, at the max edge.
- The crate docs never mention LOD or stitching.
- Source: [fast-surface-nets 0.2.1 docs/source](https://docs.rs/fast-surface-nets/0.2.1/src/fast_surface_nets/lib.rs.html)

**Building Blocks issue #26 (bonsairobo's LOD proposal)**
- The proposal splits meshing into a core chunk mesh and boundary meshes of two kinds, LOD N↔N and LOD N↔N+1. The mixed case uses "stitching quad elements" with N+1 vertices on one edge and N vertices on the other.
  - bonsairobo is "a little less clear on how we would actually generate this mesh".
  - Boundary meshes need samples from "at most 9 for a single chunk face". For different LODs "there is currently no 'high level' operation for this".
- Alternatives discussed:
  - Transvoxel, "probably easier", but more triangles and "somewhat magical" tables.
  - Mesh blending (FarPlaneTwo).
  - A Galaxia-like vertex hierarchy with distance blending, which roughly doubles GPU memory at LOD boundaries.
  - Dimev's skirt variant: a vertex per chunk face, with 2D surface nets on faces, which "misses the chunk corners". bonsairobo worried about "overlapping meshes and Z fighting".
- jedjoud10 (2023) reported that skirts on multi-resolution surface nets gave "very odd results", attributed to vertex clamping at volume edges. Taking normals from the density field made the artefacts disappear.
- Status: open, unassigned, no PR; the repo was archived on 13 Nov 2023.
- Source: [bonsairobo/building-blocks#26](https://github.com/bonsairobo/building-blocks/issues/26)
- A gamedev.net thread (Oct 2025) contrasts two set-ups. In one, sample points sit on a shared grid across LODs. In the other, each LOD has its own grid, so vertices don't align and separate stitching geometry is needed. Geomorphing and Transvoxel were also suggested. The thread itself returned 403, and the search summary's labels for the two approaches contradicted each other, so treat this as low confidence. — [gamedev.net 719387](https://gamedev.net/forums/topic/719387-surface-nets-lod-chunk-structure/?page=1)

### Inferences
- Surface nets has every seam property of DC (dual cells straddle chunk faces, so neighbour samples or vertices are needed) without DC's octree, so a cross-LOD seam is pure extra machinery.
- Nobody in the Rust/Bevy ecosystem has published a working general cross-LOD surface-nets stitcher that handles caves. This is a gap in the practice, not just in my search.
- A switch to surface nets would cost the engine:
  - edge-exact vertices: surface nets vertices sit inside cells, not on edges;
  - flat-shaded stone welded per edge;
  - the current `crossing_t` contract that culling and the cursor rely on;

  and it would gain only a smaller vertex count.

### Gaps
- I did not find feldspar's (bonsairobo) LOD seam approach; nothing was located.
- The r/VoxelGameDev threads ("surface nets seams across same LODs and different", "lack of resource about surface nets LOD") were blocked (403) through mirrors, so their content is unverified.

## 3. Dual marching cubes, cubical marching squares, Kazhdan's unconstrained octrees, restricted octrees and crack patching (Shu, Shekhar, Westermann, Weber)

### Takeaway
The literature splits into two families.
- **Primal fixes** keep marching cubes and repair the transition face:
  - Shu 1995 fills crack-shaped patches.
  - Shekhar 1996 projects fine crossings onto the coarse iso-line, leaving T-vertices.
  - Westermann 1999 leaves fine cells unchanged and re-fans the coarse cell's triangles through the fine face's crossing points, on a restricted octree, with a lookup table.
  - Kazhdan 2007 proves watertightness on arbitrary octrees with binary edge-trees.
- **Dual or face-based methods** avoid patching: DC, DMC (Schaefer & Warren 2004), CMS (Ho 2005), and AMR stitch cells (Weber 2001).

The common principle behind every correct method: on a transition face, the coarse side must adopt the fine side's face contour, iso-edges and crossing points. Any method that keeps the coarse face's own contour, as skirts and plain projection do, cannot close topology the coarse lattice misses.

### Cited Findings
**Why cracks happen even with consistent edge values**
- Westermann: "the continuity of the scalar field does not guarantee the continuity of the iso-surface". On a common face the iso-curve "is approximated by a straight line from the coarser side while it is a broken line with several segments on the finer side". — [Westermann, Kobbelt, Ertl 1999](https://www.cs.cit.tum.de/fileadmin/w00cfj/cg/Research/Publications/1999/visual99.pdf)
- Kazhdan: applied to the octree's leaves, per-cell MC "can yield an inconsistent definition of edges across a face, causing cracks". The cure is "replacing the edge defined by f with the edges defined by the finer faces" (their Fig. 1). — [Kazhdan, Klein, Dalal, Hoppe 2007](https://hhoppe.com/unconstrainediso.pdf)

**Shu, Zhou & Kankanhalli 1995 (adaptive marching cubes)**
- Cracks are patched "with polygons having the same shape as the cracks". A follow-up notes that with large cracks this gives notches.
- Published in The Visual Computer 11:202–217. This is from secondary sources via search; the primary was not read.
- Source: [Springer record](https://link.springer.com/doi/10.1007/BF01901516)
- CMS on crack patching in general: it "often stretches the high-resolution edges to match with low-resolution edges and hence does not take full advantage of the finer-resolution data." — [Ho et al. 2005](https://www.csie.ntu.edu.tw/~cyy/publications/papers/Ho2005CMS.pdf)

**Shekhar, Fayyad, Yagel, Cornhill 1996 (octree-based decimation of MC surfaces, Vis '96)**
- Per Westermann, "the additional intersection points from the finer level are projected onto the coarser level's iso-line to geometrically mend the cracks". However, "this technique produces T-vertices which can lead to visual artifacts if shading techniques based on normal interpolation are applied."
- Source: [Westermann et al. 1999, citing ref. 16](https://www.cs.cit.tum.de/fileadmin/w00cfj/cg/Research/Publications/1999/visual99.pdf)

**Westermann, Kobbelt, Ertl 1999 (crack-free hierarchical MC; The Visual Computer 15(2))**
- Conforming splits from finite-element practice (pyramids around a cube centre) were rejected: they can generate more triangles than uniform extraction at the finest level.
- Method:
  - It assumes a refinement oracle that guarantees leaves "not differ by more than one generation".
  - "we decided to leave the marching cubes algorithm unchanged for the finer cells and adapt the extraction in the coarser one". Each coarse boundary triangle is split at its centroid into a fan that includes the fine level's extra intersection points.
  - Configurations are indexed by an 8-bit pattern of which interior fine-face edges intersect, giving 256 cases solved offline into a table, some ambiguous and resolved by a centre value.
  - The view-dependent oracle is shaped so that neighbours differ by at most one level.
- It also notes that coarse levels built by averaging can shift or lose the surface. Ohlberger & Rumpf instead resample the fine face values by interpolating the coarse ones, to keep the field continuous.
- Source: [Westermann et al. 1999 PDF](https://www.cs.cit.tum.de/fileadmin/w00cfj/cg/Research/Publications/1999/visual99.pdf)

**Kazhdan, Klein, Dalal, Hoppe 2007 (unconstrained isosurface extraction on arbitrary octrees, SGP)**
- Claim: "a provably watertight mesh can be extracted from the octree without necessitating the refinement of" nodes or changing their values, for any octree topology and isovalue.
- Method:
  - Following Bloomenthal 1988, each leaf builds isopolygons from marching-squares iso-edges on its faces, but on a face shared with finer leaves it copies the finer leaves' iso-edges (flipped).
  - Binary edge-trees from the octree's topology define consistent crossing positions and "twin" isovertices that close the open polylines.
  - The polygons are triangulated by minimum-area triangulation (Barequet & Sharir).
- Restriction measured: forcing a restricted octree (depth disparity ≤1, Westermann) gave "20% more vertices" and "more than doubles the average number of nodes".
- Against DMC: dual extraction does "not guarantee that endpoints of an octree-edge on opposite sides of the isovalue will be separated by the extracted surface". The paper shows topological holes in a DMC pelvis; only primal methods guarantee the surface passes through every crossing edge.
- Source: [Kazhdan et al. 2007 PDF](https://hhoppe.com/unconstrainediso.pdf); [project page](https://hhoppe.com/proj/unconstrainediso/); [code](https://www.cs.jhu.edu/~misha/Code/IsoOctree/)

**Schaefer & Warren 2004 (Dual Marching Cubes: Primal Contouring of Dual Grids, Pacific Graphics)**
- Adaptive MC methods "all require some sort of patching between cubes of different resolution". Dual approaches "effectively eliminate this patching problem".
- Construction:
  - Feature isolation places a QEF vertex per octree cell at a feature of the *function*, not of the surface.
  - vertProc builds dual cells topologically equivalent to cubes, collapsed where leaves repeat.
  - Standard MC tables are then applied. The run is linear in octree size.
- Result: "crack-free, adaptive polygonalization … topologically manifold". It reproduces thin features without the deep subdivision DC or MC need.
- Boundary handling: the root is treated as the centre of a 3×3 degenerate grid to extend the dual grid to its boundary.
- Source: [Schaefer & Warren 2004 PDF](https://people.engr.tamu.edu/schaefer/research/dmc.pdf)
- Name clash: Nielson's "Dual Marching Cubes" (IEEE Vis 2004, pp. 489–496) is a different method: quad-patch surfaces dual to MC, via an "MC-patch" and an "MC-dual" surface. It works on uniform grids and does not address LOD. — [Nielson 2004 PDF](https://cs.uky.edu/~cheng/PUBL/Paper_Nielson_Dua.pdf) (abstract via search only)

**Ho et al. 2005 (Cubical Marching Squares, Eurographics)**
- CMS unfolds each cube into six faces. It runs marching squares on leaf faces, with Hermite data resolving face ambiguity, and links segments into components.
- A face shared by cells at two levels is a "transition face". "All edges on the transition faces are generated from segments and every segment is exactly shared by two components from two neighboring cells. Hence, the resulting mesh is guaranteed crack free."
- It is adaptive "without crack patching" and "eliminates inter-cell dependency" (it criticises DC and EMC's edge flipping for inter-cell dependency).
- Its GPU port was only as fast as the CPU version.
- Source: [Ho et al. 2005 PDF](https://www.csie.ntu.edu.tw/~cyy/publications/papers/Ho2005CMS.pdf)

**Weber, Kreylos, Ligocki, Shalf, Hagen, Hamann, Joy 2001 (crack-free isosurfaces from AMR data)**
- The method works on dual grids per AMR level. The gaps between levels are filled with "stitch cells" by index-based tessellation, generated for boundary edges and fine-grid vertices.
- Weber, Childs & Meredith (LBNL 2012) simplified it with a case table and parallelised it; it ships in VisIt.
- Source: [Weber et al. 2001 PDF](https://web.cs.ucdavis.edu/~hamann/WeberKreylosLigockiShalfHagenHamannEtAl2001.pdf); [EG record](https://diglib.eg.org/items/0f0ab60e-73fa-40b7-b8d1-db95725a809d); [LBNL 2012](https://vis.lbl.gov/archive/Publications/2012/LBNL-5799E.pdf)

### Inferences
- **Caves and overhangs.**
  - Methods that make the coarse side take the fine face contour (Westermann fans, Kazhdan, CMS, Transvoxel) close cave mouths with real geometry along the actual fine contour, including holes the coarse lattice never sampled.
  - Shekhar-style projection and skirts keep the coarse face's topology. Where a cave mouth exists only at fine resolution, there is no coarse iso-line to project onto, and the gap is papered over or left. This matches the flat slabs we see.
- **Westermann's scheme maps onto our engine almost directly.**
  - Fine chunks stay unchanged. The coarse chunk re-fans triangles that touch a face bordering a finer level, using fine crossing points on that face.
  - Those points come from samples the coarse chunk can compute itself: the generator is pure, and edits are in the `EditStore`.
  - Requirements: (a) knowing which faces border a finer node, and (b) at most a one-level jump across a face, a 2:1-balanced selection. It is unknown whether `lod::select` already guarantees (b), and Kazhdan shows that enforcing it can roughly double the node count in adaptive (curvature-driven) trees. In a distance-driven LOD it is normally cheap.
- **Kazhdan's edge-trees are the general answer** (any depth jump, any octree) but need a global octree view and produce polygons that need triangulating. They are a poor fit for chunks built independently on worker threads.
- **DMC (Schaefer & Warren) is the most expensive option** per MDC's authors, and it can lose topology (Kazhdan's pelvis). It is not attractive for cave-heavy terrain.

### Gaps
- Shu 1995 and Shekhar 1996 primaries were not read; their descriptions come from Westermann, CMS and search snippets.
- Neither Westermann nor any other source gave numbers on seam triangle cost relative to Transvoxel.
- I found no paper that evaluates these methods on streamed, edited terrain.

## 4. Comparison to primal MC with transition cells (Lengyel 2010): when is switching mesher worth it?

### Takeaway
Switching to a dual mesher does not remove the seam problem in a chunked, streamed engine. DC, surface nets and DMC are crack-free only when both sides of a face are contoured together; chunked dual engines (Gildea) still need neighbour-dependent seam meshes and still report seam holes. Transition cells (Lengyel) are the primal analogue of Westermann's coarse-side fix, and they suit a primal edge-vertex mesher like ours. A switch is worth it only for other reasons: sharp features via QEF, fewer triangles from octree simplification, or GPU-friendliness.

### Cited Findings
- Transvoxel inserts "special transition cells in between regular cells along the boundary" between data at one resolution and data "sampled at exactly half that resolution". Each considers "only nine samples of the high-resolution data", giving 512 cases in 73 classes, and "only local voxel data is required for each transition cell". — [transvoxel.org](https://transvoxel.org/)
- Westermann's 1999 fix (unchanged fine cells; coarse-cell triangles re-fanned through the fine face's crossings; 256-case table; one-level jump) is the same structural idea a decade earlier. — [Westermann et al. 1999](https://www.cs.cit.tum.de/fileadmin/w00cfj/cg/Research/Publications/1999/visual99.pdf)
- Dual methods' crack-freeness comes from contouring minimal edges over the leaves on both sides. — [Ju et al. 2002](https://www.cs.wustl.edu/~taoju/research/dualContour.pdf); [Schaefer & Warren 2004](https://people.engr.tamu.edu/schaefer/research/dmc.pdf)
- In a chunked engine, those dual methods still need cross-chunk seams built from neighbour nodes at the neighbour's LOD, and the author calls them "not 100% happy". — [Gildea 2015](https://ngildea.blogspot.com/2015/03/engine-overview.html)
- Primal methods guarantee that the surface passes through every crossing edge; dual extraction on the dual grid does not, which can cause topological artefacts. — [Kazhdan et al. 2007](https://hhoppe.com/unconstrainediso.pdf)
- The bonsairobo discussion judged Transvoxel "probably easier" than inventing surface-nets stitching. — [building-blocks#26](https://github.com/bonsairobo/building-blocks/issues/26)

### Inferences
- **Case for staying primal.**
  - The mesher, tests (`chunks_mesh_seamlessly`, edge-exact vertices), culling (`triangle_spaces`, rock cells), flat-shaded stone and `crossing_t` contract all assume vertices on grid edges.
  - A dual mesher changes all of that, and still needs a seam system in a chunked world.
  - The lowest-risk route that closes cave mouths correctly is a primal transition scheme: Transvoxel, or a Westermann-style coarse-side re-fan.
- **When switching would pay.**
  - Sharp features: hard rock edges reproduced by QEF without the flat-shading hack.
  - Heavy triangle reduction from octree simplification, which MDC makes manifold.
  - Neither is a seam argument, and the project memory notes the GPU is fragment-bound and triangles are cheap.
- **Unverified recollections of Lengyel's dissertation** (not confirmed in this session):
  - transition cells occupy a slice of the coarse cell next to the face;
  - regular vertices near the face are pushed inward by a secondary position;
  - the per-face transition meshes are built and stored separately, then enabled at draw time.

  If correct, this is what lets Transvoxel chunks avoid rebuilding when a neighbour's LOD changes. Check against the dissertation or the other researchers' notes.

### Gaps
- I did not read Lengyel's dissertation or the 2010 JGT paper in this session.
- I found no head-to-head benchmark (triangle count, build time) of Transvoxel against chunked DC seams.

## 5. Which methods keep chunks independent, and which need neighbour data at build time?

### Takeaway
With a pure generator, "needs neighbour data" splits in two. Some methods need the neighbour's *samples*, which a chunk can compute itself, so it stays independent. Others need the neighbour's *LOD or mesh state*, which creates a rebuild dependency.
- **Fully independent:** skirts; the Transvoxel-style per-face transition meshes toggled at draw time (if as recalled above).
- **Needing the neighbour's LOD at build time,** so the coarse or fine chunk is rebuilt when it changes: Westermann re-fan, Shekhar projection, CMS.
- **Needing neighbour mesh or octree nodes,** so a seam is rebuilt whenever either side's LOD or data changes: Gildea DC seams, surface-nets stitch meshes.
- **Needing a global octree:** Kazhdan edge-trees, DMC, Weber stitch cells across a whole AMR hierarchy.

### Cited Findings
- **Gildea's DC seams:** the seam needs leaves from 7 neighbours "at the neighbour's current LOD". When a chunk changes, a neighbour's seam "may need to be updated too". LOD switches and edits trigger seam rebuilds on a background thread, and edit boxes are padded so neighbouring seams refresh. — [Gildea 2014](https://ngildea.blogspot.com/2014/09/dual-contouring-chunked-terrain.html); [Gildea 2015](https://ngildea.blogspot.com/2015/03/engine-overview.html)
- **Surface-nets boundary meshes:** they need samples from up to 9 chunks per face, at mixed LODs. — [building-blocks#26](https://github.com/bonsairobo/building-blocks/issues/26)
- **Same-LOD surface nets:** they only need a 1-voxel padding copied from neighbours, and positive faces are skipped. — [fast-surface-nets docs](https://docs.rs/fast-surface-nets/0.2.1/src/fast_surface_nets/lib.rs.html)
- **Westermann:** the coarse cell adapts its extraction, and fine cells are unchanged, "in order to minimize the information that has to be inquired from neighboring cells". It needs the fine face's crossings and a one-level jump. — [Westermann et al. 1999](https://www.cs.cit.tum.de/fileadmin/w00cfj/cg/Research/Publications/1999/visual99.pdf)
- **CMS:** the coarse cell's transition face uses the fine neighbours' face segments, so a cell's mesh depends on its neighbours' subdivision. CMS's own claim of "eliminates inter-cell dependency" refers to the 3D feature step, not to octree subdivision. — [Ho et al. 2005](https://www.csie.ntu.edu.tw/~cyy/publications/papers/Ho2005CMS.pdf)
- **Kazhdan:** iso-edges are copied from finer face-adjacent leaves, and edge-trees span the octree, so it needs global octree topology. — [Kazhdan et al. 2007](https://hhoppe.com/unconstrainediso.pdf)
- **Transvoxel:** "only local voxel data is required for each transition cell". — [transvoxel.org](https://transvoxel.org/)

### Inferences
- **For our engine,** the fine face's samples are available to any chunk: the generator is pure, and edits come from `EditStore` / `Overlay` at step 1. A coarse node can therefore build fine-resolution transition geometry for any of its faces without waiting on the neighbour's build.
  - The only coupling left is the neighbour's level, which `lod::select` knows before builds start.
  - Building all 6 per-face transition variants with every coarse node, then enabling them at swap time, removes even that coupling.
  - Cost: extra build work and memory for faces that never border a finer node.
- **Caveat: edits.** Our coarse nodes lay edits on their lattice (`lay_over_step`), but a transition face must use step-1 edited samples. A transition variant built before an edit on that face goes stale, which means remeshing the coarse neighbour's transition, as `TerrainLod::edited` already marks coarse nodes stale.
- **Caveat: density ramp.** Our density ramp is `density_from_distance(distance / step)`, so the same world point can get slightly different crossing positions at different steps. Transition vertices on the shared face must be computed at the fine step (as Westermann and Transvoxel do), or a sub-cell gap reopens.
- **Seam ownership.** A Gildea-style "each chunk draws part of the seam" scheme maps poorly onto `swap` (retire old nodes only once all overlapping new ones are built): every swap would also have to rebuild the seams of up to 7 non-swapping neighbours.

### Gaps
- I could not confirm from a primary source whether Transvoxel's transition meshes are per-face and toggleable at draw time; see section 4.
- I did not check whether `lod::select` produces at most one level of difference across a face. This needs a code check: Westermann and Transvoxel both assume it.
