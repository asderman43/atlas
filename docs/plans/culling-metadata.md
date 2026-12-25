---
status: agreed
updated: 2026-12-25
---

# Plan: one small metadata per chunk for terrain out of sight

## Now

- Done: many methods measured on 21 scenes; the user chose `words`, the only one left in the code.
  Numbers and what was dropped: `docs/research/culling-metadata.md`.
- Tried after it and dropped: a stricter flood fill, 40 times slower.
- `dev` is merged in, with the chat setup, git hooks and CI.
- Next: more speed (the user, 2026-12-25). No PR into `dev` before that. Which speed is to be agreed
  first; what could be gained is under "Potential" in the research note.
- Doubt: `words` misses some chunks for a few frames while moving, worst at "up over a ridge".

## The brief

What the user asked for, in their words, kept for the goal and the measures. Two orders that were
only for that research are taken out. On how to work, `CLAUDE.md` holds.

### Research: one small, fast per-chunk metadata for not keeping unseen terrain

#### Goal
atlas is a Bevy 0.16 marching-cubes voxel terrain. Find methods that decide which
chunks can't be seen, so they are not drawn and, where possible, never built or
dropped from memory. This covers underground chunks and terrain hidden by other
terrain, for example everything behind a mountain.

- ONE metadata per chunk answers both. No separate data for caves and horizon.
- Horizon occlusion works from level 0 up: a near hill hides what is behind it,
  as a far mountain does. The same method and data serve every level.
- Use as few bits per chunk as possible and run as fast as possible. The datatype
  and the algorithm are completely open.

Bring me working options with measurements and I will choose. Don't choose for
me. At least one option must work in the running game.

#### Setup
- This prompt is the agreed design.
- Read CLAUDE.md and docs/memory/lod-streaming.md. docs/memory/culling.md
  describes the old graph culling on dev, not the baseline: read docs/culling.md
  at c43e93b instead, and rewrite the memory file once that commit is over.
- The baseline is commit c43e93b on feature/culling: the line-of-sight model
  (crates/visibility/src/seen.rs and solids.rs, src/visibility/) together with the
  horizon walk for level 3 and up (far.rs). It was cut from an older dev. Make
  feature/culling-metadata from current dev and bring that commit over, keeping
  dev's newer docs, agents and file splits (expect conflicts). Check that it
  builds and passes tests first.
- The line-of-sight model reads a 32 KiB solid-sample mask per chunk. That is the
  memory to beat.
- This is Windows: the memory cage in CLAUDE.md is Linux only. Cap what the
  harness allocates, run one game or heavy bench at a time, and run no builds or
  agents while timing.

