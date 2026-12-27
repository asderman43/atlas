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

The user, 2026-12-26. **Built:** far chunks are drawn without the culling, to 5 km, and kept on disk
([why](../decisions/2026-12-26-far-chunks.md), [plan](far-chunks.md), [how](../memory/saves.md)).
