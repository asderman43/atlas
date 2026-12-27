"""Build 12 bushes, 12 jungle trees and 12 acacias: pictures, glb files, contact sheets.

    blender --background --factory-startup --python tools/foliage_maker/make_bja.py -- [kind ...]

Output in data/foliage/. A glb's layer (TEXCOORD_1.x) 0, 1, 2 means the three pictures
listed for that variant in <kind>-layers.json.
"""

import json
import sys
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.dont_write_bytecode = True

import acacia
import bja_textures
import bush
import jungle
import make_bja_io as io
import scene
import textures as tx

OUT = HERE.parent.parent / "data" / "foliage"
# Cell size in pixels, looked-at height, width in units, label size.
FRAMES = {"bush": ((640, 500), 0.85, 4.8, 0.17),
          "jungle": ((720, 870), 6.3, 13.0, 0.45),
          "acacia": ((800, 700), 3.6, 11.6, 0.4)}


def sheet(kind, meshes, paths):
    size, look, width, text = FRAMES[kind.KIND]
    rows = []
    for habit in kind.HABITS:
        row = []
        for seed in range(4):
            mesh = meshes[habit, seed]
            scene.reset()
            scene.ground()
            scene.tree("t", mesh, paths(mesh), kind.TINTS[habit][seed])
            front, low = (-2.6, 0.07) if kind.KIND == "bush" else (-4.6, text * 1.1)
            scene.label(f"{mesh.title}  -  {len(mesh.tris)} tris", (0, front, low), text)
            path = OUT / "cells" / f"{kind.KIND}_{habit}_{seed}.png"
            scene.render(path, size, (0, 0, look), width, pitch=5)
            row.append(scene.read_png(path))
        rows.append(np.concatenate(row, axis=1))
    out = np.concatenate(rows, axis=0)
    h = size[1]
    out[h - 2:h + 2] = out[2 * h - 2:2 * h + 2] = (40, 52, 70, 255)
    scene.reset()
    scene.save_png(OUT / f"{kind.KIND}-sheet.png", out)


def main():
    args = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    kinds = [k for k in (bush, jungle, acacia) if not args or k.KIND in args]
    for sub in ("glb", "textures", "cells"):
        (OUT / sub).mkdir(parents=True, exist_ok=True)
    scene.reset()
    spans = {}
    for name, draw in bja_textures.PICTURES.items():
        img = draw()
        scene.save_png(OUT / "textures" / f"{name}.png", img)
        if not name.endswith("bark"):
            spans[name] = tx.trim(img, (0.0, 0.3, 0.68, 1.0))

    def paths(mesh):
        return [OUT / "textures" / f"{p}.png" for p in mesh.pictures]

    for kind in kinds:
        meshes = {(h, s): kind.build(h, s, spans) for h in kind.HABITS for s in range(4)}
        layers = {}
        for (habit, seed), mesh in meshes.items():
            name = f"{kind.KIND}_{habit}_{seed}"
            assert io.digest(mesh) == io.digest(kind.build(habit, seed, spans)), "seed drifted"
            scene.reset()
            path = OUT / "glb" / f"{name}.glb"
            scene.export_glb(scene.tree(name, mesh, paths(mesh), (1, 1, 1)), path)
            layers[name] = mesh.pictures
            tris, top = io.inspect(path)
            wide = [max(p[i] for p in mesh.co) - min(p[i] for p in mesh.co) for i in (0, 1)]
            print(f"PLANT {name}: tris {tris} (wood {mesh.wood_tris}, cards {len(mesh.cards)}), "
                  f"height {top:.2f}, wide {wide[0]:.1f} x {wide[1]:.1f}, mesh {io.digest(mesh)}")
        (OUT / f"{kind.KIND}-layers.json").write_text(json.dumps(layers, indent=1))
        sheet(kind, meshes, paths)


main()
