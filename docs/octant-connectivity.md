# Octant connectivity: which faces a straight line can join

Proposal, 2026-12-17. It follows the octant walk (`octant-walk.md`:
built, measured, full faces hid nothing) and the research in
`research/occluder-policies.md`. **Built in the visibility crate and
measured the same day, not wired into the game.** Results first.

## Measured (2026-12-17)

**Fact 1 holds.** `atlas_mesh` test `empty_corners_join_only_along_empty_edges`
flood-fills each of the 256 cases' pieces: two empty corners share a piece
exactly when empty edges join them. The body diagonal needs no interior join
(two empty corners on it are two pieces; two solid ones are too).

**Built** (`crates/visibility/src/octants.rs`, `regions.rs`):

- `Components::of_box`: 6-connected empty samples by runs, any box.
- `OctantLinks::of_masks(masks, rule)`: the 36 link bits per octant, for the
  three rules, plus 6 bits: which faces aren't full. Every step of a chain,
  not only at the octant's faces, goes through a square with a corner in K.
  That is as cheap, tighter, and still sound: the point where a line
  crosses a square is empty, and inside the square that empty point joins
  an empty corner (along the edge, if the point is on one).
- `link_walk`: the walk below.
- `SampleSpaces::of_masks`: a node's spaces by samples (the section "The
  same fact for today's spaces"). Their face masks are the squares with a
  corner of the space, so today's `cave_walk` runs on them unchanged.
- Tests: components against a flood fill, the diagonal seam, the U tunnel,
  the rules nested and full faces linking nothing, rays through octants of
  noise, blob and generated fields (every line that meets no triangle is
  linked), the walk's U, two caves in one octant (links keep them apart,
  full faces don't), the change of level, unreached octants against
  ray-cast triangles, and sample spaces against ray-cast triangles in
  scenes of thin, diagonally pinching tunnels (407 k triangles checked, 51
  nodes hidden only by samples). Mutations that make the links or the
  sample spaces too tight fail the ray-cast tests.

