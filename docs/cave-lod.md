# Cave LOD: don't build caves nobody can see (proposal)

Status: **built (option A, agreed 2026-12-05).** See "As built" at the end: it
keeps the level-0 tiling and uses solid stand-ins, not coarse nodes.

## The problem

`lod::select` splits nodes by 3D distance to the camera. Underground
nodes near the camera split to level 0 like the surface does, and level 0
was then the only level with caverns and tunnels (caves are carved at
every step since 2026-12-14).

The bench's whole view (2026-12-05) shows the cost: 13 M triangles, 8 M
of them caves below y 2, built in about 1.9 s on all cores. The cave walk
hides most of those, but they are still:

- generated and meshed at start-up and on every move;
- held as packed GPU meshes;
- visited by every culling pass.

All of it goes on caves the eye can't reach.

## Options

### A. Underground nodes stay coarse until reachable (recommended)

A node is **buried** when its owned top lies more than one node height
below the ground at every column of its footprint. The `BoundsCache`
knows this already (`BoundsCache::lowest_ground`), so it costs no generation.

`select` treats a buried node as at least `BURIED_REACH` (≈ 1.5 node
sizes) further away than it is, unless one of these holds:

- it is in or next to a node the **cave walk reached last pass**:
  `cull_terrain` already works out the set of (node, space) pairs reachable
  from the eye's space, and its nodes plus their face neighbours go back to
  `select` as `reachable`;
- the window touches it (edits);
- the eye is inside it.

A buried node that isn't reachable stops at level 1 or 2. Caverns aren't
carved there, so it is solid and its mesh is empty: almost free.

Walking or digging into a cave makes its first node reachable. Next pass
its neighbours split and build: the frontier stays one node ahead of the
eye. Hysteresis is `MERGE`, as now, plus "was reachable within the last
few seconds", so turning round doesn't thrash.

- **Cost:** one more input to `select` (a `HashSet<NodeKey>` from the
  culling job), and a `buried` test per visited node.
- **Risk: pop-in at an entrance.** From outside, looking into a cave
  mouth, only the mouth's nodes are reachable (they join the sky), so the
  tunnel beyond shows one node deep until you walk in. A node builds in
  about 60 ms on the pool, so a fast fall into a ravine could see a frame
  or two of missing tunnel walls.
  - Mitigation: count a node as reachable two face steps from the walk,
    not one.
- **Risk: culling's conservative guarantee.** Culling itself is unchanged,
  and buried nodes simply aren't built. What isn't built can't be seen
  through, but it can't hide anything either. The horizon test reads
  occluder boxes from built leaves: a coarse solid buried node still gives
  its box (solid from its floor), so the horizon test loses nothing.

### B. Coarse caverns

Carve caverns at steps 2–4 too, so coarse buried nodes show something.
That costs more generation everywhere and doesn't save triangles: rejected
then. Built 2026-12-14 after all, at the user's request: the generator
no longer decides what is shown far away.

### C. Build on demand only from the eye's own space

Build only what the cave walk reaches, and nothing speculative.
Simpler, but the pop-in is worse than A's, because the frontier isn't
built ahead.

## Expected gain

From the valley floor, most of the 8 M cave triangles should go: those
nodes are buried and unreachable. Start-up meshing and mesh memory should
drop by roughly the caves' share (about 60% of triangles). The bench
will measure it before and after. In a cave, the gain is
the caves the walk can't reach. Neighbouring cave systems stay unbuilt.

## Tests to add

- `select` with a `reachable` set keeps buried unreachable nodes coarse,
  and splits reachable ones and their neighbours to level 0.
- A walk from a cave mouth inward splits the frontier one node (two face
  steps) ahead.
- Culling on/off screenshots stay identical (`image_diff`), in a cave and
  on the surface.

## As built

- **Stand-ins instead of coarse nodes.** `select` is unchanged: a buried node
  near the camera is still a level-0 leaf. If it is **cold** it isn't built:
  a solid stand-in goes in its place (`Built::uniform(true)`: no mesh, culling
  data "all rock"). That keeps the tiling, the skirts and the swap as they
  were, and uses exact level-0 bounds: coarse bounds sample a subset of
  columns, so they can't say a fine node is under the ground. Cold
  (`TerrainLod::is_cold`) means all of these:
  - level 0;
  - outside the window and the ring of level-0 nodes round it (`stream::near`, where grass is built);
  - `BoundsCache::buried`: the buffer's top is under the lowest surface of
    its footprint by more than the rock noise and two steps
    (`Bounds::buried`). Shallow caves and ravines don't widen the margin:
    they open from a node holding the surface, so the walk finds them like a
    deep cave;
  - no edits in reach (`EditStore::any_in`);
  - not **hot**.
- **Hot.** Each culling pass also runs `built_walk`: the cave walk with nodes
  still building taken as rock. (Open, as culling needs them, they carried
  the walk through rock into the caves beyond, and the hot set spread one
  ring a pass until nearly every cave node was built.) `cave_frontier` takes
  each reached space of a built level-0 node and adds the node, plus the
  next two nodes across every face the space touches. Those stay hot
  `HOT_SECS` (5 s) after the walk last came near them. The walk now runs
  with culling off too; only hiding is skipped.
- **The last frontier stays hot.** The walk reruns only when the eye moves or
  nodes change. At first a still camera's frontier expired after 5 s: its
  nodes went cold, the stand-ins changed nodes, the walk ran and warmed
  them, and they were rebuilt. That repeated every 5 s, rebuilding 28 nodes
  in a seaside view, which then ran at 80 fps instead of 129. Now the last
  walk's frontier is refreshed every frame (`TerrainLod::frontier`), so only
  nodes that dropped out of it expire.
- **Transitions.** In `stream_terrain`, cold nodes' builds are dropped, and
  cold nodes (new, or built and gone cold) get stand-ins. Stand-ins that
  warmed are marked stale and rebuilt in place.
- `ATLAS_ALL_CAVES=1` builds every node, as before, for comparison. The
  HUD shows "caves unbuilt".

### Results (2026-12-05, release, 2560×1440)

| View | Terrain built at start (on / all) | Triangles once settled (on / all) |
|---|---|---|
| Valley floor (-400, 47, 500) | 3.7 s / 10.5 s | 11.3 M / 14.9 M (88 caves unbuilt) |
| Far meadow (1500, 40, 1200) | 3.5 s / 10.0 s | 11.6 M / 11.6 M (24 unbuilt) |
| Deep cave (866, -54, 952) | 3.7 s / 7.2 s | — |

- The start is the gain everywhere: the surface comes first, and the caves
  the walk can reach come after it in the background.
- Where entrances join the caves to the sky (the far meadow), the walk
  reaches most of them. That is conservative, so they get built: culling
  draws them there too (with every cave built it hid only 0.7 M triangles).
- Screenshots on and off are the same. In the deep cave, still and over
  20 frames moving through it, the geometry matches; the only difference was
  the eased cave fog, at a different frame rate. Frame times flying through
  the cave: 16.8 / 16.5 ms average, worst 42 / 40 ms.
- Tests: `occlusion::tests::the_cave_frontier_grows_from_built_tunnels`
  and `generator::material_tests::a_buried_block_is_rock_but_for_caves`.
