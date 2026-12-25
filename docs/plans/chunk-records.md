---
status: proposed
updated: 2026-12-25
---

# Plan: one record per chunk, shared by culling and storage

## Now

- Proposed, not agreed as a whole. Nothing is built. One point is decided: chunk data and meshes on disk, see "On disk".
  It goes with [chunk-storage](chunk-storage.md): that plan says how samples are
  kept, this one what is kept *about* a chunk, and how sight decides what stays.
- The user's wish (2026-12-25): the storage holds the metadata, and the culling marks chunks as hot, possible and so on,
  so that they don't fully disappear.
- Numbers are *estimated* unless marked. The culling's lessons and its brief are `2026-12-25-culling-lessons.md` and
  `culling-next-datatypes.md`, not merged yet (commit `82c1c6b`).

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

| Heat | Mesh | Samples, if changed | If something is missing |
|---|---|---|---|
| **In sight** | drawn | packed, or open if pinned | built first; a stand-in is shown |
| **Soon** | kept, not drawn | the same | built next, before it is needed |
| **Seen lately**: 3 s, longer while there is room | kept, not drawn | the same | not built |
| **Known** | gone | packed, then on disk | not built |
| **Never reached** | none | none | not built; no record |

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
| gone (only at the metadata's cap) | forgets it |
| **the cover**: for each place, the chunk wanted there if it is known, else the nearest level that is | looks through that one |

**A place in sight has something to draw as long as a mesh of it, or of its parent, is kept.** A drawn parent goes only when
all its finer chunks *in sight* have a mesh; until then none of them shows, as now. One that was hidden when it split
keeps its mesh as "seen lately", and is shown again if the place comes into sight before the finer ones are there. So the hole
found in [lod-loading](../research/lod-loading.md) becomes a blurry hill. `swap` can't show a parent again today: it has to learn it.

What this can't promise: ground never built, or whose meshes have all cooled away, waits for a build. *Soon* asks for it earlier.
A coarse mesh kept everywhere would close that gap too, but it pokes through finer ground beside it. It comes last, if late
chunks remain.

## On disk: a cache of what was only generated

**Decided** (the user, 2026-12-25): chunk data *and* meshes are kept packed on disk, of untouched land too, not only of changed
chunks. Changed chunks are in [chunk-storage](chunk-storage.md): they can't be made again. The others go in a cache apart from the save
slots. How they are packed: [chunk-compression](../research/chunk-compression.md). All *estimated*, for level 0, on a solid-state
disk, a region's chunks read together:

| | Bytes a chunk | Read and unpack | Make again | On disk |
|---|---|---|---|---|
| **metadata** | 2.7 KB (*measured here*) | 0.01 ms | samples 56 ms and 0.1 (*measured here*) | yes, built first: 64 MB holds 20,000 chunks |
| **mesh** and seams, packed | 30 to 50 KB, 60 to 100 before the vertex is smaller | 0.1 to 0.5 ms, and the upload | the whole build, 64 ms and more | **yes** (decided). The trees go along as a list, a few KB |
| **samples**, packed, level 0 | 15 to 45 KB | 0.2 to 0.4 ms | 56 ms (*measured here*) | **yes** (decided). Coarser levels have none to keep: only their mesh |

**How much fits.** A limit of 1.2 GB, *as an example, not decided*, holds some 12,000 to 25,000 level-0 chunks with surface: 48 to 98 KB each,
samples, mesh and metadata together. With today's larger vertex, 75 to 145 KB, it is 8,000 to 16,000. Coarser chunks take only a mesh, so
more of those fit. Chunks all rock or all air cost next to nothing.

**Note: when a faster generator beats the disk.** This may make part of the decision pointless. The user hears the measured numbers
then, and may change their mind. Every chunk is written, but few come back: say 1 in 5. Then a copy pays only if making it
again takes over 5 times what writing and reading cost.

- **Samples:** below about 5 ms for samples and trees, a copy costs more than it saves. For land only looked at they help least, since
  its mesh is on disk too: they are read when it is edited, simulated, or its mesh is out of date.
- **Mesh:** below 2 to 5 ms for the whole build. Making the ground's mesh alone takes 8 ms (*measured here*), so a faster
  generator doesn't rule it out.
- **Metadata:** pays at any speed likely here. Its use isn't the time saved, but knowing early.

**What metadata from an earlier session gives, and what not.** Sight goes straight through land it knows, so all that is in sight is
asked for at once, not layer after layer as each chunk is built. Chunks only built to learn that they are hidden need no build at all. But
what is in sight still has to be built, and with all 4 threads busy, asking sooner gains little. How much it is worth is not known. *Cheapest
test:* in one run, start at a place, keep the metadata, drop all else, start there again; compare builds and the time until all in sight is
drawn. If it isn't clearly better, the cache starts with samples and meshes.

**Rules**

- **Its name holds the seed, the format and the build of the game** (the program's size and date). Any new build starts an empty cache. A
  number raised by hand would be forgotten once, and then sight would trust land that is no longer so.
- **Only unchanged chunks,** at every level. One an edit reaches is passed over, by its version; its metadata is made again.
- **Safe to delete at any time,** also while playing. Every entry has a checksum; a missing or broken one is simply made again. No save
  needs it, so it is never forced to disk.
- **Written in the background,** as the least urgent job, a region at a time (32 x 32 columns of a level), beside the old file and then
  renamed over it. Read when a region comes near.
- **Limit:** one number in bytes for all of it (example: 1.2 GB); the regions longest unused go first. It lies in `cache/` beside `saves/`.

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
5. The cache on disk: metadata if its test shows a gain (it needs part 1 only), then samples and meshes, after 3 and the benchmark in
   `chunk-compression.md`.
6. Objects by part, and another way of seeing, each when its own test says so.

Riskiest is 3: hidden meshes cost the graphics card's memory. Proof first: add each mesh's bytes to
the chunk log, and count how many builds a kept mesh would have saved, for caps of 50, 100 and 200 MB.