#### Already tried: read first
docs/culling.md, docs/visibility.md, docs/cave-mouths.md, docs/occluder/*,
docs/research/cave-occlusion.md, and "What this replaced" in docs/culling.md on
feature/culling. Failures I saw in game: in hills it started drawing everything,
and the smallest entrance hole did the same. I don't understand why the flood
fill failed and suspect an implementation bug. It is cave_walk in
crates/visibility as dev has it now (26a2dfc); c43e93b deletes it, so reproduce
it first, before bringing that over or in a separate worktree. Say with a
small scene and a test whether it was a bug or a limit of the method, and explain
it in plain words. A failed method may come back if you can say what is different.

#### The hardest problem so far
What exactly does a bit mean by "occluded"? When small parts of two regions or
faces connect, the whole thing counted as open and everything behind it was drawn.
Every candidate must say how it handles this, and the harness needs a scene for it.

#### Ideas of mine: examples, not the direction
- An octree packed into a few u64 words saying what is occluded, with a lookup
  table deriving more from context such as the direction of the visit.
- A hole somewhere far away should not reveal what is under my feet, because my
  area isn't really connected to that underground. Air through a hole IS
  connected, so test what could replace connectivity: direction, straight-line
  reachability, portal position and size, distance.
Treat these as one or two candidates among many. Don't let them narrow the search.

#### Candidates
Six or more that differ in kind, not variants of one idea. For each, write
down before coding:
- bytes per chunk, and whether they outlive the chunk's samples and mesh;
- what the bits mean;
- how they are built, updated on edit and read, at level 0 and at coarse levels;
- how they exist for a chunk that has never been built;
- whether a hidden chunk is proven unseen or only probably unseen;
- the scene you expect to break it.
Keep the generator a pure function of position, record edits, keep bevy out of
the pure crates, never block the frame.

#### Harness
Before comparing, extend isosurface_bench -- culling into a headless test on the
scenes below. Its present truth uses the baseline's own line test
(Solids::clear, which can pass what is thin), 4000 random points a chunk and
levels 0 to 2 only, so the baseline scores perfectly by construction. Build a
truth that shares no code with any method, the baseline included (an exact
cell-by-cell walk per screen pixel, or an ID render with everything built), over
all levels. Fix scenes and truth before comparing. A later change may only make
them stricter, and then every method and the baseline are run again.
- underground: a pinhole entrance near the eye, a hole far from the eye, a dug
  shaft, a cave mouth, an eye inside a cave, two regions joined by a small part;
- horizon: hills, hillside, mountain, a mountain with a range behind it, a valley
  seen over a ridge, a peak sticking out above a nearer ridge (it must stay
  drawn), a gap or tunnel through a mountain, a tower and a dug notch built by the
  player on far terrain;
- movement: a moving eye, and flying up over a ridge so hidden terrain comes into
  view.

#### What to measure, per method and scene (release build)
- Bytes per chunk, plus shared tables and working memory, and the total.
- Chunks and bytes resident, underground and horizon reported separately.
- Triangles drawn against truth, and visible chunks wrongly hidden.
- Build time per chunk, update time on an edit, and cull time per frame (median
  and worst), still and moving.
- How long terrain takes to appear when it comes into view.

#### Potential
For each method that survives, estimate how good it could get if optimised:
fewest bits and fastest time, and from what (bit packing, fewer bytes touched,
cache layout, SIMD, threads, lookup tables, incremental update, GPU). Count the
operations or bytes the estimate rests on, label it estimated, keep it apart from
measured numbers, and say how much work reaching it would take. Where a cheap
prototype can test an estimate, build it and measure.

#### Working in game
A method works if:
- against a frame with culling off, it shows no hole (examples/image_diff);
- unseen chunks, underground or behind terrain, hold no samples and no mesh. Two
  exceptions, each with its bytes reported separately: the edit window
  (docs/memory/window-edits.md) keeps its samples, and a hidden chunk whose
  shadow is in view may keep a mesh or a cheaper shadow stand-in;
- hills and both hole scenes don't fall back to drawing everything;
- a hidden mountain or ridge that casts a shadow into view still casts it.
Put each finalist behind its own ATLAS_EXP flag so I can try them myself.

#### Delete what doesn't meet the baseline
- Where the baseline has the measure (resident memory, bytes read per chunk,
  frame time median and worst, triangles against truth, visible chunks wrongly
  hidden, time to appear), a method must be no worse.
- Where it has none (the baseline builds no metadata), use a budget: building a
  chunk's data, or updating it on an edit, takes at most 10% of the time it takes
  to build the chunk.
- Compare on the same machine and scenes. Run timings at least three times; a
  difference inside the run-to-run spread counts as equal.
- Delete a failing method only after you have tried to fix the measure it misses
  and written its numbers and potential estimate into the record.
- Commit it first, then delete its code, flags, and the tests and benchmarks only
  it uses in a commit of its own, so git can bring it back. Keep the harness, the
  scenes, the baseline (far.rs included) and all documents.

#### Loop and record
Research (researcher agents, one per separate question), invent, screen in the
harness, make variants of what is promising, wire the best into the game, and
when one fails add the failing case to the harness and go again. Use implementer
and mechanic agents for bounded pieces and a reviewer agent on anything you call
working. Check their claims yourself. Keep docs/research/culling-metadata.md with
every candidate (deleted ones too), its numbers, why it was dropped and what is
next, so a fresh session can continue. Commit after each round. Keep
python scripts/check_docs.py passing.

#### Stop and report
Aim for at least two working options that trade off differently. Don't stop with
none while you have untried candidates or variants. Stop with one or none only
after three rounds in a row with no improvement, and say what blocks it, with the
numbers.
Report a table: method, bytes per chunk, resident memory, build time, frame time, over-draw, misses,
proven or heuristic, potential bytes and time, effort to get there, and the flag
to run it. Add your recommendation in a few lines and leave the choice to me.
