---
status: current
updated: 2026-12-28
---

# Tools for designing terrain: what they show, and what the lab lacks

## Question

What do tools for procedural terrain show and let you do, so that a new cliff, hill or biome can be
tried in seconds? Which few things would help `crates/lab` most?

## Answer

The common loop is: a curve that remaps a noise or a height, a preview of that one stage, the result
in 3D or in section, and a quick way back. The lab has the map, the section, coarse-first drawing and
a mute per layer ([plan](../plans/world-lab.md), `crates/lab/src`). In order, it lacks:

1. A height curve per layer, with the noise's histogram behind it.
2. Before and after, solo, and a section at true scale.
3. A 3D patch.
4. A sheet of seeds.

Nothing here was built or timed. Numbers are marked *reported* or *estimated*; none is
*measured here*.

## What the tools show

| Tool | Curve or remap | Preview | Other |
|---|---|---|---|
| misode (web) | no spline editor found by file name | density slices from the side or above, or voxels; noise settings as a side section; biomes from above | random seed button, hover values |
| Gaea | Curve node: spline, absolute or relative to the input's range, "Fit Curve" | 2D and 3D, 512 to 4096 | lock the view on one node |
| World Machine | curve: linear, cubic, monotone cubic (default) | a preview per device, then a build | terrace device, mask inputs |
| Houdini | Remap: input range (computed), output range, ramp | elevation colours, masks as tints | terrace node with fade and mask |
| Voxel Plugin | not looked at | any node, by axis plane, with a depth slider | normalize toggle, resolution, hover, ruler |
| Godot Voxel Tools | a Curve node exists | `SdfPreview` node: a 2D slice, fixed or coloured range | |
| FastNoise2 | not looked at | 2D texture and heightmap, 3D mesh | the game reloads the tree the editor has selected |
| Sebastian Lague | `AnimationCurve` on noise, times a height | noise map or mesh at a chosen LOD | redraws on each change |

- **misode.** The density preview has `side`, `top` and `3d` modes, a 4-pixel sample (*reported*),
  a random seed with no field to type it, and a colour range symmetric about 0
  ([DensityFunctionPreview.tsx][mi-df]). Its 3D mode is 16 × 256 × 16 voxels of one grey
  (*reported*, same file). The noise settings preview is an X–Y section with block and density on
  hover ([NoiseSettingsPreview.tsx][mi-ns]). The biome preview is a map at a chosen Y, coarse first
  and finer after 300 ms (*reported*) ([BiomeSourcePreview.tsx][mi-bs]). The repository has no file
  with "spline" in its name ([file list][mi-tree]).
- **In-game.** jacobsjo's Worldgen Devtools reloads worldgen data in a running world, regenerates
  the chunks round you, reports density at a position, times generation steps and keeps two game
  instances at one position to compare them ([mod page][wd]).
- **Gaea.** [Curve][gaea-curve], [Lock Preview][gaea-lock], [viewport and resolution][gaea-ui].
- **World Machine.** [Curves][wm-curves]: drag, add and delete points, or sketch.
  [Terrace][wm-terrace]: method (Simple, Sharp, Smooth), count, shape, layering, mask; "Simple" gives
  vertical walls.
- **Houdini.** [Workflow][hou-flow] (the remap curve also tells the height distribution),
  [Remap][hou-remap] ("Compute Range"), [Visualize][hou-vis], [Terrace][hou-terrace].
- **Voxel Plugin.** [Graph preview][vp].
- **Godot.** [Generators][godot-gen], [node list][godot-graph].
- **FastNoise2.** [README][fn-readme]; [editor IPC][fn-ipc]: shared memory, the game polls and
  rebuilds its generator. Node trees are also copied out as strings
  ([getting started][fn-start]).
- **Lague.** [HeightMapGenerator.cs][sl-gen], [HeightMapSettings.cs][sl-set],
  [MapPreview.cs][sl-prev]. The whole model is `curve(noise) × multiplier`.
- **No Man's Sky.** A 2014 report: bots wander the worlds and send screenshots back for review
  ([MIT Technology Review][nms-tr]). Sean Murray's GDC 2017 talk covers testing
  ([abstract][nms-gdc]); the video was not watched.

## Which views matter

| View | In the lab | Worth it | Cost (*estimated*) |
|---|---|---|---|
| Map from above | yes | | |
| Height section | yes, heights stretched to the window | add "true scale": a cliff can't be judged stretched | very small |
| Curve with histogram | no | yes, first | medium |
| Mute a layer | yes (`active`) | | |
| Solo a layer | no | yes, with the curve | small |
| Before and after | no ("Undo all" loses the change) | yes: hold a key to see the saved values | small: a second `WorldGen` of `Doc::saved`, a second picture |
| 3D patch | no | yes | medium to large |
| Seed sheet | one seed at a time | later | small: N coarse maps |

