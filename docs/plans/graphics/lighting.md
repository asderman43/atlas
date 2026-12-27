---
status: agreed
updated: 2026-12-27
branch: feature/vertex-lighting
---

# Graphics: vertex light and shadows

## Now

- **Agreed 2026-12-27** ("implement the lighting.md", no questions). Built on `feature/vertex-lighting`, with
  `feature/far-chunks` merged in: the plan needs Bevy 0.20 and the far chunks on disk.
- Task 5c is added: the design had cross-border light and torches, but no task built them.
- Task 1 done. **Trial 1 is only partly met** (*measured*): 2.3 to 3.6 ms a footprint, not 2; within 0.25 of the
  march 100 and 99 % at levels 0 and 1, 96 to 86 % at 2 to 6. For the speed pass: skip far samples that no
  summit under 720 could make count.
- Task 2 done: the near sweep (`atlas-mesh/src/sun.rs`); chunks and caps carry `s`. Trial 3: below, "Trials run last".
- Task 3 done: the terrain draws the light, without tone mapping; GPU 0.06 ms more (*measured*, best of 3, a
  mountain view). Trees came with task 6.
- Task 4 done: occlusion at levels 0 and, halved, 1 (`atlas-mesh/src/occlusion.rs`). **Trial 4 is not met**
  (*measured*, `chunk_speed`, against `71ee41e`): 3.3 ms added a chunk on average, 2.6 of it the land
  columns, which this run works out afresh for every chunk and the game once a footprint and level. The
  other 0.7: occlusion 0.6 to 0.9 ms at levels 0 and 1, sun and outlines about 0.5 at every level.
- Task 5a done: chunks built after an edit have it in their light (`atlas-world/src/land/edited.rs`). Unedited chunks build bit for bit as before, in the
  same time. With edits in reach a level-0 build works the land out afresh (3.3 ms, untouched 2.7) and,
  for rock outside it, sweeps the edits (0.7 ms) (*measured*, one core).
- Task 5b done: chunks an edit only shades are relit on the card, levels 0 and 1, caps too
  ([rendering](../../memory/rendering.md), "Relight"). *Measured*, GTX 1060, i5-9400F, release:
  - **Equal to a build:** read back after 123 edits in five rounds, no `s` more than 1 of 15 off, and
    at most 84 of 487,000 vertices off at all; the same on Vulkan and DX12. Pictures after a build, a dig
    and a load differ from a fresh start in the FPS counter only.
  - **Trial 5:** shadow 57 long over two chunks. A plan is ready a frame after the edit (17 to 19 ms at 60
    frames a second) and the card's pass is recorded in the next. The rest of it: below.
  - **Trial 7, met:** 0.39 ms of card time for 10,000 vertices (DX12 0.19); 2.3 us of CPU a mesh more on Vulkan;
    a plan 20 to 60 us for some 13 footprints, off the frame; 7.5 KB a chunk, and 512 bytes a changed brick;
    3 MB of video memory with every chunk built, 0.1 to 0.2 for edits; 1.7 MB of main memory; drawing no
    slower (2.21 against 2.20 ms); only chunks with changed samples meshed.
  - **Trial 7, not met:** a pass costs about 50 to 70 us of the render thread whatever is in it (DX12 110 to
    170), so one relit chunk alone is far over 5 us; DX12 takes 9 to 12 us a mesh more. The first edit in a
    place asks the generator for its footprints: 16 ms for 13, on the compute pool.
