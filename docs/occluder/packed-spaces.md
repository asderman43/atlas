# Packed spaces: the cave walk's data in 16 or 32 bytes a space

Proposal, 2026-12-17. **Built in the visibility crate and measured the same
day, not wired into the game.** Results first. It builds on spaces by samples
(`octant-connectivity.md`, "Measured"), which hide far more than spaces by
cells but make the walk slower.

- **Tiles: no-go.** Rounding faces up to tiles loses most of what samples
  gained ("Measured", below).
- **The graph: go.** Which spaces meet is worked out once, exactly; the walk
  follows links and reads no masks. It reaches exactly today's leaves and
  spaces in all five views, 160–225× faster (the sky walk 120–130×).

## The graph (2026-12-17, second iteration)

**The idea.** Whether two spaces of neighbouring leaves meet changes only
when one of the leaves is rebuilt or the tree changes, not when the eye
moves. So the masks are read when that happens, and the walk follows the
links (`crates/visibility/src/graph.rs`, `SpaceGraph`).

**What the walk reads**, and nothing else:

- per space a 16-byte record: where its links start, and where each face's
  links end (`u32` + `[u16; 6]`);
- the links, `u32` space ids, the top bit set when the space touches one
  face only (a dead end: entered, never queued);
- a bitset of the spaces entered;
- a queue of `u32` (space · 64 + the six directions taken), each space
  queued at most once, so allocated once;
- no leaf state: a leaf is reached when any of its spaces is entered (or it
  holds the eye).

That is 160–244 KB a view: it stays in L2.

**Exactly today's answer.** Links are stored per (space, face) in the order
today's walk tries them: neighbours as `Tree::leaves_in` gives them, then
by index. The walk takes them in that order, so first arrivals are the
same. The eye's space (spaces by samples merge the spaces of the eye
cell's corners) isn't one of its leaf's: its links are worked out exactly
on each walk, from one leaf's faces.

**What linking reads** (per leaf, cold): each space's touched faces only,
each face's rows from its first set row to its last (`Spaces`), and its
6 × 6 tiles (`packed::tiles`) to rule a pair out before reading rows.
1.7–2.7 MB a view, against 22 MB of dense `Space`s. Across a change of
level the finer face goes onto the coarser one's cells by bit operations:
OR bit pairs, gather the even bits (`compact`, `unzip`), once per neighbour.

