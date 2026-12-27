# The atlas knowledge base

Every doc, by what it is for. To work on the code, start with `docs/memory/`.

| Folder | Holds | Trust it for |
|---|---|---|
| `memory/` | how the code works now, a file per topic | the present |
| `guides/` | how to do something | the present |
| `plans/` | work proposed, agreed or open; finished plans in `plans/done/` | what is intended |
| `decisions/` | one page per choice: what, why, what it replaced | why |
| `design/` | the notes things were built from, with "As built" sections | the reasoning then |
| `research/` | what others do, and measurements | sources and numbers of their date |

Each doc starts with front matter: `status`, `updated`, and where useful `code` (paths it
describes), `now` (the memory file with the present state) or `superseded_by`.
Statuses: `current`, `in rework`, `proposed`, `agreed`, `open`, `built`, `done`,
`superseded`. `scripts/check_docs.py` checks links, front matter and this index.

## Memory

- [structure](memory/structure.md): crates, layers, wiring, loading, where the tests are
- [voxel](memory/voxel.md): samples, signs, corner numbers
- [mesher](memory/mesher.md): flying edges
- [generator](memory/generator.md): land, caves, biomes, mountains
- [lod-streaming](memory/lod-streaming.md): nodes, selection, seams, mesh memory
- [window-edits](memory/window-edits.md): the moving window, edits
- [saves](memory/saves.md): the data folder, chunk files, formats
- [culling](memory/culling.md): what is out of sight
- [foliage](memory/foliage.md): trees, grass, far trees
- [rendering](memory/rendering.md): vertices, textures, light
- [play-dev](memory/play-dev.md): settings, camera, cursor, developer tools

## Guides

- [commands](guides/commands.md): every command, launch option and script
- [writing-code](guides/writing-code.md): Rust that agents and people get right; rust-analyzer
- [agent-workflow](guides/agent-workflow.md): the chat, agents, branches, setting up a machine
- [perf-tooling](guides/perf-tooling.md): recording, replay, Tracy, benchmarks
- `tools/README.md`: the Python tools (a uv project); the texture maker

## Plans

