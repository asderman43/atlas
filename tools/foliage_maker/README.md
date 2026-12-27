# foliage_maker: the game's trees and bushes

## From the maker to the game

Run the makers (`make.py` conifers, `make_deciduous.py` birch and broadleaf, `make_bja.py` bush,
jungle and acacia, `make_extra.py` snag, cactus and mushroom) with Blender, then:

```
python tools/foliage_maker/pack.py
```

It writes `assets/foliage/models.bin` (the game's kinds, a full and a middle shape of each of the
12 variants) and the pictures they use to `assets/textures/foliage/`. Both are committed, so
building and playing need neither Blender nor `data/`. Jungle trees and giant mushrooms are not
packed: the game has no such kind yet.

The middle shape is made by `pack.py`, not by Blender. The sections below are as the makers were
written, on `experiment/blender-foliage`.

# The conifer

A seeded Blender script for the conifer of the graphics plan
(`docs/plans/graphics/art-plants.md`): 3 habits (full spruce, narrow spire, open pine) by
4 seeds. It is an experiment: no game code reads its output.

```
"C:\Users\toth\Tools\blender-5.3.1-windows-x64\blender.exe" --background --factory-startup \
    --python tools/foliage_maker/make.py -- [--no-renders]
```

Output, in `data/foliage/` (ignored by git):

- `glb/conifer_<habit>_<seed>.glb`
- `textures/conifer_bough.png`, `conifer_tuft.png` (hard alpha), `conifer_bark.png` (wraps)
- `conifer-sheet.png` (all 12; rows are habits), `conifer-close.png` (one of each habit)

| file | holds |
|---|---|
| `textures.py` | the three 128 px pictures, and where to trim a card |
| `mesh.py` | tapered tubes, 6-triangle bent cards, leaf normals, baked occlusion |
| `conifer.py` | habits, seed knobs, where boughs and clumps go |
| `scene.py` | the guide's light, glb export, renders |
| `make.py` | the run; prints triangles, size and a mesh hash per variant |

## What is in a glb

One primitive, no material. `TEXCOORD_0` is the picture's UV (bark repeats; v is up the
picture, so flip it when loading). `TEXCOORD_1` is (layer: 0 bough, 1 tuft, 2 bark; sway 0 to 1).
`COLOR_0` is occlusion. 1 unit is 0.5 m, Y is up.

Some kinds add layers past the bark's 2, one picture each, and the game must pick by the layer
number. In a broadleaf, 3 is bleached deadwood (`broadleaf_deadwood.png`, opaque, wraps). In snag,
cactus and mushroom the numbers are those of `extra_tex.py` (3 to 15); 12 to 15 are the blue-green
and olive cactus skins and the yellow and white blooms.

## Only in the renders

The sun and blue shade (the guide's multipliers), the ground, and a small tint per tree, which
the game would keep per instance. There is no middle level of detail yet.
