---
status: agreed
updated: 2026-12-25
branch: feature/object-visibility
---

# Objects that reach into a shown chunk

Trees, buildings, things hanging in caves. The user's rule: "if the top of the tree touches a shown chunk show it",
or objects as a wholly different kind of data, shown by the chunks in sight and some logic of their own.

## Now

- **Agreed 2026-12-25**: "build it with the height check". So question 1 is answered by *a*, the one rule by height.
- **Built, for trees**; buildings and hanging things only fit the type. How it works now: `docs/memory/culling.md`, "Objects".
- One departure: every chunk *known* to be open air counts, not only those a line reached. The fan notes no lines through air.
- Measured against `c7250e7`: `docs/research/object-visibility.md`, "In the game".
- Next: the user looks at it, then `/finish-feature`.

## Tasks

1. [x] The fan's record of the chunks its lines go through, with the lowest line. Check: its tests, the replay's digest.
2. [x] Objects, their lists and the rule in `crates/visibility/src/objects`, held to brute force.
3. [x] The game: trees by the lists, in group meshes; grass apart.
4. [x] Trees of chunks never built (`foliage/rim.rs`).
5. [x] Measured against before: pictures, a flight, the pass, triangles, memory. Docs.

The prototype and its scenes stay on `experiment/object-visibility` (`crates/visibility/examples/object_visibility`).

Numbers: [object-visibility](../research/object-visibility.md). What others do:
[rules](../research/objects-visibility-rules.md), [unbuilt chunks](../research/objects-unbuilt-chunks.md),
[drawing](../research/objects-drawing.md).

## Recommendation

**Objects are a data type of their own, apart from the chunk's ground.** Each knows which chunks its triangles
really touch. One rule draws them:

> An object is drawn if it touches a chunk that is shown (ground drawn, or open air reached), or one that a line
> of sight went through, **if it stands as high there as the lowest of those lines**, a fifteenth of the chunk to spare.

So a tree behind a hill whose top shows needs no rule of its own: you see it through a chunk your line crossed.
Quake and Source work this way: an object is listed in every cell its box touches, and a cell counts when its *space*
can be seen into. Their cells hold no rock, so that says the rule is right, not that it is cheap here.

**The others measured**: strict, only chunks that are shown; and the plain one rule, any chunk a line went through,
whatever the object's height. All by the fan's own 512 lines a pass, after 600 passes at rest:

| | all neighbours | strict | plain one rule | **one rule, by height** |
|---|---|---|---|---|
| in sight, not drawn, ten scenes | 1 | 23 | 0 | 0 |
| the same on the move, 70 looks | - | 220 | 0 | 6 |
| triangles, times the strict rule: hills | 3.3 | 1 | 3.3 | 1.5 |
| hillside | 2.4 | 1 | 2.4 | 1.4 |
| mountain | 1.9 | 1 | 1.3 | 1.1 |
| ten scenes | 1.53 | 1 | 1.36 | 1.10 |
| **drawn in whole groups** (point 4): hills / hillside / mountain / ten | - | 1 | 3.3 / 2.4 / 1.3 / 1.36 | 2.1 / 1.8 / 1.1 / 1.17 |

- **The plain rule is as dear with the fan's lines as with 30,000**: within a second they draw the same objects, all but
  2 of 69,514. On hills it draws as much as all neighbours.
- **The height is what makes it cheap**: most trees of a crossed chunk stand under the line. Hidden behind the hill,
  they aren't drawn. No line is tested against an object: one number a chunk.
- **Noting it costs the pass 14 us at rest and 20 on the move**, of some 390 and 460 (4 %).
- **An object in sight is drawn within 11 to 26 passes** of a cold start (0.2 to 0.4 s; half by the 9th); by the
  strict rule within 11 to 16. At rest none goes away again; on the move none did while it was in sight.
- Its 6 lost are trees on the mountain, 106 pixels at most, drawn after 7 passes at most. The strict rule's 23 at rest
  are 13 trees and 10 buildings, up to 4,639 pixels, and stay lost.

## How it works

1. **What it touches** is told once, when the object is made, triangle by triangle, on the grid of the finest
   chunks. So an L-shaped building isn't listed in its empty corner. Trees get 0.36 units extra for the wind.
2. **Levels.** It is listed under the chunks of every level over those. When a chunk beside it changes level,
   nothing needs doing. When its own does, its objects are made anew, as now.