A spot for testing must be far from the start. Within 600 to 1500 units the generator blends to
its old weights and a neutral climate, hills are calmed within 140 to 420, and great peaks begin at
1200 to 2400 (`generator/shape.rs`). The lab's map opens at the start (`map_view.rs`).

## Cliffs, terraces and hills from a curve

`height = curve(noise) × layer height × where-weight`. Points are (noise value, share of the height).

| Shape | Curve |
|---|---|
| Rolling hills | a gentle S, or straight |
| Flat valleys, pointed hills | convex, like a power above 1 ([Red Blob][rb]) |
| Plateau with a cliff | flat, a short steep rise, flat (the lab's "plateaus" kind is this, fixed) |
| Terraces | several of those in a row; or rounding to levels ([Red Blob][rb]) |
| Cliff with a talus foot | gentle, concave, then steep, then flat |

Pitfalls:

- **The ends go unused.** A noise "of -1 to 1" need not spread over that range as one wants, and
  summing octaves changes the spread ([Red Blob][rb]). Lague's global mode has to guess the highest value and rescale
  ([Noise.cs][sl-noise]). Atlas divides `fbm2` by the sum of amplitudes (`noise.rs`), so its tails
  are thin. How thin was **not measured**. The histogram shows it; Gaea's "Fit Curve" is the other
  answer.
- **Steepness is not in the curve alone.** The ground's slope is the curve's slope × the noise's
  gradient × the height. The same curve makes a cliff at layer size 100 and a ramp at 1000. The
  editor should say the slope that results (from the map's `Cell::slope`, which is there).
- **Walls thinner than a sample** (*estimated*, from the code, not tried). The generator is a height
  field: slope by central differences, density by `(h − y) / √(1 + slope²)`
  (`generator.rs`, `columns_of`). A rise over less than one sample becomes a one-cell wall whose
  outline follows the sample grid. Coarse levels sample every 2, 4, 8 units, so narrow ledges vanish
  or jump between levels. Houdini's docs say its terraces look artificial from hard edges and advise
  a little blur or erosion ([Terrace][hou-terrace]).
- **Contour rings.** A curve on a noise puts every cliff on a contour line of it. `terrace()` in
  `generator/shape.rs` already answers this: a 70-unit noise added to the input, and a riser share
  varying by place (12 to 32% of a step, read from the code). A curve layer needs the same two:
  jitter on the input, and a second noise for where and how high.
- **Layer cliffs are smooth.** The 3D roughness that hollows and overhangs cliffs is scaled by
  `Shape.rock`, which comes from mesas, the start's peaks and high mountains only; layers add to
  the height and leave `rock` as it was (`generator/shape.rs`, `generator/caves.rs` `rough`). A layer
  would need a `rock` setting that raises it where its slope is high. Such cliffs still turn to stone
  above slope 1.25 (`generator.rs`, `top`).

## Storing and evaluating the curve

| Kind | By hand | Overshoot | Stored |
|---|---|---|---|
| Piecewise linear | easiest | none | points |
| Monotone cubic (Fritsch–Carlson) | as easy: points only | none | points; slopes computed |
| Hermite with slopes (Minecraft, Unity, Godot) | points and handles | possible | points and slopes |

- Minecraft's spline is a cubic Hermite with a derivative per point, going on in a straight line past
  the ends ([deepslate's CubicSpline.ts][ds], a reimplementation).
- Unity's "Clamped Auto" sets tangents so as not to overshoot; a hand-set tangent leaves that mode
  ([manual][unity]). Godot warns that tangents can carry a curve past its points
  ([Curve][godot-curve]).
- World Machine's default is monotone cubic ([Curves][wm-curves]). Its method: average the
  neighbouring secants, zero at turns, then limit each tangent ([Wikipedia][fc]). The first
  derivative is continuous; a segment's steepest slope can exceed its secant's (up to about 3 times,
  from that limit).

**For atlas:** monotone cubic, input fixed at -1..1 (0..1 for ridges), at most 8 segments, and a
"corner" mark on a point for a sharp lip. No tangent handles.

**SIMD cost** (*estimated*). `Lanes` has `look(&[f32; 8], i)`, a permute on AVX2 (`lanes.rs`). Find
the segment by adding up `x ≥ knot` comparisons, look up its start and four coefficients, three
multiply-adds: some tens of instructions per eight columns, small beside one octave of noise and
far below a column's whole noise. Work out the coefficients once, in `WorldGen::new`. Keep it
`inline(always)`, no closure (the trap in [the memory file](../memory/generator.md)). The fast fill
and the bounds take the land from column heights, so they need nothing new.

## Keeping previews fast

- **Coarse first, then fine; newest request only; off the UI thread.** The lab does all three
  (`work.rs`, `map.rs`, `cut.rs`), as misode's biome preview does the first ([source][mi-bs]).
- **Only the changed part.** No page read says how a tool caches the unchanged stages. For the lab
  it would mean keeping the raw noises per cell so that a curve drag only remaps. Not worth it before a drag is felt to lag: slope,
  top material and the summits' easing are recomputed anyway. The map's time was **not measured**.
- **Fewer samples while moving.** Voxel Plugin has a resolution setting for this ([preview][vp]); a
  3D patch can show level 1 (step 2) while dragging and level 0 on release.

## The 3D patch

The pieces exist: `atlas_world::lod::node_buffer` and the mesher (`flying_edges::mesh_chunk`), both
free of the game. 256 units is 4 × 4 level-0 chunk footprints.

*Reported* ([chunk-speed](chunk-speed.md), "Together"): a level-0 chunk's columns 0.9, samples 3.1,
mesh 1.1 ms. *Estimated*, at 2 to 3 chunks of height a footprint: 0.16 to 0.25 s on one core, some
tens of ms on the lab's threads, before upload; level 1 about a fifth of that. Triangles: about
150,000 to 250,000 (*estimated*).

| Way | Gives | Costs (*estimated*) |
|---|---|---|
| A. GL paint callback in the lab | orbit in the same window, at once | 300 to 450 lines: shader, camera, buffers. Set `NativeOptions::depth_buffer`, 0 by default ([eframe][ef]); egui's [glow example][eg] shows the callback and no depth |
| B. The game reloads `generation.yaml` | the real look: materials, trees, light | rebuilding every chunk, caches and saves of a changed world; size not looked into |
| C. As now: copy the command, start the game | the real look | nothing; a restart each try |

A fits a quick shape test. B is what Devtools and FastNoise2's IPC do, and is the better second
step if looks matter more than speed.

## Overhangs, briefly

A height field has none. The usual additions are 3D noise added to the density, and sampling the
density at a warped place: a low-frequency, strong warp gives arches and caves
([GPU Gems 3, ch. 1][gems]; warping as `f(p + h(p))`, [Quilez][iq]). Atlas has the first, weakly, on
`rock` only (above). A warp that varies with height breaks "one height per column", on which the
lab's layers, the fast fill and the bounds rest; leave it until a rock setting on layers proves too
tame.

## What to build, in order

1. **Curve per layer.** An optional `curve` on a layer (absent: the same world, check the digest);
   evaluation in `generator/layers.rs`; read and write in `crates/files`; a widget in the lab (drag,
   add, delete points) over a histogram of that layer's noise in the map's area, with the resulting
   slope. Add `jitter` and `rock` to the layer with it, or cliffs come out as smooth contour rings.
   The layer noises are private (`noise_of`), so the lab needs a way to ask for them. *Estimated*
   400 to 600 lines.
2. **Before and after, solo, true scale.** All in the lab. Solo mutes the other layers for the
   preview only and is not saved. *Estimated* under 150 lines.
3. **3D patch (way A)**, round the map's centre, redrawn on release. *Estimated* 300 to 450 lines.
4. **Seed sheet**: 6 or 9 small maps of one place; click one to take its seed. *Estimated* about
   100 lines. A landform that looks good on one seed may not on another, but with 1 to 3 in place,
   changing the seed by hand covers most of it.

Biomes as data is a separate matter and not covered here.

## Not found or not checked

- No tool page read documents a comparison view or a seed sheet. Both suggestions are ours.
- A histogram behind a curve: World Creator's curve page lists one, but only its headings could be
  read; Houdini's docs only say the remap curve tells the height distribution.
- Unreal's curve editor page gave no text. FastNoise2's editor UI is documented thinly; its source
  was not read. Snowcapped (jacobsjo) was not opened.
- Developers' talks on iteration: none watched. Nothing solid on how No Man's Sky's developers tune
  a landform.
- The Fritsch–Carlson paper was not opened; the method is cited from Wikipedia.
- Web pages were read through a summarising fetcher, so code details of misode and deepslate are
  its account of the files.

## Sources

- misode: [density preview][mi-df], [noise settings preview][mi-ns], [biome preview][mi-bs], [file list][mi-tree]; [deepslate spline][ds]
- [Worldgen Devtools][wd]
- Gaea: [Curve][gaea-curve], [Lock Preview][gaea-lock], [interface][gaea-ui]
- World Machine: [Curves][wm-curves], [Terrace][wm-terrace]
- Houdini: [workflow][hou-flow], [Remap][hou-remap], [Visualize][hou-vis], [Terrace][hou-terrace]
- [Voxel Plugin preview][vp]; Godot Voxel Tools [generators][godot-gen], [graph nodes][godot-graph]
- FastNoise2: [README][fn-readme], [IPC][fn-ipc], [getting started][fn-start]
- Lague: [generator][sl-gen], [noise][sl-noise], [settings][sl-set], [preview][sl-prev]
- [Red Blob Games][rb], [GPU Gems 3][gems], [Quilez on warping][iq]
- Curves: [Unity][unity], [Godot][godot-curve], [monotone cubic][fc]
- No Man's Sky: [MIT Technology Review][nms-tr], [GDC abstract][nms-gdc]
- 3D in egui: [NativeOptions][ef], [glow example][eg]

[mi-df]: https://raw.githubusercontent.com/misode/misode.github.io/master/src/app/components/previews/DensityFunctionPreview.tsx
[mi-ns]: https://raw.githubusercontent.com/misode/misode.github.io/master/src/app/components/previews/NoiseSettingsPreview.tsx
[mi-bs]: https://raw.githubusercontent.com/misode/misode.github.io/master/src/app/components/previews/BiomeSourcePreview.tsx
[mi-tree]: https://api.github.com/repos/misode/misode.github.io/git/trees/master?recursive=1
[ds]: https://raw.githubusercontent.com/misode/deepslate/main/src/math/CubicSpline.ts
[wd]: https://modrinth.com/mod/worldgen-devtools
[gaea-curve]: https://docs.gaea.app/reference/nodes/modify/curve.html
[gaea-lock]: https://docs.gaea.app/ui/graph/basic-workflow/lock-preview.html
[gaea-ui]: https://docs.gaea.app/ui/index.html
[wm-curves]: https://help.world-machine.com/topic/device-curves/
[wm-terrace]: https://help.world-machine.com/topic/device-terrace/
[hou-flow]: https://www.sidefx.com/docs/houdini/heightfields/workflows.html
[hou-remap]: https://www.sidefx.com/docs/houdini/nodes/sop/heightfield_remap.html
[hou-vis]: https://www.sidefx.com/docs/houdini/nodes/sop/heightfield_visualize.html
[hou-terrace]: https://www.sidefx.com/docs/houdini/heightfields/terracing.html
[vp]: https://voxelpluginvitedocs.pages.dev/2.0p6/knowledgebase/editor-workflows/using-graphs/graph-preview
[godot-gen]: https://voxel-tools.readthedocs.io/en/latest/generators/
[godot-graph]: https://voxel-tools.readthedocs.io/en/latest/api/VoxelGraphFunction/
[godot-curve]: https://docs.godotengine.org/en/stable/classes/class_curve.html
[fn-readme]: https://raw.githubusercontent.com/Auburn/FastNoise2/master/README.md
[fn-ipc]: https://github.com/Auburn/FastNoise2/wiki/Node-Editor-IPC
[fn-start]: https://github.com/Auburn/FastNoise2/wiki/Getting-started-using-FastNoise2
[sl-gen]: https://raw.githubusercontent.com/SebLague/Procedural-Landmass-Generation/master/Proc%20Gen%20E21/Assets/Scripts/HeightMapGenerator.cs
[sl-noise]: https://raw.githubusercontent.com/SebLague/Procedural-Landmass-Generation/master/Proc%20Gen%20E21/Assets/Scripts/Noise.cs
[sl-set]: https://raw.githubusercontent.com/SebLague/Procedural-Landmass-Generation/master/Proc%20Gen%20E21/Assets/Scripts/Data/HeightMapSettings.cs
[sl-prev]: https://raw.githubusercontent.com/SebLague/Procedural-Landmass-Generation/master/Proc%20Gen%20E21/Assets/Scripts/MapPreview.cs
[rb]: https://www.redblobgames.com/maps/terrain-from-noise/
[gems]: https://developer.nvidia.com/gpugems/gpugems3/part-i-geometry/chapter-1-generating-complex-procedural-terrains-using-gpu
[iq]: https://iquilezles.org/articles/warp/
[unity]: https://docs.unity.com/en-us/engine/current/manual/animation-section/animation-mecanim/animation-clips/animation-editor-guide/editing-curves
[fc]: https://en.wikipedia.org/wiki/Monotone_cubic_interpolation
[nms-tr]: https://www.technologyreview.com/2014/07/22/12940/no-mans-sky-a-vast-game-crafted-by-algorithms/
[nms-gdc]: https://gdcvault.com/play/1024514/Building-Worlds-Using
[ef]: https://docs.rs/eframe/0.33.0/eframe/struct.NativeOptions.html
[eg]: https://raw.githubusercontent.com/emilk/egui/main/examples/custom_3d_glow/src/main.rs
