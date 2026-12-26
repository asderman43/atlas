"""Build the 12 birches and 12 broadleaves: textures, glb files, contact sheets, close-ups.

    blender --background --factory-startup --python tools/foliage_maker/make_deciduous.py -- \
        [birch] [broadleaf] [--no-renders]

Everything goes to data/foliage/ (ignored by git), framed as the conifer sheet is.
"""

import hashlib
import json
import struct
import sys
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.dont_write_bytecode = True

import birch
import broadleaf
import deciduous_textures as dtx
import scene
import textures as tx

OUT = HERE.parent.parent / "data" / "foliage"
KINDS = {"birch": birch, "broadleaf": broadleaf}
# A tree's own tint, which the game keeps per instance. The warm ones stand for autumn.
TINTS = {
    "birch": [[(0.8, 0.86, 1.1), (1.05, 0.95, 0.9), (0.45, 0.62, 1.4), (0.9, 0.92, 1.0)],
              [(0.55, 0.75, 1.5), (0.85, 0.9, 1.0), (1.2, 1.0, 0.8), (0.68, 0.82, 1.2)],
              [(0.92, 0.9, 1.0), (0.75, 0.88, 1.0), (0.42, 0.62, 1.45), (2.3, 0.95, 0.85)]],
    "broadleaf": [[(1.0, 1.0, 1.0), (1.5, 1.2, 0.8), (0.75, 0.9, 1.6), (1.15, 1.12, 1.0)],
                  [(1.2, 1.15, 0.9), (1.0, 1.0, 1.0), (6.5, 0.85, 0.6), (0.8, 1.0, 1.4)],
                  [(0.9, 0.95, 1.1), (2.4, 1.35, 0.7), (1.0, 1.0, 1.0), (3.8, 1.1, 0.7)]],
}
CLOSE = {"birch": (("twin", 2), ("single", 1), ("lean", 0)),
         "broadleaf": (("oak", 2), ("lopsided", 1), ("wide", 0))}


def inspect(path):
    """(triangles, primitives, attribute names, highest y) read back from a glb."""
    raw = path.read_bytes()
    length = struct.unpack_from("<I", raw, 12)[0]
    doc = json.loads(raw[20:20 + length])
    prims = [p for m in doc["meshes"] for p in m["primitives"]]
    tris = sum(doc["accessors"][p["indices"]]["count"] // 3 for p in prims)
    top = max(doc["accessors"][p["attributes"]["POSITION"]]["max"][1] for p in prims)
    return tris, len(prims), sorted(prims[0]["attributes"]), top


def digest(mesh):
    data = np.array([c for p in mesh.co for c in p] + mesh.ao, np.float32)
    return hashlib.sha1(data.tobytes()).hexdigest()[:12]


def main():
    args = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    for sub in ("glb", "textures", "cells"):
        (OUT / sub).mkdir(parents=True, exist_ok=True)
    for kind in [a for a in args if a in KINDS] or list(KINDS):
        build(kind, "--no-renders" not in args)


def build(kind, renders):
    module = KINDS[kind]
    scene.reset()
    names, draw = dtx.KINDS[kind]
    pictures = draw()
    paths = [OUT / "textures" / f"{name}.png" for name in names]
    for path, img in zip(paths, pictures):
        scene.save_png(path, img)
    spans = [tx.trim(img, (0.0, 0.3, 0.68, 1.0)) for img in pictures[:2]]

    meshes = {(h, s): module.build(h, s, spans) for h in module.HABITS for s in range(4)}
    for (habit, seed), mesh in meshes.items():
        assert digest(mesh) == digest(module.build(habit, seed, spans)), "same seed, other mesh"
        scene.reset()
        obj = scene.tree(f"{kind}_{habit}_{seed}", mesh, paths, (1, 1, 1))
        path = OUT / "glb" / f"{kind}_{habit}_{seed}.glb"
        scene.export_glb(obj, path)
        tris, prims, _, top = inspect(path)
        wide = max(p.x for p in mesh.co) - min(p.x for p in mesh.co)
        print(f"TREE {kind} {habit} {seed}: tris {tris} (wood {mesh.wood_tris}, cards {len(mesh.cards)}), "
              f"height {top:.2f}, wide {wide:.1f}, prims {prims}, mesh {digest(mesh)}")
    colours = [len(np.unique(i[i[..., 3] > 0][:, :3], axis=0)) for i in pictures]
    print("TEXTURE colours", colours)
    if renders:
        sheet(kind, module, meshes, paths)
        close(kind, meshes, paths)


def sheet(kind, module, meshes, paths):
    """One picture a tree, rows are habits, columns seeds."""
    w, h = 640, 900
    rows = []
    for row_at, habit in enumerate(module.HABITS):
        row = []
        for seed in range(4):
            mesh = meshes[habit, seed]
            scene.reset()
            scene.ground()
            scene.tree("t", mesh, paths, TINTS[kind][row_at][seed])
            scene.label(f"{module.TITLES[habit]}, seed {seed + 1}  -  {len(mesh.tris)} tris",
                        (0, -4.0, 0.55), 0.42)
            path = OUT / "cells" / f"{kind}_{habit}_{seed}.png"
            scene.render(path, (w, h), (0, 0, 6.2), 10.4, pitch=5)
            row.append(scene.read_png(path))
        rows.append(np.concatenate(row, axis=1))
    out = np.concatenate(rows, axis=0)
    out[h - 2:h + 2] = out[2 * h - 2:2 * h + 2] = (40, 52, 70, 255)
    scene.reset()
    scene.save_png(OUT / f"{kind}-sheet.png", out)


def close(kind, meshes, paths):
    """Three habits side by side, near."""
    module = KINDS[kind]
    scene.reset()
    scene.ground()
    step = 7.0 if kind == "birch" else 9.5
    for x, (habit, seed) in zip((-step, 0.0, step), CLOSE[kind]):
        obj = scene.tree(habit, meshes[habit, seed], paths, TINTS[kind][module.HABITS.index(habit)][seed])
        obj.location = (x, 0, 0)
    scene.render(OUT / f"{kind}-close.png", (2000, 1200), (0, 0, 5.0), step * 3.1, pitch=7)


main()