**Updates** (`SpaceGraph::update(tree, data)`): it finds what changed itself
(leaves gone, new, or whose spaces' `Arc` changed). A new or rebuilt leaf
gets a block of records appended; it and every leaf round it (or round a
leaf gone) get new blocks of links, appended; the rest is untouched. When
dead blocks outweigh live ones, the arrays are written again densely,
leaves along a Z-order curve, ids remapped. Many leaves at once are linked
on threads.

**Tests** (`graph/tests.rs`): bit gathering against the cell mapping; the
projection against `masks_meet` at gaps 1–3; the walk and the sky walk
against today's on the mixed-level scene and on noise; and 18 rounds of
updates (leaves rebuilt, a level-2 leaf split, level-0 leaves merged, and
back), compacting on the way, checked against today's after each. Breaking
the projection, not relinking a changed leaf's neighbours, or not
remapping ids on compaction each fail them.

**Bench** (`isosurface_bench -- packed`, spaces by samples; every answer
asserted equal to today's walk on the same data):

| view | walk: today / graph | sky walk: today / graph | walk reads | build (threads) |
|---|---|---|---|---|
| valley floor | 2.66 ms / 12.3 µs | 24.0 ms / 200 µs | 225 KB | 4.7 ms |
| on the ground | 1.59 ms / 9.6 µs | 15.9 ms / 127 µs | 164 KB | 3.5 ms |
| high up | 1.75 ms / 10.9 µs | 15.5 ms / 119 µs | 160 KB | 3.5 ms |
| far, caves | 2.50 ms / 11.1 µs | 28.0 ms / 216 µs | 244 KB | 4.9 ms |
| spike flight | 3.33 ms / 16.2 µs | 24.9 ms / 198 µs | 217 KB | 4.8 ms |

Updates (each checked against today's walk after):

| view | 1 leaf rebuilt | 8 | 64 | LOD 60 units on |
|---|---|---|---|---|
| valley floor | 54 µs | 0.47 ms | 1.67 ms | 2.30 ms (403 new, 148 gone) |
| on the ground | 72 µs | 0.43 ms | 1.31 ms | 2.48 ms |
| high up | 49 µs | 0.46 ms | 1.46 ms | 2.07 ms |
| far, caves | 46 µs | 0.44 ms | 1.76 ms | 3.66 ms |
| spike flight | 129 µs | 0.50 ms | 1.70 ms | 2.13 ms |

- A rebuilt leaf relinks itself and its 6 or so neighbours: 2–7 µs a leaf,
  plus about 40 µs to find what changed among ~800 leaves. A pass that
  sees a few leaves land pays well under 0.1 ms; a jump of LOD a few ms on
  threads.
- The build in this table packed dense `Space`s. Since the wiring a node
  build packs its own spaces (`Occlusion::of_samples`), and the graph
  shares them: 1.8–2.4 ms a view.
- Not done: profiling the linking (`perf` isn't allowed on this machine,
  `perf_event_paranoid` 4); a table of tiles' neighbour spaces per face, to
  skip pairs whose tiles never meet, is the next speed-up if it matters.

**Wired in (2026-12-17).** `CullData` keeps `Spaces` (spaces by samples,
sparse; what the graph called `LeafCold`), shared with the graph by `Arc`;
the culling owns a `SpaceGraph`, updated at the start of each pass; the
cave walk, the sky walk, the ground parts' answers, the unseen-cave pieces
and the stand-in faces read it; the probe too. `occlusion::cave_walk` and
`sky_spaces` stay as the reference, on dense spaces passed in
(`dense_spaces`). The full build no longer packs: 1.8–2.4 ms a view, one
leaf rebuilt 27–49 µs. In the game (`docs/visibility.md`, "As built"):
culling on and off give the same pixels in the valley, spike, down, slope
and ground views and from inside a sealed cave and one with a shaft; it
hides 1.3–26× more (valley 90 k → 2340 k triangles) and the pass is
faster (valley 49.6 → 34.3 ms). Next: the rock cube against
`ATLAS_EXP=norock` on top of it.

## Measured (2026-12-17)

**Built** (`crates/visibility/src/packed.rs`):

- `tiles`, `expand`, `coarsened`: a face as T × T tiles (OR), and back.
- `PackedSpace16` (4 × 4, `u128`) and `PackedSpace32` (6 × 6, `[u64; 4]`,
  32-aligned), behind a `PackedSpace` trait. The layouts are as below,
  without the sky bit: the sky walk returns a bitset, which is all the
  shadows need.
- `FlatSpaces<P>`: every leaf's spaces in one array, leaves along a
  Z-order curve, each leaf's neighbours per face worked out once (in
  `Tree::leaves_in` order, so the walk's order is today's), a table per
  neighbour of another level from its tiles onto ours, bitsets for what is
  entered. `cave_walk`, `sky_walk`, `sees_any`, `pieces_reached`,
  `to_reached`. Dead ends are entered without being queued.
- **Level gaps need no special case.** For T dividing 60 a fine tile
  always lies in one coarse tile, at every gap and offset: a fine face
  starts a multiple of 60 fine cells into the coarse face, and a coarse
  tile is a whole number of fine tiles. (The 1.5-tile overlap below is the
  fine *face*, not its tiles.) One table per neighbour covers every case.
- **Every arrival** (`every_arrival`): a space entered again with
  directions that allow an exit no earlier arrival allowed is walked from
  again. On one level every path to a leaf carries the same directions (a
  walk path is monotone per axis), so first arrival loses nothing there.
  Across a change of level two paths can carry different ones.
- Tests (`packed/tests.rs`): tiles round up and expand back; packing round
  trips; tiles nest at gaps 1–3 on every face and offset; the flat walk
  reaches **exactly** what `cave_walk` reaches on the masks expanded from
  the same tiles (160 walks over a tree with gaps of 1 and 2, sky leaves
  and a leaf without data; the sky walk too); and packed walks against
  ray-cast triangles in the sample spaces' scenes (141 k triangles in 53
  hidden nodes). Dropping the level tables fails the equality test; AND
  tiles (too tight) fail the ray casts.

**Bench** (`isosurface_bench -- packed`: the culling section without the
rock cube and octants), the five views, spaces by samples, ground hidden
whole with the horizon.

Spaces a node with a buffer, by samples: L0 1–7, L1 7–10, L2 28–31,
L3 35–37, L4 30–33, L5 25–30. Over all leaves 5.7–8.6 k spaces a view.
Coarse nodes hold most of them: their lattice cuts caves into many pieces.

**Tiles lose most of what samples gained:**

| view | exact | 6 × 6 | 4 × 4 | 2 × 2 | 1 × 1 | by cells (today) |
|---|---|---|---|---|---|---|
| valley floor | 5837 k | 491 k | 223 k | 223 k | 106 k | 3773 k |
| on the ground | 2073 k | 1259 k | 1091 k | 988 k | 988 k | 993 k |
| high up | 795 k | 199 k | 74 k | 72 k | 70 k | 5 k |
| far, caves | 6631 k | 863 k | 796 k | 132 k | 132 k | 3513 k |
| spike flight | 1061 k | 95 k | 93 k | 91 k | 91 k | 3 k |

- 6 × 6 keeps 8–61% of exact, and less than spaces by cells in two views.
  The caves samples seal off meet the surface's space a square or two
  away, which is where a diagonal pinch closes them. One tile holds both.
- **Exact near, tiles further:** exact through level 2 (tiles from level
  3) keeps all of it in four views and 94% in far caves (6232 k of
  6631 k). That leaves 1.9–3.9 k spaces exact a view, 5–11 MB: about half
  of all-exact. With 6 × 6 tiles past them, exact through level 1 keeps
  25–69%, within 120 units 19–61%, within 300 units 25–97%.

**The flat walk is about 8× faster:**

| view | today's walk, exact | flat 32 B | flat 16 B | every arrival (32 B) | build (32 B) | sky: today's exact / flat |
|---|---|---|---|---|---|---|
| valley floor | 2.69 ms | 339 µs | 342 µs | 438 µs | 2.9 ms | 24.0 ms / 1.39 ms |
| on the ground | 1.57 ms | 217 µs | 220 µs | 281 µs | 2.2 ms | 15.5 ms / 1.04 ms |
| high up | 1.70 ms | 225 µs | 228 µs | 285 µs | 2.2 ms | 16.0 ms / 1.00 ms |
| far, caves | 2.48 ms | 357 µs | 363 µs | 453 µs | 3.3 ms | 27.9 ms / 1.57 ms |
| spike flight | 3.07 ms | 330 µs | 330 µs | 425 µs | 3.0 ms | 26.0 ms / 1.35 ms |

- The flat walk reaches more than the exact one (it hides less), so it
  does more steps, and still takes an eighth of the time. Its arrays are
  570–950 KB a view.
- **The sky walk on spaces by samples takes 16–28 ms**, and it runs every
  pass. Wiring in spaces by samples as they are would bring that into the
  pass. The flat sky walk takes 1.0–1.6 ms (on tiles).
- Every arrival changes nothing hidden in any view, and enters no extra
  space in the mixed-level test scene, for about 30% more walk time.
- Build is a full rebuild from the tree and data (2–3.3 ms); in the game
  it would be updated per node instead.

**Go / no-go: no-go for tiles** (the go rule asks for a few percent of
exact; the best is 61% in one view, 8% in another). **The flat arrays are a
go**: the speed comes from them, not from the tiles.

**Next, to agree:**

- the flat walk on exact masks (60 × 60, `Face` as today), or on masks
  stored sparsely (most faces of a space are empty, and touched ones
  mostly sparse rows), which keeps all of samples' culling and the speed;
- or exact through level 2 and tiles above, for half the memory.

## Why

**Today's `Space`** (`occlusion.rs`) is six 60 × 60 face masks and a
`PieceSet`: 2,880 bytes of masks a space.

- **Spaces per node:** about 2.5–4.2 k by cells in a bench view (26% of them
  are the 640–1,103 that split) over roughly 650–800 nodes, so about 4–6 a
  node. By samples there are more: the splits, plus up to six merged
  dead-end spaces. Say 5–15 a node. **This is an estimate; count it first.**
- **That is 15–45 KB a node and 10–30 MB a view.** That is far past L2 and
  most of L3, so the walk's steps mostly miss the cache.
- **One overlap test** (`masks_meet`) reads 60 `u64` from each side: 480 B,
  about 8 cache lines.
- **Each step of `walk`** also descends the tree (`Tree::leaves_in`), looks
  up `HashMap<NodeKey, CullData>`, clones an `Arc<[Space]>` into the queue,
  and inserts into `HashSet<(NodeKey, u16)>`.
- **The cost shows:** the walk by samples takes 1.7–3.4 ms, against 0.9–1.9 ms
  by cells (`octant-connectivity.md`).

**The goal:**

- a space small enough that every resident node, and nodes whose meshes and
  masks are dropped, can keep it (the "chunk data storage" item in
  `docs/visibility.md`);
- a walk whose data stays in cache;
- the culling of spaces by samples, or close to it, at no more than today's
  walk time.

## The approximation: coarse tiles, rounded up

Each face's 60 × 60 squares are cut into T × T tiles. A tile is set when
**any** square in it is set (OR).

- **Sound:** OR only adds overlap between neighbours, so the walk reaches
  the same spaces or more. It hides less, never wrongly. (Solid masks for
  occluders need AND; these masks say where air touches, so OR is the safe
  side.)
- **Two sizes are worth having:**

| tiles | squares a tile | bits a face | a space | level gaps that line up |
|---|---|---|---|---|
| 4 × 4 | 15 × 15 | 16 | **16 B** (`u128`) | every gap |
| 6 × 6 | 10 × 10 | 36 | **32 B** (`[u64; 4]`) | gap 1 only |

- **Why 4 × 4 lines up at every gap:** a coarse tile is 15 coarse cells = 30
  fine cells, exactly two fine tiles. Two levels apart, it is 60 fine cells,
  exactly one fine face. Any further apart, a fine face lies inside one
  coarse tile.
- **Why 6 × 6 doesn't:** one level apart, a coarse tile is two fine tiles.
  Two levels apart, a coarse tile is 40 fine cells, so a fine face (60) spans
  1.5 tiles. There, a fine tile maps to every coarse tile it overlaps. That
  is still sound (more overlap), done by a small table per (gap, offset).
- **For the census, also:** 2 × 2 (quarter faces) and 1 × 1 (just which faces
  a space touches, Checchi's level of detail), to see how much "where on the
  face" is worth.

## The datatype

**`PackedSpace16`** (4 × 4 tiles), one `u128`:

| bits | field |
|---|---|
| 0–95 | face f's 4 × 4 tiles at bits 16f … 16f + 15 (faces `−x +x −y +y −z +z`), bit `4i + j` within a face |
| 96–122 | pieces (`PieceSet`, 27 bits) |
| 123 | dead end: the space touches one face only (the merged pockets) |
| 124–127 | spare |

- Which faces a space touches isn't stored: face f is touched when its 16
  bits aren't 0.
- Reading face f: `(s >> (16 * f)) as u16`, an aligned field.
- Four spaces fit in a 64-byte cache line.

**`PackedSpace32`** (6 × 6 tiles), `[u64; 4]`, aligned to 32: faces at bits 36f
… 36f + 35 (0–215), pieces at 216–242, the dead-end flag at 243, and 12 spare
bits. Reading a face that crosses a word boundary takes one extra
shift and OR. Two spaces fit in a cache line.

**Per node:** a range into one array of all spaces, `first: u32, count: u16`.
A node's spaces are contiguous.

## Building it (per node, in the build task)

`SampleSpaces::of_masks` already makes each space's 60 × 60 square masks
from its samples on the face planes. Tiles come from those:

```rust
/// A 60×60 face mask → T×T tiles (bit T·i + j), set where any square in the tile is.
fn tiles<const T: usize>(face: &[u64; 60]) -> u64 {
    let w = 60 / T;
    let mut out = 0;
    for i in 0..T {
        let m = face[w * i..w * (i + 1)].iter().fold(0, |a, r| a | r);
        for j in 0..T {
            if m >> (w * j) & ((1 << w) - 1) != 0 {
                out |= 1 << (T * i + j);
            }
        }
    }
    out
}
```

That is 6 faces × 60 ORs per space: nothing against the 74–113 µs labelling.
The exact masks can be dropped once the tiles are made. Only the eye's node
needs exact data, and it keeps its `Components` (below).

## The walk on flat arrays

**The data**, owned by the culling and updated as nodes install, rebuild or
leave, not rebuilt every pass:

- `spaces: Vec<PackedSpace>`: every resident node's spaces, contiguous per
  node.
- `nodes: Vec<NodeSpaces>`: each node's range in `spaces`, with the nodes
  ordered along a **Z-order (Morton) curve**, so nodes near each other in the
  world are near each other in memory, and a breadth-first walk mostly reads
  nearby lines.
- `adjacency`: per node and face, a range in `adj: Vec<Adj>`. Each `Adj` is a
  neighbour's node index, the level gap, and which part of the larger face
  the smaller one covers. It is rebuilt when the LOD tree changes, not looked
  up every step the way `Tree::leaves_in` is now.
- `entered`: a bitset, one bit per space. 10 k spaces is 1.25 KB, which stays
  in L1. Today it is a `HashSet`.
- `queue: Vec<(u32, u8)>`: space index and the directions taken.

**One step:**

1. Pop (space, directions). Read its 16 or 32 bytes.
2. For each face f it touches whose opposite isn't in `directions` (today's
   rule):
   - for each `Adj` of its node across f, put the face's tiles into the
     larger node's frame (OR blocks of 2^gap × 2^gap tiles, shift to the
     covered part; 6 × 6 at a gap of 2 or more uses the table);
   - for each space of that neighbour, AND with its opposite face's tiles. If
     they meet and its bit in `entered` is clear, set the bit and push it
     with `directions | f`.

