# Cave LOD: don't build caves nobody can see (proposal)

Status: **proposal, not built.** It needs agreement before implementation.

## The problem

`lod::select` splits nodes by 3D distance to the camera. Underground
nodes near the camera split to level 0 like the surface does, and level 0
is the only level with caverns and tunnels (`DEEP_MAX_STEP` = 1).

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
- the window touches it (edits, colliders);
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
That costs more generation everywhere and doesn't save triangles: rejected.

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
