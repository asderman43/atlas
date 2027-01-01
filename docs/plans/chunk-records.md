---
status: proposed
updated: 2026-12-25
---

# Plan: one record per chunk, shared by culling and storage

## Now

- Proposed, not agreed as a whole. Nothing is built. Decided: what goes to disk ("On disk").
  It goes with [chunk-storage](chunk-storage.md): that plan says how samples are
  kept, this one what is kept *about* a chunk, and how sight decides what stays.
- The user's wish (2026-12-25): the storage holds the metadata, and the culling marks chunks as hot, possible and so on,
  so that they don't fully disappear.
- Numbers are *estimated* unless marked. The culling's lessons and its brief are `2026-12-25-culling-lessons.md` and
  `culling-next-datatypes.md`.

**Today** the two hardly talk. The culling keeps its own list of what it knows, and so does the stream. When a chunk leaves
the selection, its metadata is thrown away with its mesh (`Culling::node_gone`). Coming back, it stops every line until it
is built again, and hides all that lies behind it from the search.

## The record

One for each chunk **of every level** (`NodeKey`), owned by the store and changed only on the main thread.

| Part | Size | Goes |
|---|---|---|
| version, state, pins | some 50 bytes | with the record |
| **metadata**: `Words` and `Crests`, or what replaces them | 2.7 KB (*measured here*), nothing for all rock or air | last |
| its objects, in lists by part of the chunk | 0.1 to 1 KB with trees | with the metadata |
| **heat**: when it was last marked, and as what | 16 bytes | with the record |
| mesh | 100 to 300 KB, on the graphics card | when cold |
| samples | as in `chunk-storage.md` | level 0 only; coarser ones are always made again |

Metadata gets a cap of its own, 64 MB: some 20,000 chunks with surface, against about 0.7 MB in use now (*measured here*).

**The culling reads it without locks.** Metadata is never changed in place: a new version is a new block behind a shared pointer
(`Arc`). Each pass is handed a short list of what is new or gone, and keeps its own table of pointers. It copies no
metadata, and a block it reads can't vanish under it. The fan already works this way inside, so its inner loop stays as it is.
The pass should stay near its 0.5 ms (*measured here*); handing over lists adds under 0.05 ms. What `-- replay` shows decides.

## The marks

The culling says **only two things** of a chunk, and nothing about how it found out:

- **In sight:** draw it.
- **Soon:** may be in sight in a moment, from near the eye or along its way.

A chunk with no metadata can be marked too: that *is* asking for it. A mark may name parts of the chunk (64 bits, one for each
block of `Words`), for objects held by part. Everything else the store works out from the time since the last mark:

| Heat | Mesh | Samples | If something is missing |
|---|---|---|---|
| **In sight** | drawn | packed, or open if pinned | built first; a stand-in is shown |
| **Soon** | kept, not drawn | the same | built next, before it is needed |
| **Seen lately**: 3 s, longer while there is room | kept, not drawn | the same | not built |
| **Known** | gone | packed while there is room; then changed ones on disk, others gone | not built |
| **Never reached** | none | none | not generated, not saved; no record (decided for underground, 2026-12-25) |

- **Underground never reached** is only made if the player changed it, can dig or walk into it soon, or a simulation runs into it:
  [chunk-storage](chunk-storage.md), "Underground nobody reached". A chunk made for a pin alone gets metadata, but no mesh and no mark.
- **A pin counts apart.** A simulation keeps samples open and says nothing about the mesh; sight keeps the mesh and says
  nothing about samples. An unseen simulated chunk is *known* and open.
- **A finer chunk inherits its parent's mark** until it is built and has been looked at. Today the finer parts of a hill in plain view rank last
  in the queue, behind chunks at your back, since no line can reach them while the parent is drawn.

## Cooling, one step at a time

Drawn → mesh kept, not drawn → metadata only → nothing (and only if unchanged).

- **Up at once, down slowly.** One mark makes a chunk hot. Each step down needs its own time without a mark: 1 s, then 3 s, then
  only when the metadata's cap is reached. When memory is short the waits get shorter, but no step is skipped.
