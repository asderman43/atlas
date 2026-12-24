# Caves are seen through their mouths

> Of the culling before 2026-12-22, whose code is gone (git `26a2dfc`). How it is
> now: `docs/culling.md`.

Proposal, 2026-12-16. Not agreed yet. The prototype is `examples/mouths.rs`;
its runs are in `docs/research/cave-occlusion-notes/mouths-*.txt`.

## The idea

- **Labels.** In each column, from the top: open cells down to the first
  rock cell are **sky**, and open cells below it are **under**. Rock is a
  cell with eight solid corners, as in the rock test today.
- **Mouths.** A mouth is an under cell touching a sky cell (26 neighbours).
- **Why it holds.** The cells a straight line crosses follow one another by
  a face, an edge or a corner. On a line from an eye in sky to an under
  cell, through open cells, the first under cell follows a sky cell, so it
  is a mouth. A cave with no mouth between it and the eye is hidden.
- **Any labelling works.** The argument never uses how cells were labelled.
  So mixed LOD levels, a node whose neighbour above isn't known, and edits
  all stay sound, as long as mouths are also found across node faces. The
  column rule is just a cheap labelling that keeps mouths few: 0–15,000
  cells in a 300³ region at level 0.

## Per chunk, at build, from the masks

- `sky row = sky row above & open row`, `under = open & !sky`, and
  `mouths = under & (sky grown by one cell)`. These are bit operations on the
  `Masks` rows: a few thousand 64-bit operations per node (an estimate, not
  timed).
- A node's top row takes the node above's bottom sky row. If that node isn't
  known, its top row counts as under, and the face between them then holds
  mouths: still sound.
- **The mesh:** always mesh the ground (sky cut cells); mesh a piece's caves
  (under cut cells) only once seen. This replaces the margin rule of
  `surface_pieces`, which keeps the caves inside every surface piece.

## Per pass, from the camera

- **The mouth map.** When every eye the motion box allows is in sky:
  - draw the mouths into a 6 × 128² cube map round the eye, nearest depth
    per pixel, each mouth grown by the motion box;
  - leave out mouths the rock cube hides, since a visible line's part up to
    its mouth is visible too.
- **The test.** A box of caves is hidden if no mouth in its pixels is nearer
  than its far side, or if the rock cube hides it.
- **Motion** grows the openings, so nothing thins away. The rock test
  collapses at speed because motion thins its rock; this test doesn't.
- **What counts as seen, for building:** test from the eye as it is, not the
  motion box. A cave piece then gets built a pass after it comes into view,
  the delay `docs/visibility.md` already accepts. Drawing keeps the box.
- **Eye in a cave:** no mouth test; rock and the padding, as now.

## Measured

How the runs were made:

- 5³ chunks round the eye, from the generator.
- The truth: each triangle's middle ray-cast through the rock cells. The
  rays are only the answer key, not the method.
- Every hidden piece was checked from 9 eyes over the motion box (corners
  and middle).
- 12 eyes × 5 motion boxes at level 0, plus 8 coarse regions. **No hidden
  piece had a triangle in sight in any run.**

**Level 0, caves split from ground.** Cave triangles hidden by rock alone /
by mouths + rock. In the game's box, ahead is about 60 ms.

| eye (3 above ground unless noted) | caves, of all | in pieces with one in sight | still | 60 u/s | diving 60 u/s | 120 u/s | ±4 |
|---|---|---|---|---|---|---|---|
| ticket (-12981, -16031) | 94.1% | 0.2% | 94.1 / **99.6** | 88.2 / **99.5** | 80.0 / **99.3** | 58.4 / **99.4** | 12.7 / **99.2** |
| mountain (-795, -194) | 89.5% | 0.6% | 95.0 / **97.8** | 87.8 / **93.8** | 81.8 / **91.4** | 61.8 / **81.1** | 15.7 / **61.1** |
| (9000, 9000) | 89.6% | 0.7% | 95.0 / **97.0** | 83.6 / **88.9** | 76.7 / **86.1** | 49.5 / **74.1** | 8.5 / **59.8** |
| (-3000, 2000), 40 up | 90.5% | 0.8% | 91.7 / **96.2** | 76.6 / **86.5** | 68.0 / **82.7** | 37.2 / **66.9** | 8.1 / **48.6** |

- Nearly all full-detail triangles round the eye are cave walls, and almost
  none of them are in sight.
- Mouths + rock hides nearly all of them standing still, and most of them
  at speed.

**Coarse levels.** Here every node of the region is at level L, so this is
harsher than the game, where coarse nodes are far away.

- **Mouths don't help.** With 4–8-unit cells the crust over the caves is one
  or two cells thick, so mouths are everywhere: 89 k–200 k cells.
- **The split still pays.** Caves are 85–87% of triangles at level 2 and
  70–73% at level 3. Only 2–12% of cave triangles are in pieces with any in
  sight.
- **Rock** hides 71–91% of level-2 caves from a still eye, which is what
  decides building.

**Cost** (prototype, one thread, not optimised):

- the mouth map: 0.05–1.6 ms with few mouths, 5–9 ms on the mountain,
  including the rock test of each mouth;
- the box tests: 1–38 ms for 900–1,700 pieces in 4-cell boxes;
- the rock tests in the same runs: 13–44 ms.

## Risks

- **A gap at a mouth into an unseen cave.** It can't be looked into, since
  the mouth cell is itself a mouth and the eye looking at it marks it seen.
  But sunlight could pass through it into built geometry below.
- **The truth reads only triangle middles.** A triangle partly in sight
  with its middle hidden isn't counted.
- **Coarse caves depend on the rock test from a still eye.** Coarse mouths
  need a better labelling (cells joined to the sky only through openings
  wider than a few cells) or finer labels. That is not worked out.

## Order of work

1. Labels and mouths from `Masks`, across node faces, with a test that any
   labelling's mouths catch every line (random fields).
2. The ground/cave split in step 4's wanted mask.
3. The mouth map in the pass, combined with rock per box. Seen, for
   building, from the eye as it is.
4. Measure at the ticket view and on a flight: resident triangles by level,
   pass time, pops.
