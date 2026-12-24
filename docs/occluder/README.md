# Occluders and the cave walk

> Of the culling before 2026-12-22, whose code is gone (git `26a2dfc`). How it is
> now: `docs/culling.md`.

Design notes on deciding what can't be seen, from 2026-12-16 on. They follow
on from the culling notes elsewhere in `docs/`, which stay where they are
(`CLAUDE.md` and the code point at them).

## Here, in order

| doc | what | status |
|---|---|---|
| `octant-walk.md` | 8 octants per node, full faces as walls, a walk that only moves away from the eye, and face shadows in a 6×32² cube | built, measured: full faces hide nothing, not wired in |
| `occluder-policies.md` | research: occluder and connectivity policies from papers and voxel engines, ranked by cost | research, with corrections at the top |
| `octant-connectivity.md` | which faces a straight line can join through an octant; empty samples join only through faces (the table's rule); **spaces by samples** | built, measured: octant links no-go, spaces by samples a large gain, not wired in |
| `packed-spaces.md` | the walk's spaces as 16 or 32 bytes (coarse face tiles), on flat arrays that stay in cache | built, measured: tiles lose most of samples' gain; the graph (exact links worked out once) gives today's answer 160–225× faster, wired into the game |
| `sight-walk.md` | the graph walk carries a cone of directions per space, narrowed at each link's portal (where two spaces meet on a face): the horizon's job and caves round corners, in the walk | built, measured, **wired into the game in place of the horizon** (2026-12-17): on the ground the camera draws 2175 k → 1024 k, fewer caves built; a short shaft inside one node draws more than the horizon did (174 k → 577 k) |

## Elsewhere in `docs/`

- `docs/culling.md`: the cave walk and the sight walk as built in the game,
  and their measurements.
- `docs/visibility.md`: the visibility crate, masks once, unseen caves never
  built.
- `docs/cave-mouths.md`: caves seen through their mouths (proposal).
- `docs/design/cave-lod.md`: cold stand-ins.
- `docs/research/cave-occlusion.md`: the earlier research on cave occlusion.
- `docs/design/transvoxel-face-ambiguity.md`: the triangle table's ambiguity rule,
  which spaces by samples rest on.
