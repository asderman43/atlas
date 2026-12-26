---
status: proposed
updated: 2026-12-26
---

# Ideas to come back to

**Not agreed, not built.** What the user thought of and wants kept. Each needs a plan of its own
before anyone builds it.

## a. Blending two textures by a mask

A black-and-white picture, the mask, says which of two textures shows where. Their heights still
shape the border, as they do now where two materials meet.

- **Patterns:** blobs; veins; cracks, with moss or dirt in them; drips down steep walls; splatter.
- **In `materials.yaml`** a line such as `stone: marble + stone, mask: veins, size: 200` (how to write
  it is open). The texture maker (`tools/texture_maker`) could make the masks.
- **First try:** marble and the cracked stone, by blobs and a few veins.
- **Cost, estimated, not measured:** 0.1 to 0.2 ms a frame, under 1 MB.
- It doesn't cure the hard cuts left at sharp creases
  ([texture-projection-edges](../research/texture-projection-edges.md)).

## b. Far chunks on disk

**Has a plan now:** [far-chunks](far-chunks.md), with measured numbers.

The user, 2026-12-26. Build chunks as now until about 1 km. Beyond that use coarse chunks saved on
disk, written once and made again only when something in them changed, to see to 3 km and farther. Past
1 km there is no exact culling: draw every one in front of the camera that has open ground.

**Which level.** What `select` gives today, about 21 pixels a step (1080p, 45 degrees):

| from | to | level | a step |
|---|---|---|---|
| 1 km | 2 km | 4 | 16 units |
| 2 km | 4 km | 5 | 32 |
| 4 km | 8 km | 6 | 64 |

Level 5 from 1 km on would be 42 pixels a step there: twice as coarse as anything now.

**How many** (worked out, not measured), in columns of chunks: 93 up to 1 km, 141 to 3.4 km, 165 to
7 km, 187 to 14 km. So each doubling of the distance adds some 25.

- Today's fog ends at 3200 units and `VIEW` is 3400: both have to grow to see farther.
- **Saved:** the finished meshes and their culling metadata, thrown away when the generator changes, by
  the same key as the metadata in [chunk-records](chunk-records.md) ("On disk"). Size, a guess: 5 to 10 MB
  per 100 km².
- **What it gives:** mainly distance, and a quick start. Most of the work is in the near chunks, so
  flying gets little faster by it.
- It is an exception to "no meshes on disk", decided 2026-12-25 in [chunk-records](chunk-records.md).