3. **The fan notes the chunks its lines from the eye go through**, and the lowest line in each: built on this branch, in
   both `Fan::line` and `fan/eight.rs`, a write by place in its list. It lasts as what it met does: a second, or
   while the eye rests. Lines from round the eye don't count. No line looks for objects.
4. **Drawing.** Objects of a chunk with the same list are one group, drawn while any chunk of the list counts. By height,
   it shows if its highest object does; so hills cost 2.1 and not 1.5. Cut by height into 15 bands: 1.7, for half as many
   groups again. What crosses a side is only in such a group, never in the chunk's own mesh too: nothing is stored twice.
   - It makes more meshes: 33 to 1,000 in the game's five scenes, by either rule; copies need 16 to 165 (strict).
   - Bevy 0.16.1 draws them in a few calls on Vulkan, which atlas gets on Windows, custom shader or not. On DX12
     each is a call. Read in the source, not seen in a capture. If it fails, the copies come back: 19% of
     the triangles twice.
5. **Digging, felling, moving.** The chunk's lists are made again (about 50 us in the test); for a moving object,
   its own (0.5 us for a tree).
6. **Shadows.** A hidden object that is built keeps its shadow. One never built has none.

### Does it collide with instanced rendering?

**No.** The lists say *which* objects show; a mesh or instances is *how* they are drawn. A group is a list of
objects, so for one kind it can be a merged mesh, for another a run of instances. **Each kind chooses; the
lists, the rule and the unbuilt chunks stay the same.** Nothing in atlas is instanced today, on any branch: trees with
their grass, and far cards, are one merged mesh a chunk.

- **Suits instances**: many exact copies of a detailed shape. Building parts, stalactites from a few shapes.
- **Doesn't, as it is**: trees and grass. Each tree is made with its own lean and tint. Cards are two triangles.
- **Where they touch**: only the group meshes (point 4) would be replaced, for that kind. Bevy's own instancing takes an
  entity an object, each hidden singly. Its one free number an instance (`MeshTag`) already holds the crossfade, so
  other differences need a shader and buffer of our own; then hiding a group is ours to do too.

### Objects of a chunk that was never built

**Each kind says how far it reaches at most. Every unbuilt chunk within that reach of one that counts is asked**
for what reaches out, not only those beside it: a fine chunk is 60 units, and a longer thing can hang through one
whole. Anything longer than its kind allows is refused. Minecraft does so for its structures: where they start is
known before the terrain, and none is looked for further than 8 chunks away.

- **Trees**: their reach is under one chunk, so those beside are enough. The four columns of ground under each candidate
  near the side tell it. This gave exactly the chunk's own trees; 0.13 ms on fine chunks against 64 for building,
  2.5 against 46 at level 2, nothing saved at level 5.
- **Buildings**: a list of sites that depends on position alone, with each one's size. Not tested.
- **Hanging things**: a fixed largest length, and a fixed largest search up for the ceiling. So each place needs one
  column, not a chunk. Not built: the game places none yet.

The one rule counts more chunks, so more are asked: not measured. Ask a little ahead, or an object appears late.

## Measure first, before building

1. **In the game**: that the log says Vulkan and "GPU preprocessing is fully supported", the draw calls in a
   capture, and the frame time with 100, 600 and 1,000 group meshes.
2. How many unbuilt chunks are asked, and how late an object appears: a pass isn't a frame there, nor a chunk
   built by the next pass. And with the camera looking one way, when half the lines go there.

## Built in parts, after that

1. Grass apart from the trees' mesh; objects and their lists in a pure crate, with the prototype's checks as tests.
2. The fan's crossed chunks with their lowest line, if that rule is chosen.
3. The game: trees by the lists. A hidden chunk's trees hide, which they don't now.
4. Trees of chunks never built, by their columns.
5. Buildings and hanging things, when there are any; each kind says what it touches, how far it reaches, what reaches
   out of a chunk, and whether it is merged or instanced.

Each part is checked against brute force, and by a picture against one with everything built.

## Questions, as asked

1. **What shows over a hill from a hidden chunk: drawn or not?**
   - a. **Suggested:** the one rule by height. Nothing in sight stays lost, for 1.1 to 1.5 times the object
     triangles on the ground (1.1 to 2.1 in whole groups), and 14 to 20 us a pass.
   - b. The plain one rule: the surest, nothing lost even on the move, for up to 3.3 times.
   - c. The strict rule, your words to the letter: cheapest, but those 23 vanish.
2. **Is a large building drawn whole** when one corner touches a chunk that counts? Assumed yes. Cut into parts
   it would draw less, but you could see it end.