- Task 5c done: sky light crosses chunk borders and torches shine, levels 0 and 1, caps too
  ([rendering](../../memory/rendering.md), "Light over the borders"). *Measured*, same machine, release:
  - **Equal to a plain spread** through the joined world, read back after digs, builds, 40 torches put and taken
    and flights to three places, on Vulkan and DX12: no vertex of the ground off, of up to 1.8 million, in sky or
    torch light. **Caps are only near:** at most 1,830 of their vertices off, by up to 38 of 126, as their
    occlusion needs a normal they don't have.
  - **Flying** at 43 units a second (Vulkan): 330 of 815 new chunks needed the card, and 895 jobs were for
    chunks asked again. None was drawn before it was lit. 0.42 ms of card time a pass, about 0.19 a job; in the
    test above 0.87 to 0.98 (DX12) and 1.37 to 1.47 (Vulkan, **over the 1 ms**; perhaps a low clock, not looked into).
  - **The frame's thread:** 0.36 ms in the middle, 2.2 at 99 %, 2.7 at most. For the speed pass.
  - **Video memory 1.9 MB, not 100 KB:** the bits of one region alone are 110 KB, and four jobs run side by side.
  - **Not free over all open land:** a chunk is skipped only where nothing dark lies at its border, and caves
    do nearly everywhere: 40 % of new chunks went to the card on that flight. Over lower land it was 52 and 61 %
    before the last cut in which chunks are asked for; not flown again since.
  - **Seen, not solved:** where light runs out, some hard edges stand on a smooth cave wall. They follow very thin
    triangles beside a solid sample: their corners are nearly in one place, but each takes the light of its own open
    samples (`open_mean`), a level or two apart. Not at chunk borders. Changing it changes the mesher's rule too.
- Task 6 done: trees and cards have the light ([foliage](../../memory/foliage.md), "A tree has one light").
  *Measured*, same machine, release:
  - **The check:** the trees of a wood behind a mountain have the land test times the near test at every level; at most
    3 in a hundred stand in the sun at levels 0 to 5 (at 5 only two trees stand there, at 6 none); pictures near by, at 500, 1,300 and, as cards, 2,100 units
    show it dark, on Vulkan and DX12. After edits the trees with other light are those a build would change, to the bit.
  - **Built differently:** two values a tree, not one: the sun and the sky, or a tree under a roof would glow. The
    far chunks store both (a new version of the files). No tone mapping, as the ground has none.
  - **From mesh to card** a sunlit wood seen against the sun goes 3 % darker (luminance 121.8 to 118.6; without light 1 %
    brighter), its red leaves from 165 to 147: a card has less of a crown's lit top, though its baked normals are
    turned with the camera's height now. At that place most trees go, too, as before.
  - **Time:** 2 us a chunk at level 0, 9 at level 1, 23 to 35 from level 2 on, some 0.1 us a tree. A tree whose
    chunk isn't there costs 40 to 110 us, off the frame: a third of what finding it takes.
  - **Memory:** 4 bytes a vertex of a mesh (tree meshes 13 to 15 % larger: 19.4 to 22.4 MB in a dense wood), nothing in a
    card or in main memory a tree, but level 1's trees are now kept too, 52 bytes each. On disk 3 bytes a tree.
  - **Drawing** is 0.07 to 0.27 ms quicker (best of 3, three views), as trees do without tone mapping now.
  - **Not done:** torches don't light trees; natural rock in the chunk above a tree isn't seen; trees of level 2 and
    up wait for their next build after an edit, as their ground does.