**Census** (`isosurface_bench -- culling`, five views; the share of link
bits 0 in octants that aren't all rock or all air):

| | open | touch | tight | faces full (all octants) |
|---|---|---|---|---|
| buried L0 (valley, far caves) | 32–33% | 32–33% | 33% | 6–7% |
| buried L1 | 26–69% | 27–71% | 29–72% | 61–80% |
| buried L2 | 40–51% | 42–53% | 49–58% | 81–85% |
| surface L0–L2 | 7–31% | 10–31% | 10–31% | 0–6% |

Buried L3–L5 octants are all rock. **Buried octants keep most links set,
and the per-component link changes almost nothing** (33% vs 33% at L0).

**What it hides**, ground meshes hidden whole, beyond the cave walk and the
horizon (as `octant-walk.md`'s table):

| view | cube still / 120 u/s | full faces | links open | links tight | link walk |
|---|---|---|---|---|---|
| valley floor | 6239 k / 1124 k | 0 | 51 k / 0 | 51 k / 0 | 6.7 ms |
| on the ground | 4634 k / 3958 k | 7 k | 28 k / 24 k | 53 k / 49 k | 4.0 ms |
| high up | 0 / 0 | 0 | 1 k | 1 k | 6.9 ms |
| far, caves | 6462 k / 1564 k | 0 | 0 | 0 | 6.6 ms |
| spike flight | 2393 k / 0 | 0 | 0 | 0 | 7.7 ms |

The walk reaches 57–78% of octants, about what full faces reach. Tight
links take 350–570 µs a node on one thread (the estimate was 50–100 µs).
**Go / no-go: no-go for the octant data**, as "Measure first" says when
buried octants keep most links.

**Spaces by samples: a large gain.** 26% of today's spaces (640–1103 a view)
split under 6-connectivity. Nine in ten of the sample components touch one
face only (pockets the surface cuts at the face): they lead nowhere, so
each face's are merged into one space, which changes nothing hidden and
keeps the walk cheap. Ground hidden whole by the cave walk, with the
horizon:

| view | by cells | by samples | cube beyond samples, still / 120 u/s | walk by cells / samples |
|---|---|---|---|---|
| valley floor | 3773 k | 5837 k | 4217 k / 852 k | 1.4 / 2.6 ms |
| on the ground | 993 k | 2073 k | 3554 k / 2878 k | 0.9 / 1.7 ms |
| high up | 5 k | 795 k | 0 / 0 | 1.3 / 2.0 ms |
| far, caves | 3513 k | 6631 k | 3343 k / 922 k | 1.7 / 2.7 ms |
| spike flight | 3 k | 1061 k | 2085 k / 0 | 1.9 / 3.4 ms |

- At 120 u/s the walk by samples alone hides more than cave walk + horizon
  + cube today in four views of five (valley 5837 k vs 4897 k, far caves
  6631 k vs 5078 k, high up 795 k vs 5 k, spike 1061 k vs 3 k), and it
  doesn't erode with motion.
- Labelling by samples costs what labelling by cells costs: 74–113 µs vs
  81–122 µs a node, one thread.
- The caves it newly hides connect to open space only where cells meet
  across a diagonal pinch. The surface is closed there, so they are sealed.

**Next, to agree:** spaces by samples in the game, in place of spaces by
cells (the changes are listed under "The same fact for today's spaces").
Each of `Part::spaces`, the eye's space, `sky_spaces` and the unseen-cave
pieces then reads `SampleSpaces`. Then measure the cube against
`ATLAS_EXP=norock` on top of it.

## Why change the question

- **Measured** (`octant-walk.md`): the walk reached nearly every octant. At
  level 0, buried nodes had 0% full faces, and walk + shadows hid nothing
  beyond the cave walk and horizon in 4 of 5 views, at 1.7–3.2 + 4.2–4.6 ms.
- **"Is the plane full?"** needs all 961 samples of a face solid, and caves
  carved at every step answer no almost everywhere. Minecraft found the same:
  opaque chunk walls culled about 1 chunk in 100, connectivity between faces
  50–99% (Checchi 2014, in the research note).
- **The new question, per octant:** can a straight line get from face A to
  face B through open space inside it? Two facts make it cheap and sound:
  1. open space splits the way the triangle table splits it, and
  2. a straight line only moves one way along each axis.

## Fact 1: empty samples join only through faces

**The rule.** The table keeps empty corners apart on every ambiguous face:
set bit = empty, set corners separated in all 192 (case, face) pairs
(`transvoxel-face-ambiguity.md`). So solid joins diagonally, and two empty
samples lie in the same open **component** only if a chain of empty samples
joins them, each step ±1 along one axis (6-connectivity).

**Example** (2D, marching squares with the same rule; `#` solid, t and b the
two components):

```
values           components
0 0 0 0 0        t t t t t
0 0 A 0 0        t t A t t
0 0 0 1 1        t t t # #
1 0 1 0 0        # t # b b
0 1 0 0 0        b # b b b
0 0 B 0 0        b b B b b
0 0 0 0 0        b b b b b
```

- The solid samples (3,0), (4,1), (3,2), (2,3), (2,4) touch only at corners.
- The three squares where they meet diagonally are ambiguous, and the table
  joins the solid corners. The surface is one line from edge to edge.
- (3,1) is t through (2,1); (3,3) is b through (4,3). A and B are apart.

**Why it blocks sight.** The surface is closed and consistently wound. It
separates the components. A line from one component to another crosses it
from empty to solid, so it meets a front-facing triangle first. The
assumptions are the rock test's (`culling.md`): the eye is in open space,
and cold stand-ins count as full.

**Stronger than what we have.**

- A full plane separates components, so the full-face rule is a special case.
- `Regions` today labels open **cells** (a corner empty, `regions.rs`). Every
  cell along a diagonal seam has an empty corner, so it joins components the
  table separates. In the example, cells would join A to B.

**To verify** (verified, see "Measured"). The face check covered faces only. A cube can also have two
empty corners on its body diagonal (no face shows it). A test over the 256
cases: two empty corners lie in one empty piece of the cell's triangles if
and only if a path of empty edges joins them. Any case that fails gets its
interior join added to the labelling.

## Fact 2: a straight line is monotone

- **One way per axis.** With the eye box on the low side of an octant in x, y
  and z, every line through the octant moves +x, +y and +z.
- **Through cells.** The cells it passes form a chain of face neighbours, each
  one step in an allowed direction (a 3D DDA; a line through an edge or corner
  counts as two or three steps in either order).
- **In one component.** It never crosses the surface, so it stays in one
  component K. Every cell it passes has a corner in K, because each empty
  piece of a cell holds an empty corner of its component.

## The bits

Per octant, per **sign set** (the direction along each axis), per entry face a
and exit face b:

link(a, b) ⇔ ∃K[K ∈ components(octant) : a chain of cells, each with a corner in K, steps only in the set's directions from a cell on face a to a cell on face b]

- **Entry and exit.** The entry faces are the 3 facing the eye, the exits the
  other 3: 9 bits per set. Reversing a monotone path gives one for the
  opposite signs, so 4 sets cover all 8: **36 bits per octant**, one `u64`
  each (64 B a node, 28 bits spare).
- **Through a face.** A chain enters or leaves only through a cell whose
  square on that face has a corner in K. Otherwise the line crosses solid
  samples there. This keeps the link at least as strict as the full-face rule.
- **Cheap version first** (sound, looser): monotone over cells with any empty
  corner, AND some component touches both faces. The census measures the gap.

## Built from the masks

1. **Components per octant:** runs of empty samples per sample row (`!row`),
   joined to the runs they overlap **exactly** in rows y−1 and z−1, then
   union-find. That is `Regions::of_masks` on samples instead of cells, over
   each octant's 31³ samples (boundary samples shared). Labels are per octant:
   a join made outside the octant can't carry a line inside it.
2. **The cells of K:** q = OR of the four sample rows a cell row reads, masked
   to K. A cell row is then `q | q >> 1` (a cell at x has corners at x and
   x + 1).
3. **One sweep per (sign set, entry face)**, for the cells of K, all octants
   at once (two x-halves per word, y and z restart at 30):

```rust
/// Spread `seed` along +x through runs of `open` (Kogge–Stone, 6 rounds).
fn fill_right(seed: u64, open: u64) -> u64 {
    let (mut f, mut p) = (seed & open, open & !(1 << 30)); // not across the octant boundary
    for s in [1, 2, 4, 8, 16, 32] {
        f |= (f << s) & p;
        p &= p << s;
    }
    f
}

for z in 0..60 {
    for y in 0..60 {
        let mut seed = entry_seed(y, z);         // cells of K on the entry face
        if y % 30 != 0 { seed |= r[y - 1][z]; } // came from below
        if z % 30 != 0 { seed |= r[y][z - 1]; } // came from behind
        r[y][z] = fill_right(seed, open[y][z]);
    }
}
// exits: +x if bit 29 / 59 in some row of the octant, +y if any r[29 or 59][z],
//        +z if any r[y][29 or 59]; each ANDed with K's open squares on that face
```

   A −x set uses `fill_left`; −y or −z run the loop backwards.

**Cost (estimated, not measured):**

- Labelling costs about what `Regions` costs today (cull data, all of it, is
  0.43 ms a node).
- 12 sweeps × 3,600 rows × ~25 ops ≈ 1 M ops, about 50–100 µs a node at full
  resolution, per group of components swept together. The tight version
  multiplies that by the components touching an entry face, a number to
  measure.
- **Half resolution:** a coarse cell is open if any of its 8 fine cells is.
  A monotone fine path is then a monotone coarse path, so it stays sound at
  about 8× less.

## The walk

1. **Sign set** per octant from the eye box. On an axis the box overlaps,
   OR the links of both signs.
2. **Through an octant:** entered through face a, it may leave through b
   only if link(a, b). The neighbour is entered through its opposite face:
   every octant overlapping the patch, at any level.
3. **Start** from every octant the eye box touches, all exits open. Eye in
   rock: nothing is hidden (`surely_open`, as today).
4. **Mixed levels:** each octant's links come from its own node's samples.
   Across a change of level the line's point on the face may be empty on one
   side and solid on the other (a fine tunnel ending on a coarse face), so
   it enters rock without crossing a triangle. As built, an octant entered
   across a change of level is taken as entered from anywhere: it may leave
   through any face that isn't full. That is the full-face walk's
   assumption, and the rock cube's.
5. **Later, storing nothing:** the straight-through rule and slope intervals
   (`research/occluder-policies.md`) go in the same walk.

Face shadows (`shadows.rs`) go: they hid 601 k triangles in one view and
nothing in four, at 4.2–4.6 ms a pass.

## The same fact for today's spaces

`Regions` on 6-connected empty samples instead of open cells would split
today's spaces wherever a diagonal seam seals a cave off. The cave walk and
`sky_spaces` would gain with no new data. What changes:

- face masks become 61 × 61 samples, shared exactly between same-level
  neighbours;
- a cut cell can lie in two spaces (`Part::spaces` is already a list);
- the eye's space: every component with an empty corner in the eye's cells
  (and the slack ball's).

This can be measured on its own, before any octant work.

## What it can't do

- **Surface air:** air above the ground is monotone in every direction, so
  surface octants have every link set. The gain is in buried octants.
- **Large chambers:** an open cave bigger than an octant links straight
  through.
- **Holes:** the walk knows a face links, not where on it. The corridor case
  (`octant-walk.md`) needs slope intervals.

## Checks

- **The table:** the interior-ambiguity test above.
- **Components:** the example above as a 3D staircase seam. The two sides are
  separate components and every link across the seam is 0; today's `Regions`
  joins them.
- **Soundness, brute force:** random fields with many saddles. For every
  straight segment from face a to face b that meets no triangle of the
  octant's mesh, link(a, b) is set. The walk then passes the existing
  `hidden_octants_hold_nothing_in_sight` test.
- **Monotone:** a U-shaped tunnel gives 0 for its through pair, a straight
  one 1.
- **Half resolution:** every full-resolution link is also set at half
  resolution.

## Measure first (before any game code)

1. **Census** in `isosurface_bench -- culling`, at the five views of
   `octant-walk.md`: the share of link bits that are 0, by level and surface or
   buried, for three versions: open cells monotone, the cheap AND, and the
   tight per-component link. Also: how many of today's spaces split under
   6-connectivity.
2. **If buried links are mostly 0:** triangles hidden beyond the cave walk
   and horizon, walk time, and build µs per node, against the cube (the table
   in `octant-walk.md`).
3. **Go / no-go:** if buried octants keep most links set in every version,
   the octant data stops here. The remaining options are the walk rules that
   store nothing, and a GPU box-against-depth test (research note).

## Where it went

- `crates/visibility/src/octants.rs`: `Components`, `OctantLinks([u64; 8])`
  (`of_masks`, `Rule`), `link_walk`. Experiment: nothing in the game reads
  it.
- `crates/visibility/src/regions.rs`: `SampleSpaces` beside `Regions`, for
  the comparison.
- `examples/isosurface_bench.rs` `-- culling`: the census, the walks against
  the cube, the sample spaces against today's. Face shadows left the bench
  (measured in `octant-walk.md`).
- `zones.rs` and `shadows.rs` stay for now: the probe (`probe zones`) draws
  them. With the octant data a no-go they can go, together with
  `octants.rs`'s links, once spaces by samples are decided.