- **Against flickering:** the way back up costs nothing while the mesh is kept, so a chunk between two marks only switches between
  shown and hidden. One that is marked again within 5 s of cooling waits twice as long the next time, at most 12 s.
- **Order when a cap is reached:** the longest unmarked first. A mesh that is the only cover of a place in sight never goes.

## What the store tells the culling

| Message | The culling |
|---|---|
| built, or changed: version and metadata | looks through it from the next pass |
| dug, its mesh being made again | uses the old metadata until the new is there, as now |
| dug, and nothing built there | treats it as not known: it stops the search and is asked for. Old metadata would let sight through, and it would never be built |
| gone (only at the metadata's cap; the disk has it still) | forgets it |
| **the cover**: for each place, the chunk wanted there if it is known, else the nearest level that is | looks through that one |

**A place in sight has something to draw as long as a mesh of it, or of its parent, is kept.** A drawn parent goes only when
all its finer chunks *in sight* have a mesh; until then none of them shows, as now. One that was hidden when it split
keeps its mesh as "seen lately", and is shown again if the place comes into sight before the finer ones are there. So the hole
found in [lod-loading](../research/lod-loading.md) becomes a blurry hill. `swap` can't show a parent again today: it has to learn it.

What this can't promise: ground never built, or whose meshes have all cooled away, waits for a build. *Soon* asks for it earlier.
A coarse mesh kept everywhere would close that gap too, but it pokes through finer ground beside it. It comes last, if late
chunks remain.

## On disk: only what can't be made again, and metadata

**Decided** (the user, 2026-12-25; it replaces "save everything" and "both on disk" of the same day):

| | On disk | In memory |
|---|---|---|
| **changed chunks**, by the player or a simulation | **yes**, whole, packed: [chunk-storage](chunk-storage.md) | yes |
| **metadata** of visited land | **yes** | yes |
| untouched samples | no | packed, within the memory limit |
| meshes | no, of no chunk | on the graphics card, within their own cap |

One exception, agreed and built (2026-12-26): finished meshes of *far* chunks, level 4 and coarser, from 1 km on
([saves](../memory/saves.md), [why](../decisions/2026-12-26-far-chunks.md)).

So turning round is quick, and a new start makes the land again. It rests on a fast generator.

**Growth:** 2.7 KB a chunk (*measured here*), one chunk with surface a column. An hour over *new* land is some 40 MB at 20 units a second, 80 MB at
40 and 190 MB at 100, within a factor of two. Changed chunks come on top, 15 to 45 KB each. Land flown over again adds nothing.

**What the metadata gives after a new start.** Sight goes straight through land it knows, so all that is in sight is asked for at once, not layer
after layer, and what is hidden isn't built just to learn that. What is in sight still has to be built. How much it saves is not
known. *Cheapest test:* in one run, start at a place, keep the metadata, drop all else, start there again; compare builds and the time
until all in sight is drawn.

**Rules for the metadata**

- **It must fit the land.** Its key is the seed and a hash, made when the game is compiled, of the source that decides it (`atlas-voxel`, `atlas-world` less
  saves and store, `Words`) and the compiler's version. Other code changes keep it; with another key it is never read. A digest of a few test
  chunks alone would miss a change in, say, deserts. It is the second guard: at the start some hundred samples are
  compared, which also catches another processor's rounding.
- **Only of unchanged chunks,** at every level. Where an edit reaches, it is made again.
- **Safe to delete at any time.** Every entry has a checksum, and a missing or broken one is made again. Files hold 8 x 8 columns of a level
  and only grow. They lie in `cache/` beside `saves/`, ignored by git.
- **Written in the background,** least urgent. It stops, with a line in the log, when less than 5 GB of the disk is free. A save never waits for it.

**Fallback, not planned:** a disk cache with a limit for meshes and samples of land visited often. I would bring it back if a finest-level
build still takes **over 20 ms** once `experiment/chunk-speed` is done. Some 250 chunks with surface are in use at a time, so with 4 threads all in sight
is then made again in about 1.3 s (*estimated*); today, at 64 ms, in 4 s; at 10 ms, in 0.6 s. How to pack them:
[chunk-compression](../research/chunk-compression.md).

## Which way of seeing suits this

**Seeing from a small box round the eye suits it best.** It answers what this model asks: in sight from here, and from
anywhere the eye can be in the next half second. The answer holds for that long, so late answers and repeated marks matter less.
That could remove most of today's waiting times and extra lines. **But it is not proven here:** by thick rock alone, a box of ±4
units hid nothing at the one eye tried (*measured here*). The brief has a cheap test: join what 27 eyes in a box see.

So: **keep the fan now**. Its lines from the eye give *in sight*, those from round it and ahead give *soon*. A
later way sets the same two marks and nothing else changes. One that visits parts instead of sampling them fits the
64 bits, and can carry the objects.

## One crate or two

**Two, joined by a small interface.** The store, records and marks go in `atlas-world`, which `atlas-visibility` already uses. The
store takes the metadata as a type it knows nothing of, except its size. The game's crate joins the two. Reason: the culling has
been replaced several times, and storage must not break with it; each can be tested without the other. Both stay without Bevy.

## What it replaces

| Today | Then |
|---|---|
| `Sight::known`, `Culling::bounds`, `hidden`, `fresh`; `TerrainLod::touched`, `beyond`, `unlearned` | the record |
| `Answer`'s `draws`; `keeps` and `asked` | *in sight*; *soon* |
| `KEEP` 3 s, `BUILT_SECS` 1.5 s, `FRESH` 1 s | the cooling steps; a new mesh starts as hot as the mark it was built for |
| `out_of_sight`, with stand-ins that count as built; `risen`, and `urgent` for those | heat; missing is simply missing |
| `looked_through` | the cover |
| `Sight::rank` | in sight before the camera with *nothing* there; the same but blurry; in sight elsewhere; soon. Then distance |

It stays: `HOLD` and the fan's extra lines, as long as lines are samples; `CULLED_LAYER`; the eye in or beside rock; showing a
replaced chunk 3 frames longer; the chunk the eye is in, always kept; sky and rock known without a build. `swap` stays, but must count a missing chunk as missing only where it is marked, or a parent
would wait for ever for finer chunks nobody sees.

## Building it

1. **The first small step: remember, and inherit.** A record with version, metadata and heat only. Metadata stays when a chunk
   leaves the selection, and finer chunks inherit their parent's mark. No new cooling, meshes or samples yet.
   An edit or a load raises the version of the chunks it touches **at every level**, also those not there now: today only
   those there are told. Metadata of an older version is dropped. The fan drops when it last met a chunk as that one leaves, or
   each pass has more to go through.
   - *Measure:* `chunk_speed -- flight`, then `-- late`, on `experiment/chunk-speed`: how much of the picture lacked a chunk, or
     showed another level, and for how long. Same flight before and after, three runs each; then one there and back, which
     has to be added. Of its steps, take "found by a line" and "waiting to be built" together: a finer chunk no line asked for
     counts as not found until its build starts. `-- replay` for the pass.
   - *In the game:* a hill in view sharpens sooner while flying; turning back, less pops in. Holes over ground never
     seen stay as they are.
   - *Good if* the time a blurry level shows falls, and holes, builds and missed chunks don't rise.
   - *Could break:* old metadata used after digging far from the finer or coarser chunk (the test: dig, go away, come back
     from afar); chunks behind you sharpen later.
2. The marks as the only answer of the culling; `keeps`, `asked`, `touched` and `beyond` go. The 21 scenes must not get worse.
3. Cooling with kept meshes, over the cache planned on `experiment/chunk-speed`; the parent that is shown again.
4. Samples, pins and disk, from `chunk-storage.md` (its parts 1 to 3 can be built beside this).
5. The metadata on disk. It needs part 1 only; its test comes first.
6. Objects by part, and another way of seeing, each when its own test says so.

Riskiest is 3: hidden meshes cost the graphics card's memory. Proof first: add each mesh's bytes to
the chunk log, and count how many builds a kept mesh would have saved, for caps of 50, 100 and 200 MB.
