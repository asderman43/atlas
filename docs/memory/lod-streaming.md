---
status: current
updated: 2026-12-31
code: [crates/world/src/lod.rs, crates/mesh/src/caps.rs, src/terrain/stream.rs, src/terrain/stream]
---

# LOD, streaming and seams

**Check a change with:** `cargo test -p atlas-world`, `cargo test -p atlas`; pops with the `pops` example.

Reasoning: `docs/design/world-and-lod.md`, `docs/research/lod-seams.md`. What is built or hidden for being out of sight: `culling.md`.

## Nodes and seams

- **LOD** (`world/lod.rs`, pure, tested; `terrain/stream.rs`, ECS).
  - `NodeKey { level, index }`: a 64³ buffer at step `2^L`, owned cells starting at `index·60·2^L + APRON`, so children tile parents and level 0 is the window layout.
  - `select` splits by distance (`SPLIT`, `MERGE` hysteresis) and always splits nodes touching the window to level 0; `balance` then splits leaves until face neighbours are at most one level apart (`leaves_sharing_a_face_are_at_most_a_level_apart`). Nothing farther than the view distance is selected (`--view-distance`, 2 to 24 km; `VIEW`, 8000, is its default, and what tests pass); level 4 comes from about 1 km, 5 from 2 km, 6 from 4 km, 7 from 7.7 km. Level 4 and up are "far": all built, none hidden (`culling.md`). Roots are two rows (y index 0 and −1); `below_ground` (owned top ≤ `GROUND_FLOOR`) skips solid nodes unbuilt. `swap` retires old nodes only once all overlapping wanted nodes are there (built, or a stand-in for one out of sight), and shows new ones only once no old overlapping node remains. `swap_risen` (`stream/order.rs`) wraps it: an old node that is drawn (its ground, or trees on it) also waits for a wanted stand-in in its place that is being built, as a line got to it; one that draws nothing doesn't, or it would keep hidden what is ready. Known sky and rock go in at once, however many builds are under way. Finished builds are installed up to `INSTALL_BUDGET` (3 ms) a frame; the rest wait, still holding their `IN_FLIGHT` (12) slots.
  - **Build order** (`build_order` in `stream/order.rs`, `Sight::rank`): what is in view with nothing there; what is in view but another level of it is drawn, and every far chunk in view; the same two out of view; the rest. The nodes in the place of an old one go one after another, ranked by the old one as a whole, as it leaves only when all are there. Old is what `is_drawn` says, for building, going and hiding alike: ground, or trees with or without it. Where only trees are left and a line gets to the ground, that counts as nothing there. How late chunks come, and why: `--chunk-log` and `chunk_speed -- late` (`docs/research/chunk-speed.md`).
  - **Under the ground:** a near node (not a far one) in the place of a split one that lies under the ground (`is_buried`) is made only if a line got to that eighth of the old one (`Culling::gets_to`, `Fan::parts`); else it is a stand-in, and asked for when a line gets there.
  - **A far node is read from disk, or made and saved there**, unless edits reach it (`stream/far.rs`, `saves.md`). One read has no samples, and `BoundsCache` learns nothing of it. What a node's samples give is in `stream/make.rs`.
  - Buffers: window chunks copy the dense grid; other level-0 nodes generate and lay the `EditStore`'s bricks over themselves (`edits::Overlay`), so edits show across the window edge and stay after it leaves; coarser nodes lay the edits on their lattice over, ramps rescaled to their step (`lay_over_step`). `BoundsCache` knows empty sky without generating it again.
  - **Seams between levels: every chunk closes itself off** (`src/terrain/stream/caps.rs`, `atlas_mesh::caps`). A shown chunk has a cap (its rock on that plane, by its own samples) on each face but those where the chunk of its own level across is shown and the two *fit*, that is, end on the same samples. They don't when one is stale, or `ahead`: built in the background beside a dug chunk still waiting for its remesh (`note_remeshes`, `came_from_behind`; until nothing waits). After a load all are stale, but those of the world before still fit each other (`begin_load` at F9, `load_over`), or every chunk would get caps in one frame; one built between F9 and the new window may be of either world, and fits nothing until built again. A stand-in without rock fits anything: nothing of it is there. So nothing waits for a neighbour, and levels may be any number apart. A build keeps the faces' outlines; `update_caps`, last in `stream_terrain`, makes the caps now needed (20 us each) and dooms the needless ones, `OVERLAP_FRAMES` late. A chunk that is all rock has no mesh; it gets walls, entities of their own (not culled, nor counted by the HUD), only where a chunk of another level has air on that face. Undug terrain has no such place that we found; digging makes them. It stays known as rock while out of sight, as the culling's lines never ask for it, so its walls stay too. Beside a chunk out of sight there is no cap: if one is seen before it is built, that is a gap, as anywhere. Whoever shows, hides, changes or drops a chunk must `touch_caps`, `make_stale`, `mark_rising`, `keep_faces` or `forget_faces` (`a_change_touches_every_chunk_whose_caps_it_changes`). An eye inside rock sees the caps. `--experiment nopatches` leaves caps and walls out, to see the seams open. A cap is a `Part` with `seam`, culled with its chunk. Numbers, and the other ways: `docs/research/seam-alternative.md`. No skirts (`docs/decisions/2026-12-22-no-skirts.md`). The patches before (`mesh/transition/`, `lod::coarse_face`, `patches` in `stream.rs`) and Lengyel's cells (`mesh/transvoxel/`) are out of use, their tests kept.
  - Edits remesh `NodeKey::level_zero_reading(min, max)` and mark coarse nodes stale (`TerrainLod::edited`); a build in flight that may have copied the samples before is put in place, then built again (`outdated`).

## Known costs on the frame's thread, left as they are

- `queue_builds` ranks and sorts all that is queued, against every old node, each frame.
- `tend_standing` looks for chunks to ask for trees ten times a second: 0.5 ms each (`docs/research/object-visibility.md`).
- `cull_terrain` goes through every shown chunk and makes the list of what is in sight anew each frame: 0.15 ms.

## Memory

- **Memory.** Terrain meshes are GPU-only (`render::terrain::material::terrain_mesh`: `RENDER_WORLD`, 24-byte packed vertices, flat-shaded copies welded, 16-bit indices where they fit; the entity gets its `Aabb` at spawn, with `NoAutoAabb`: below). After the upload `Assets<Mesh>` still holds each such mesh, emptied: `count_vertices`, `attribute` and the like panic on it, so read what you need before `meshes.add`). Grass is built for every level-0 node. A window move rebuilds nothing. Start-up installs nodes as they land (`TerrainLod::start_all`), so meshes never pile up in RAM. Run experiments in a cage (`systemd-run --user --scope -p MemoryMax=3G -p MemorySwapMax=0 ...`): an OOM once took the machine down.

## Replacing what is drawn

- **Replacing drawn entities:** a newly spawned or newly shown entity is drawn by Bevy only from the next frame. Replaced terrain stays drawn `OVERLAP_FRAMES` (3) beside its replacement (`TerrainLod::doomed`), or chunks blink out for a frame when moving fast.
- **A mesh's box is ours:** whatever has an `Aabb` of its own has `NoAutoAabb` too. Without it Bevy makes the box anew from the vertices whenever `Mesh3d` or its mesh changes, a spawn included. A far tree's card has only its root for vertices (the shader spreads the corners), so it would get a box without height and go at the screen's edge. `every_mesh_keeps_the_box_it_was_given` checks it.
- **Replacing a mesh:** insert the new mesh's `Aabb` with it, since `NoAutoAabb` keeps the old one (the stream spawns a rebuilt node's parts afresh, each with its box).