No hashing, no allocation, no tree descent, no `Arc` in the queue.

**The eye's space** stays exact: `SampleSpaces::space_at` on the eye's node,
which keeps its `Components`. Its 60 × 60 masks become tiles like any other
space, and the walk starts there.

**What else reads spaces:**

- the meshed spaces of a ground part (`SampleSpaces::meshed`): a short list
  of indices, made at build, unchanged;
- `sky_spaces`: the same walk, undirected, from the sky nodes;
- unseen-cave pieces: the pieces bits of reached spaces.

## Memory and cache (estimates)

| | a space | a view (~700 nodes × ~15 spaces) |
|---|---|---|
| exact masks | 2,880 B | ~30 MB |
| 6 × 6 tiles | 32 B | ~340 KB |
| 4 × 4 tiles | 16 B | ~170 KB |

- **With packed spaces the walk's working set fits L2.** A laptop core has
  roughly 1–2 MB; `lscpu` gives the real numbers. With exact masks it fits
  nowhere.
- **One overlap test** goes from 8 cache lines to one aligned field.
- **Keeping far or dropped nodes:** 1 M spaces is 16 MB at 16 B. Small
  enough to keep the walk's data for the whole streamed world, and to write
  into saves later.

## Soundness

- **Tiles:** OR coarsening only adds overlap. Mapping across level gaps by
  overlap only adds overlap.
