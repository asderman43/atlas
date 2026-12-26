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

The user, 2026-12-26. **Built, but for the disk:** far chunks are drawn without the culling, to 5 km
([why](../decisions/2026-12-26-far-chunks.md), [plan](far-chunks.md)).

**Left out: a copy of the far chunks on disk.** They don't come late without it. It would mainly give a
quicker start: the whole ring is some 0.4 to 0.5 s of one thread's work (estimated).

- A file a chunk in `data/cache/far/`: packed ground, outlines, trees.
- Its key: the seed and a hash of the source that decides the land and the mesh. Another key, a bad checksum
  or no file means it is made again. Dug or felled chunks are never kept there.
- It is an exception to "no meshes on disk", decided 2026-12-25 in [chunk-records](chunk-records.md).