- [repo-and-agent-workflow](plans/repo-and-agent-workflow.md): this structure, smaller files, branches (agreed)
- [agent-workflow-2](plans/agent-workflow-2.md): working by chat on two machines, context, one writer, checks in git and CI (agreed)
- [chunk-speed](plans/chunk-speed.md): chunks made and shown sooner, the same world (agreed, an experiment)
- [culling-speed](plans/culling-speed.md): how fast the culling pass can be (agreed, an experiment)
- [graphics](plans/graphics.md): the graphics plan, read first: look, shared design, budget, order, questions (proposed)
- [graphics-checklist](plans/graphics-checklist.md): the graphics work: the brief, your decisions and what is done (open)
- [graphics/art-guide](plans/graphics/art-guide.md): the style on one page: rules, colours, light, textures, plants, how to judge (proposed)
- [graphics/art-colour](plans/graphics/art-colour.md): colour, lightness and haze in detail (proposed)
- [graphics/art-textures](plans/graphics/art-textures.md): a brief for every texture, sources and licences (proposed)
- [graphics/art-plants](plans/graphics/art-plants.md): plant shapes, colours and the 12 variants (proposed)
- [graphics/lighting](plans/graphics/lighting.md): vertex light and vertex shadows, ambient occlusion (proposed)
- [graphics/renderer](plans/graphics/renderer.md): the game's own pipelines on Bevy 0.20, sky, texture settings (proposed)
- [graphics/vegetation](plans/graphics/vegetation.md): trees and bushes (proposed)
- [graphics/look](plans/graphics/look.md): textures, colours, sky and haze (proposed)
- [culling-metadata](plans/culling-metadata.md): the culling by `words`: the brief it was built from, and where it stands (agreed)
- [launch-config](plans/launch-config.md): launch options, config files, one data folder (agreed)
- [object-visibility](plans/object-visibility.md): trees, buildings and hanging things that reach into a shown chunk (agreed)
- [far-chunks](plans/far-chunks.md): far chunks to 5 km, drawn without the culling (agreed)
- [ideas](plans/ideas.md): blending textures by a mask (proposed); far chunks on disk (built)
- [water](plans/water.md): water again, a new way (proposed)
- [chunk-storage](plans/chunk-storage.md): how chunks are kept, packed, simulated and saved within a memory limit (proposed)
- [chunk-records](plans/chunk-records.md): one record per chunk for culling and storage: metadata, marks, how a chunk cools (proposed)
- [caves-drawn](plans/caves-drawn.md): caves out of sight are still drawn (open, asderman43/atlas#3)
- [2026-12-fps-and-fixes](plans/done/2026-12-fps-and-fixes.md): frame rate and fixes (done)
- [split-regions](plans/done/split-regions.md): `regions.rs` into a folder (done)
- [split-foliage](plans/done/split-foliage.md): `foliage.rs` into a folder (done)

## Decisions

- [2026-12-07 no water](decisions/2026-12-07-no-water.md)
- [2026-12-07 no character or sound](decisions/2026-12-07-no-character-or-sound.md)
- [2026-12-12 no sky or weather](decisions/2026-12-12-no-sky-or-weather.md)
- [2026-12-22 no skirts](decisions/2026-12-22-no-skirts.md)
- [2026-12-25 culling lessons](decisions/2026-12-25-culling-lessons.md): lose nothing first, then an over-draw budget, then time; what feels like a hack (proposed)
- [2026-12-26 Bevy 0.20](decisions/2026-12-26-bevy-0-20.md): what acts differently, before and after, why the slowest frames are slower
- [2026-12-26 far chunks](decisions/2026-12-26-far-chunks.md): to 5 km without the culling; what was tried and dropped

## Design

- [art-direction](design/art-direction.md): the look aimed for
- [structure](design/structure.md): why a workspace of crates
- [world-and-lod](design/world-and-lod.md): a generated world, LOD, the moving window
- [flying-edges](design/flying-edges.md): the mesher and the terrain textures
- [transvoxel-face-ambiguity](design/transvoxel-face-ambiguity.md): our triangle table against Transvoxel's
- [regions](design/regions.md): large-scale variety
- [biomes](design/biomes.md): climate and where it shows
- [caves-and-mountains](design/caves-and-mountains.md): the deep world, darkness, materials, peaks
- [cave-lod](design/cave-lod.md): caves not built until seen
- [foliage](design/foliage.md): trees and grass
- [far-trees](design/far-trees.md): impostor cards and crossfades

## Research

- [lod-seams](research/lod-seams.md): closing cracks between levels; raw notes in `research/lod-seams-notes/`
- [frame-pacing](research/frame-pacing.md): hitches and GPU time, measured
- [cave-occlusion](research/cave-occlusion.md): hiding unseen caves (superseded); raw notes in `research/cave-occlusion-notes/`
- [culling-metadata](research/culling-metadata.md): one small metadata per chunk for terrain out of sight: candidates and their numbers
- [chunk-speed](research/chunk-speed.md): how fast a chunk is made and shown: what was tried, what made chunks pop in, why not a hundred times
- [culling-speed](research/culling-speed.md): how fast the culling pass can be: what was tried, and why not a hundred times
- [seam-alternative](research/seam-alternative.md): closing seams between levels: the ways, timed, and why chunks close themselves off
- [mesh-speed](research/mesh-speed.md): how fast a chunk can be meshed: what was tried, what it took, and why not a hundred times
- [object-visibility](research/object-visibility.md): which objects to draw when chunks are hidden: seven ways and their numbers
- [objects-visibility-rules](research/objects-visibility-rules.md): which objects other engines draw when visibility is known per cell
- [objects-unbuilt-chunks](research/objects-unbuilt-chunks.md): knowing the objects of chunks that are not built
- [bevy-render](research/bevy-render.md): what Bevy 0.20 already does for the game's drawing, and what an own renderer would add
- [light-updates](research/light-updates.md): how games update light and shadow after digging, and which fits atlas
- [objects-drawing](research/objects-drawing.md): merged meshes or instances in Bevy 0.16, and what is multi-drawn
- [culling-metadata-encodings](research/culling-metadata-encodings.md): small encodings of what a chunk lets through, from the literature
- [culling-metadata-sampling](research/culling-metadata-sampling.md): finding what is in sight by lines, and streaming by it, from the literature
- [chunk-memory](research/chunk-memory.md): what to keep of a chunk so it need not be generated again: formats, sizes, how often one comes back
- [chunk-generation](research/chunk-generation.md): where the time of making a chunk goes, and ways to cut it
- [lod-loading](research/lod-loading.md): the order chunks are built in, where a hole can show, and how others hide the wait
- [terrain-texturing](research/terrain-texturing.md): what the terrain's texturing costs, measured, and the least it can
- [texture-repetition](research/texture-repetition.md): hiding that a texture repeats, at about one sample a pixel
- [texture-projection-edges](research/texture-projection-edges.md): the edges where two sides' textures meet
- [chunk-compression](research/chunk-compression.md): the fastest ways to pack samples and meshes, for memory and disk; raw notes in `research/chunk-compression-notes/`
- [simulated-chunks](research/simulated-chunks.md): how others keep, step and save chunks with a running simulation
- [chunk-scheduling](research/chunk-scheduling.md): memory limits, sharing cores, late ticks and safe saving
- [culling-next-datatypes](research/culling-next-datatypes.md): what a chunk could keep next, and a brief to start the search from
- [vertex-lighting](research/vertex-lighting.md): per-vertex light with sun shadows from mountains that are not built, ambient occlusion, torches
- [ps2-look](research/ps2-look.md): the PS2-era look: the reference pictures, what the old games did, and numbers for a style guide
- [trees-and-bushes](research/trees-and-bushes.md): instanced higher-poly trees and bushes in a PS2 look: levels, budgets, leaf cards, 12 variants a species
- [grass](research/grass.md): how much grass can be drawn how far: rings, a storage-buffer design, estimates and the experiment
- [graphics-baseline](research/graphics-baseline.md): how things are lit and drawn before the graphics plan, why mountains cast no shadow, and measured numbers

## Culling, not sorted yet

These stay where they are until the culling rewrite lands, then go to `design/` or an
archive:

- [culling](culling.md), [visibility](visibility.md), [cave-mouths](cave-mouths.md)
- [occluder/](occluder/README.md): [policies](occluder/occluder-policies.md),
  [octant-walk](occluder/octant-walk.md), [octant-connectivity](occluder/octant-connectivity.md),
  [packed-spaces](occluder/packed-spaces.md), [sight-walk](occluder/sight-walk.md)