- **Unchanged:** the walk's direction rule, the eye's space (exact), and the
  meshed spaces (exact, from the build).
- **Level changes:** the same assumption as the walk by samples. A ray-cast
  test with a fine node beside a coarse one is still owed (see
  `octant-connectivity.md`). It applies to exact and packed spaces alike.
- **Checks:**
  - the flat walk with T = 60 (exact masks, packed differently) reaches
    exactly what `walk` reaches;
  - every coarser T reaches a superset;
  - the ray-cast tests of `SampleSpaces` pass with the packed walk.

## Measure first

1. **Count spaces per node,** by level, by cells and by samples. That gives
   the real memory, replacing the estimates above.
2. **What each tile size loses,** in today's `walk` with the masks expanded
   back from tiles (no new walk yet): ground hidden at the five bench views,
   for 60 × 60 (exact), 6 × 6, 4 × 4, 2 × 2 and 1 × 1.
3. **The flat walk** against `walk`, at the chosen size: walk time, and cache
   misses (`perf stat -e cache-misses,L1-dcache-load-misses`, or Tracy).
4. **16 B against 32 B,** if 4 × 4 and 6 × 6 hide about the same.

**Go / no-go:**

- Use the smallest tile size whose hidden triangles stay within a few
  percent of exact (the threshold is the user's call).
- The flat walk goes in if it brings the walk by samples under today's
  0.9–1.9 ms.
- If even 6 × 6 loses a lot, keep exact masks for nodes near the eye and
  tiles for the rest.

## Where it goes

- `crates/visibility/src/packed.rs`: `PackedSpace16` / `PackedSpace32`,
  `tiles`, the level-gap mapping, the flat arrays and the flat walk, with
  tests.
- `CullData`: `occlusion.spaces` gives way to the node's packed range. The
  meshed spaces and the eye node's `Components` stay.
- `src/visibility/`: the flat arrays live with the culling and are updated on
  node install, rebuild and removal, and on tree changes.

## Open questions

- **Level gaps:** can two neighbouring leaves differ by more than one level?
  If never, 6 × 6 needs no overlap table.
- **First arrival wins:** `walk` enters each space once, with the directions
  of its first arrival. A later arrival with different directions isn't
  followed, though it could go where the first can't. The flat walk keeps
  this, to match today's results. A test for whether it can miss something
  in sight is worth writing either way.
- **Pieces:** they are only for unseen-cave building, so they could live in
  a separate array and shrink the space to 12 B (96 bits). Is it worth the
  second array?
- **Saves:** whether to write the packed spaces of explored chunks, so a
  revisit can walk before building.