- **Trials run last** (*measured*, 2026-12-27, same machine, release, Vulkan):
  - **Trial 3, not met by the builds alone: steps are seen** (met with task 5d, below). `chunk_speed -- borders`, 14 places and four with arches or tunnels put
    across borders. Off by over a quarter: level 0 0.13 % of 850,000 shared vertices, level 1 0.05 %. But most of those lie
    in dark caves; of the ones with sun on either side it is **1.8 and 0.9 %**, up to 3.8 at the start. Arches and
    tunnels add none at level 0, as edited rock is seen across borders. A straight edge of shade shows on grass
    at `(486, 66, 542)`.
    - **Cause:** in all 1,584 cases the chunk away from the sun is the brighter: a ray that leaves its buffer counts as
      lit, and natural rock in the neighbour (an overhang the height field doesn't know) is missed. The rock is
      near: at level 0 93 % of it within 16 samples, nearly all within 32.
    - **Level 0 beside 1** (nearest vertex within a unit): 0 to 0.9 % where there are deep caves, 3.8 to 5.6 at the start; of the
      sunny up to 16, on mountains. This has the two levels' different shapes in it too.
  - **Trial 5, met**, the time only by an estimate. A tower (leaning, its height not measured) with its shadow over a chunk border, saved and loaded: the picture
    is the live one but for up to 4 of 255 in 0.3 % of it, the same with the tower dug away. Dug away, only the hole's rim
    differs from untouched ground; loaded back (F9), at most 3 of 255 but for five pixels.
    - **Edit to picture:** the last change is in the frame that starts 49 to 50 ms after the last edit (five runs). Drawing and
      showing that frame is not in it: some 20 to 50 ms more (*estimated*), so 0.1 s has little room. A plan
      takes 17.5 ms, 39 at most.
    - **Late chunks** (`chunk_speed -- late`, 24 s of flight, digging all the time, three runs each): 3 of 66 late, 34 to 37 ms,
      the same with `--experiment norelight`; digging far off, 26 to 27 of 184 against 26 to 28. A build from before the light
      was not there to compare, and `norelight` has the light in its builds.
  - **Trial 6, met:** two views into the shadow of a mountain behind the camera, some 400 chunks not in memory, against
    `--all-chunks`: no pixel differs.
  - **Trees going from mesh to card** were as few before trees had light (`cb1b688`), in the same places, and tasks 1
    to 5 touched no file of the foliage: the thinning by level, not the light.
- Task 7 done: the memory docs.
- Task 5d done: natural rock shades over chunk borders, levels 0 and 1, caps too
  ([rendering](../../memory/rendering.md), "Shade from other chunks"). *Measured*, same machine, release:
  - **Built as:** the fed-in dark bits. A build leaves the lines its rock stops (3 bytes each); the CPU follows them into the
    other chunks and hands 1.5 KB of bits to the relight pass. Not a march through the neighbours' bits on the card: whether a chunk needs
    it has to be known on the CPU anyway, and from that the bits follow.
  - **Trial 3, met.** `chunk_speed -- borders`, of the vertices with sun on either side: level 0 from 1.77 to **0.02 %**, level 1 from 0.89 to
    **0.01 %**; at most 0.12 % at a place. That is the CPU's twin of it. Read back from the card after edits and at four places flown
    to: 0 of 5,800 to 11,600. The steps at `(486, 66, 542)`, `(467, 62, 511)`, `(182, 43, 16)` and `(3842, 456, 2937)` are gone.
  - **Level 0 beside 1** is hardly better (mountains 16.2 to 17.0 % of the sunny, the start 6.6 to 5.5): mostly the two levels' shapes.
  - **Equal to a march** through the joined world, every vertex and cap, on Vulkan and DX12: none more than 1 of 15 off, at most
    364 of 2.6 million off at all (DX12). Two holes dug in that shade, saved and loaded: the live picture but for the FPS counter;
    loaded with F9, 200 pixels.
  - **Who needs it:** 18 % of chunks at level 0 and 24 % at level 1 over all places, 1 to 4 % and 9 to 20 % on hills,
    meadows and desert; 69 and 60 % of those get other light. On a flight at 43 units a second over mountains 162 of 421 new chunks (38 %), and 334 jobs for chunks asked again.
  - **The card:** 0.15 to 0.21 ms a pass of 31,000 vertices, three meshes (Vulkan, as the frame log has it). In the test 0.52 ms for
    10,000 vertices (DX12 1.06), **over the 0.5 of trial 7**; 5b measured 0.39 and 0.19. Perhaps a low clock, not looked into; edits' and these jobs are not told apart.
  - **The frame's thread:** 0.11 ms in the middle of the frames with anything to do, 0.36 at 99 %, 0.38 at most (once 1.7); 20 us a chunk. Frames
    held 60 a second as before; without that cap not measured. Builds take 0.11 ms more, on the pool.
  - **Memory:** video 0.13 to 0.19 MB; main 0.5 MB of lines and some 1.5 MB of land kept packed (*estimated*). Sent: 6.4 KB a mesh.
  - **Before the first frame:** all but one mesh in one frame of the flight, which waited for the next.
    But a chunk whose sunward neighbour comes later is drawn without its shade until then.
  - **Not done:** trees don't have it; level 2 and up see their own rock only.
  - **Seen, not solved:** by `(458, 60, 506)` a hard edge stands on a rock wall, inside one chunk. It is the one of task 5c's last point: two vertices 0.05
    apart beside a solid sample, one lit, one not. The shade that now falls there shows it.
- After the tasks: a second agent works on speed and memory.

Part of the [graphics plan](../graphics.md); other ways in [vertex-lighting](../../research/vertex-lighting.md).

## Aim and idea

Soft, readable, colourful light as in *Ocarina of Time 3D*: a fixed sun, a plain blue sky. No
day or night or character; grass stays as it is; overhangs and builds may be rough.

Light is stored in the vertices, the old way: worked out when a chunk is meshed, and after an
edit worked out again and written over, without meshing. No shadow map, height map or texture,
no Bevy light.

`colour = texel × (shade colour × a + sun colour × s × facing)`, then haze. `facing` is N·L from
the smooth normal. **The multiply is in linear light:** textures are read as sRGB and the screen
written as sRGB; the light's numbers are never applied to sRGB values.

| term | is | stored in (the vertex stays 24 bytes) |
|---|---|---|
| `s` | how much sun reaches the vertex, 0 to 1 | half of `weights2.w` (moss, which the shader works out from the others); the other half is torch light |
| `a` | sky light × ambient occlusion, no floor | `normal.w`, where sky light is (its sign stays the flat flag) |

Start with a warm sun `(1.15, 0.95, 0.55)` and a blue shade `(0.55, 0.62, 0.80)`: flat ground
comes out about `(1.21, 1.17, 1.12)` times its texture, a slope facing the sun `(1.70, 1.57,
1.35)`. Anything over 1 clips, so textures stay at or under `#cad1df`
([art guide](art-guide.md#light-and-haze)) and trial 2 checks snow and sand.
`a` has no floor: see the next section.

The sun moves 3 degrees down, to `(-1, 1, 1)` (35 degrees up), so that a ray toward it goes from
sample to sample exactly. The constant moves from `src/app.rs` to `atlas-world`.

## Dark places and light sources

The user's rule (2026-12-27): **what has no connection to the sky is black, and only light sources
add light there.** The torches the game already has (Q) are such sources.

- `colour = texel x (shade colour x a + sun colour x s x facing + torch colour x t)`. `a` is sky
  light times occlusion with **no floor**; outdoor shadows keep `a`, so they stay soft.
- **Daylight fades into cave mouths** (the user's choice), as Minecraft's does: a level less a
  sample through open air, 15 in all, which `sky.rs` already does inside a chunk. So only the
  chunks next to one can light it.

### Light across chunk borders, and torches

One compute pass on the card does both, the same one that [relights after an edit](#relighting-after-an-edit-on-the-graphics-card).
**No mesh is rebuilt for light**; only light bytes are written.

- **In:** the solid bits of the chunk and of 15 samples round it, from the neighbours' bits already
  kept on the card, and the torches in reach. A chunk not loaded counts by the generator's height:
  open above the ground, solid below.
- **Spread:** 15 steps over rows of bits, as `sky.rs` does, once for sky and once for torches. A
  level is lost a unit (two a sample at level 1), and rock stops it, so torch light goes round corners
  and not through walls.
- **Out, per vertex:** the sky level into `normal.w` (with occlusion; the sign stays the flat
  flag), and `weights2.w` split into 4 bits of sun `s` and 4 of torch `t`, unpacked in the vertex
  shader before blending. The vertex stays 24 bytes.
- **When:** for a new chunk before its first frame, and for the chunks within 15 samples of a dig,
  build or torch. Chunks with nothing dark at a border and no torch near are skipped.
- **Changes:** a torch reaches 15 units, not the 22 of today's point light, and the cap of 24 lit
  torches goes. Levels 2 and up keep their in-chunk light, so a far cave mouth may look boxy.
- **Cost:** see "Now", task 5c.

## Two tests a vertex: `s` is the product

A mountain is in the generator whether or not it was built; a cliff, arch or tower only in the
samples. So both are asked.

**1. Land.** A point is in shadow below `C(x, z)`, the largest `height(x − k, z + k) − k` over the
sampled steps `k` toward the sun.

- **`C` is a pure function of world position**, or chunks disagree. Diagonals are named by the
  world's `x + z`. Near, every column for `k = 1..32` (one sliding maximum). Far, only a lattice
  fixed to the world: every 4th diagonal, samples at world multiples of about `distance / 16`,
  neighbours blended, until no summit (under 720) could matter, about 1 km.
- About 6,500 columns (`shapes_at`) a footprint: **about 1.5 ms** (*estimated* from the *measured*
  215 to 250 ns a column). It does not depend on height, so stacked chunks share it, in a cache
  like `ColumnCache` (under 1 KB a footprint) that holds untouched land only.
- Soft edge: dark 3 units under `C`, lit at `C`. From level 3 the test uses `max(y, height)`, as
  coarse meshes dip under the true ground. Caves and ravines come out dark.

**2. Near.** `sky.rs`'s trick on the solid bits in `Masks`, from the top row down:
`dark(y, z) = (solid(y+1, z+1) | dark(y+1, z+1)) << 1`.

- 4,096 rows of one shift and one OR: under 0.05 ms (*estimated*; all of sky light is 0.04 to
  0.08 ms *measured*).
- A vertex takes the share of its cell's open corners that are not dark, as `Sky::at` does.
- It finds overhangs, arches, boulders and builds. Rays leaving the chunk count as lit: test 1
  covers what is outside, and task 5d other chunks' natural rock.

## Ambient occlusion and seams

- **Occlusion:** the solid share of the samples next to the vertex on the normal's side, radius 1,
  from the chunk's own buffer (wider would open seams). Faded out by level 2.
- **Land test:** of world position, so two chunks agree at a shared vertex.
- **Near test:** the chunk on the sunward side of a border sees an overhang its neighbour does
  not. Trial 3, in phase 0, builds an arch across a border. **Fallback:** feed dark bits in on the
  `−x`, `+y` and `+z` faces from the samples beyond; timed in the same trial.
- **Levels** shift far edges a little at a swap. **Caps** (`caps.rs`): marks carry `s` too.

**Edits have one reach: 120 units sunward** (120 steps of the diagonal):

- **Digging:** a sampled column within 120 that is dug below the generator's height gives the land
  test its new top; beyond, the generator's height stands. Which columns are sampled does not
  change. Such a footprint is worked out afresh, not cached.
- **Building:** a build raises no column, or the air under a platform would darken. Where edited
  bricks lie within 120 sunward, the near sweep runs over their bits first and hands the result to
  the chunk's edge.

## Relighting after an edit, on the graphics card

Chunks whose ground the edit changed are remeshed, as today. Chunks down-sun of it (down, `+x`,
`−z`, to 120) keep their ground, sky light and occlusion: only `s` can differ. A compute pass of
our own writes it, straight into the vertex. **No copy of any vertex is kept.** Levels 0 and 1.

**The CPU, after a dig or build:**

1. Once an edit: the new tops of the dug columns, and the solid bits of each changed 16³ brick
   (512 bytes), sent to the card.
2. Once a footprint: `C` again, only on the diagonals through a dug column, from kept heights.
3. **Skip** every chunk whose `C` values came out the same and has no changed brick sunward.
4. For the rest: send the changed `C` values and one job (which mesh, footprint, bits).

**The card, one dispatch a job:** read each vertex's position, land test from `C`, near test by
marching each open corner of its cell toward the sun in the chunk's solid bits, then on through
edited bricks to 120 units (a march, not the sweep: the same rays). Rewrite the word holding `s`
(word 5 of 6, byte 3). A word belongs to one vertex, so no atomics and no racing threads. All
vertices of the chunk are done: picking ranges would cost more than it saves.

| kept for it, levels 0 and 1 | where | size (*estimated*, 300 chunks) |
|---|---|---|
| solid bits, 32 KB a chunk | video | 10 MB |
| `C`, one u16 a column: 7.5 KB a footprint, sent with each job and not kept | video | none |
| heights toward the sun and `C`, about 140 KB a footprint, of the last 20 edited round | main | at most 2.8 MB |
| bits of edited bricks, found by a small hash | both | grows with edits: 512 bytes a brick with rock, twice that in main memory |

**In Bevy 0.20.1** (read, and built so):

- `MeshAllocatorSettings::extra_buffer_usages` adds `STORAGE` to every vertex and index slab. Set
  it in our plugin's `finish`, when the device is known: the allocator reads it once, in `RenderStartup`.
- `MeshAllocator::mesh_vertex_slice(id)` gives the slab's buffer and a range **in vertices**. Stride
  24: position at byte 0, the byte with `s` at 23.
- The pass runs after `allocate_and_free_meshes`, before the camera. It looks the slice up each
  time, as a growing slab gets a new buffer. No slice yet: next frame.
- The whole slab (up to 512 MiB) is one binding. Bevy takes the card's own limits: a GTX 1060
  should allow that and compute on Vulkan and DX12.

**Order:** each chunk notes the edit count (`EditStore::stamp`) its light saw. A newer edit in its
sunward box queues a relight, also for a build finishing after it. A remeshed chunk drops its
job. A chunk built later reads the edit bits itself.

**First build stays on the CPU,** as above. The pass could light new chunks too and so relight
levels 2+, but they would need bits and `C` on the card, far chunks on disk need baked light
anyway, and an edit's 120 units rarely reach them. The CPU and shader tests must agree (task 5b).

- **Caps:** same vertex layout; a cap shown or made for a relit chunk gets a job.
- **Trees:** each keeps its near value; a relight redoes the land test (and edited bricks). The
  tree mesh is remade, as today, only if a value changed. Not part of the figures below.
- **If the march is too slow:** sweep on the CPU and send 32 KB of dark bits (about 7 times less
  upload than a vertex copy, not 100). **If Bevy's buffer cannot be written:** `s` in a list beside
  each mesh ([light updates](../../research/light-updates.md), a).

### Against a CPU copy of the vertices (all *estimated*, nothing measured)

| one relit chunk, 10,000 vertices | CPU copy | compute pass | gain |
|---|---|---|---|
| CPU | 0.3 ms | 2 to 5 µs (job and dispatch) | 60 to 150 times |
| upload | 240 KB | 32 bytes and about 2 KB of `C`; all of `C`: 8 KB | about 100 times; worst 30 |
| GPU | 0 | 0.1 to 0.5 ms | **worse**: new work |
| main memory, all chunks | 50 to 100 MB | 2 MB | 25 to 50 times |
| with video memory | 50 to 100 MB | 13 MB | 4 to 8 times, **not 100** |

A typical dig (say 4 relit chunks on 2 footprints, 1 brick): CPU 1.2 ms becomes about 25 µs (with
under 5 µs a footprint), upload 960 KB about 5 KB, GPU up to 2 ms spread over frames. **Not
faster:** the time until it shows (a frame or so either way) and the remeshing of the dug chunks
(about 1.8 ms each, [below](#what-it-costs-estimated)), which is most of a dig's work.

## Far chunks on disk and trees

- A far chunk's shadows are worked out once. Only level 4 and up is on disk; none is relit.
- The cache folder is named by a hash of `crates/world`, `crates/mesh`, `make.rs` and `far.rs`
  ([saves](../../memory/saves.md)). `src/app.rs` is not in it: hence the move of the sun.
- A far chunk with edits within that 120 sunward is neither read from nor written to the cache
  (`TerrainLod::source`; today only edits inside the chunk count).
- **Trees:** one light value a tree, both tests at two thirds of its height, stored with the tree
  (the near part apart). It tints mesh and card. A tree without its chunk gets the land test. No tree shade on ground.

## What it costs (*estimated*)

A new chunk's whole build is 5.4 to 7.8 ms (*measured*, [chunk-speed](../../research/chunk-speed.md)).
A dug chunk is cheaper: it copies the window's samples and generates none. At level 0 it is
1.8 ms, the median of 35 chunks, 0.5 to 2.7 (*measured*, 2026-12-27, i5-9400F, one core, at
`d120034`; a new chunk in the same run: 5.4). A build takes
about 1 ms more with light: land sweep, near sweep and vertex reads under 0.3, occlusion 0.2 to 0.6, and the
land test's columns about 1.5 once a footprint and level. A relit chunk is a few µs of CPU
([above](#against-a-cpu-copy-of-the-vertices-all-estimated-nothing-measured)). The GPU pays two more
vertex outputs, about 0.2 ms a frame.

**Alternative for test 2:** march each vertex to the sun, which stays at 35 degrees: 2 to 4 ms a
chunk against under 0.05 ms.

## Shortcomings (open questions: [graphics plan](../graphics.md#questions-for-you))

| shortcoming | mitigation |
|---|---|
| From level 2 on overhangs shade only as far as their chunk; nearer 120 units, as edits do | far off |
| Level 2 and coarser are not relit until built again; grass may seem to glow in shade | far off; judge from pictures |
| Outside the chunk the ground lacks rock noise and caves: edges up to 3 units off | soft ramp |
| A thin crest can fall between far steps | finer steps (trial 1) |
| Slopes in line with the sun may blotch; a thin diagonal wall lets a ray through | dim anyway; wider ramp |

## Tasks

| # | task | check |
|---|---|---|
| 1 ✓ | `atlas-world`: sun constant, land test, footprint cache, pure | unit tests: against a brute-force march over heights; neighbouring footprints, asked in any order, give the same `C` on shared columns |
| 2 ✓ | `atlas-mesh`: near sweep; `s` into vertices and cap marks | tests: a wall and an overhang shade as a sample march does; `cargo test --workspace` |
| 3 ✓ | Terrain shader: `s`, `a`, two colours, then haze ([renderer](renderer.md), stage 4) | screenshots of 5 views; `--gpu-times` |
| 4 ✓ | Ambient occlusion | trial 4; equal bytes on shared faces at one level |
| 5a ✓ | Edits: dug tops, edit bits, far cache rule | a hole dug 119 steps sunward changes a point's shade, at 121 not |
| 5b ✓ | Relight: `STORAGE` on the slabs, jobs, solid bits and `C` on the card, the compute shader | a relit chunk read back equals a fresh build after the same edits, in any order, within 1 of 15; trials 5 and 7 |
| 5c ✓ | Sky light across chunk borders, and torches, in the pass of 5b; `s` and torch light four bits each | a cave through a chunk border is lit the same on both sides; a torch lights round a corner, not through a wall; no light source and no sky: black |
| 5d ✓ | The fallback of trial 3: dark bits over chunk borders, from natural rock in the neighbours | trial 3: under 1 % of the shared vertices with sun on either side differ in `s` by more than 0.25, no step seen |
| 6 ✓ | Tree light, standing trees and cards | a forest behind a mountain is dark at every distance |
| 7 ✓ | `docs/memory/{rendering,mesher,lod-streaming,saves,foliage}.md` | `python scripts/check_docs.py` |

## Trials (GTX 1060, 1080p, `experiment/...` branches, when coding starts)

| # | what | pass |
|---|---|---|
| 1 | land test against a 1-unit march, 100k surface points at 5 mountain places | 97% within 0.25 of the march; under 2 ms a footprint |
| 2 | pictures: flat land, slopes, a cliff, an arch, a forest, a deep cave, snow and sand facing the sun | no blotches; no burnt-out patches; you call it soft and readable; under 0.3 ms GPU added |
| 3 | in phase 0: shared-face vertices of neighbour chunks on cliffs, caves and an arch built across a border | under 1% differ in `s` by more than 0.25; no step seen; else the fed-in dark bits, timed |
| 4 | `chunk_speed` with shadows and occlusion | under 1.2 ms added a chunk on average |
| 5 | a 40-high tower, saved, loaded, dug away | shadow 57 ± 8 long across chunk borders; same after loading; on screen within 0.1 s; while digging on and on, no more late chunks than today |
| 6 | shadow of a mountain out of sight against everything built | `image_diff`: no difference in the shadow |
| 7 | in phase 0: the compute relight on a built chunk, Vulkan and DX12 | CPU at most 5 µs a relit chunk and 10 µs a footprint; at most 8 KB sent a chunk; GPU at most 0.5 ms a chunk; no CPU vertex copy; under 15 MB video and 5 MB main memory; mesher only for changed samples (counted); drawing no slower; picture equals a fresh start |
