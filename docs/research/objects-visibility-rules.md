---
status: current
updated: 2026-12-25
---

# Which objects to draw, when visibility is known per cell

For [the object visibility plan](../plans/object-visibility.md). Atlas numbers are *measured here*, from
[object-visibility](object-visibility.md); its prototype was run again to check them, and gave the same counts.
The Quake and Source rows were checked in their source.

## Answer

**The common way is the one we propose**: an object is listed in every cell its box touches, is drawn if any of
them is visible, and is drawn once. "Visible" is said of the *space* of a cell, not of the ground in it: a cell
a line can cross counts, even if nothing of its surfaces is seen. So an object that shows over a hill needs no
rule of its own: the point you see lies in a cell your line went through.

This says the rule is right, not that it is cheap. In a BSP a leaf is all open space, and rock has none; an atlas
chunk is a cube of at least 60 units with both in it, so far more hangs on each. And their PVS is worked out
beforehand to leave nothing out, where atlas's lines are samples and can miss.

## What others do

| who | listed in | large objects | source |
|---|---|---|---|
| Quake | every non-solid BSP leaf its box touches | the server's list holds 16; further leafs are left out. The client's come from one pool, and stop when it is empty | [world.c](https://raw.githubusercontent.com/id-Software/Quake/master/WinQuake/world.c) |
| Source, server | the clusters it touches; sent if any is in the PVS | too many clusters: tests the BSP subtree over them instead | [ServerNetworkProperty.cpp](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/server/ServerNetworkProperty.cpp) |
| Source, drawing | every leaf its box touches; a frame stamp draws it once. Detail props are instead held by one leaf each | no special case | [clientleafsystem.cpp](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/client/clientleafsystem.cpp) |
| Godot 3 portals | a central room, and every room it sprawls into; culled only if none is visible | made for them; a margin stops slight overlaps counting | [docs](https://docs.godotengine.org/en/3.6/tutorials/3d/portals/using_objects_in_rooms_and_portals.html) |
| Sodium (Minecraft) | no lists: asks whether the entity's box meets a visible chunk section | very large ones are only frustum tested | [SodiumWorldRenderer.java](https://raw.githubusercontent.com/CaffeineMC/sodium/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/SodiumWorldRenderer.java) |
| Loose octree | one node, picked by size and centre; node bounds are doubled | go to a higher level | [Ulrich](https://tulrich.com/geekstuff/partitioning.html) |
| Umbra | cells to walk, then each object's screen bounds against a depth buffer made on the way | not said | [Umbra's article](https://gamedeveloper.com/programming/sponsored-feature-next-generation-occlusion-culling) |
| Occlusion horizon | no cells for the test: each object against the horizon, front to back | - | [Downs et al. 2001, abstract](https://www.lu.se/lup/publication/9aba386f-632d-42a4-9f3f-fdfa28e54dee) |

- Quake draws an entity from any leaf it was listed in that passes the PVS
  ([r_efrag.c](https://raw.githubusercontent.com/id-Software/Quake/master/WinQuake/r_efrag.c),
  [r_bsp.c](https://raw.githubusercontent.com/id-Software/Quake/master/WinQuake/r_bsp.c)).
- Its PVS is a flood through the portals between leafs, narrowed by what can be seen through them: a leaf is marked
  when the flood reaches it, whatever its surfaces do ([FLOW.C](https://raw.githubusercontent.com/id-Software/Quake-Tools/master/qutils/VIS/FLOW.C)).
- Two ways tighten the result: per-cell lists (cheap, loose) and a test of each object's own bounds (Umbra,
  horizon).

## For our proposal

**Keep the lists under every chunk the triangles touch. Sure.** It is the usual rule, tighter than the usual
box, and drew 17 too many of 46,749 (*measured here*). Keep no cap on the list; if one ever comes, over it
means "drawn", not dropped.

**Keep one-owner out. Sure.** A loose octree answers a different need (cheap moving objects). Our nearest try,
all neighbours, drew 29,889 too many (*measured here*). Grass could keep one owner, as Source's detail props
do.

**Make it one rule. Sure that it finds more, unsure it is worth it.** One rule:
"drawn if it touches a chunk a line got into". Today's "shown" leaves out a chunk with ground whose air lines
cross and whose ground none meets; a PVS like Quake's would count it.

- With it: 23 objects in sight were no longer missed (13 trees, 10 buildings, the largest 4,639 pixels of a
  1024 picture side) (*measured here*).
- The price: 22,782 objects and 416,170 triangles too many, against 17 and 310 (*measured here*), about 38%
  over what the first rule asks for. All neighbours cost 55%.
- **That 38% hides the price on the ground.** The scene from high up has 59% of the triangles and nothing to add:

  | scene | strict rule, triangles | with chunks passed through | all neighbours |
  |---|---|---|---|
  | hills | 70,214 | 230,076 (3.3 times) | 229,222 |
  | hillside | 102,160 | 255,704 (2.5 times) | 255,716 |
  | mountain | 247,014 | 331,356 (1.3 times) | 501,868 |
  | high up | 640,746 | 640,746 | 640,746 |
  | in a cave | 1,037 | 1,037 | 7,501 |

  On hills and the hillside it draws all but 3 of the objects there are, as many as drawing all neighbours. Without
  the scene from high up it is 93% more (*measured here*).
- It was measured with 30,000 lines of the test's own. The fan does not write down the chunks a line crosses:
  it must, in both `Fan::line` and `fan/eight.rs` ([culling](../memory/culling.md)). Cost not measured. This
  is not testing lines against trees.
- Unknown chunks beside these must be asked for what reaches out too, so more are asked. Not measured.
- The fan samples: a line can miss the corner where an object shows. No rule over it is proof.

**Drop "over 18 tall". Sure.** It still misses the 13 trees (*measured here*), and no engine read here picks
objects by their height alone.

**If the price is too high (an idea, not tried):** keep per crossed chunk the lowest height a line had in it,
and draw from such a chunk only what reaches that height. It is a coarse form of the horizon test. With few
lines it may miss what the plain rule finds. A test of each object's bounds on the GPU is the other way; that
belongs to the batching research.

## Not found, or second-hand

- That Umbra's source is not public: search results only. Nothing on how it treats large objects.
- Sodium's box-against-sections code itself: only the call and its comments were read.
- The size of Source's list.
- Any measured comparison of many cells against one owner in a shipped engine.
- Pages were read as excerpts, through a fetch tool that shortens them; the Quake and Source files were read again whole
  where they are cited. The other rows were not checked a second time.
