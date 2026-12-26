"""Build the 12 conifers: textures, glb files, a contact sheet and a close-up.

    blender --background --factory-startup --python tools/foliage_maker/make.py -- [--no-renders]

Everything goes to data/foliage/ (ignored by git).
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

import conifer
import scene
import textures as tx

OUT = HERE.parent.parent / "data" / "foliage"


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
    scene.reset()
    pictures = tx.pictures()
    paths = [OUT / "textures" / f"{name}.png" for name in tx.NAMES]
    for path, img in zip(paths, pictures):
        scene.save_png(path, img)
    spans = [tx.trim(img, (0.0, 0.3, 0.68, 1.0)) for img in pictures[:2]]

    meshes = {(h, s): conifer.build(h, s, spans) for h in conifer.HABITS for s in range(4)}
    for (habit, seed), mesh in meshes.items():
        assert digest(mesh) == digest(conifer.build(habit, seed, spans)), "same seed, other mesh"
        scene.reset()
        obj = scene.tree(f"conifer_{habit}_{seed}", mesh, paths, (1, 1, 1))
        path = OUT / "glb" / f"conifer_{habit}_{seed}.glb"
        scene.export_glb(obj, path)
        tris, prims, attributes, top = inspect(path)
        wide = max((p.x ** 2 + p.y ** 2) ** 0.5 for p in mesh.co) * 2
        print(f"TREE {habit} {seed}: tris {tris} (wood {mesh.wood_tris}, cards {len(mesh.cards)}), "
              f"height {top:.2f}, widest {wide:.1f}, prims {prims}, {' '.join(attributes)}, "
              f"mesh {digest(mesh)}")
    colours = [len(np.unique(i[i[..., 3] > 0][:, :3], axis=0)) for i in pictures]
    print("TEXTURE colours", colours)
    if "--no-renders" not in args:
        sheet(meshes, paths)
        close(meshes, paths)


def sheet(meshes, paths):
    """One picture a tree, rows are habits, columns seeds."""
    w, h = 640, 900
    rows = []
    for habit in conifer.HABITS:
        row = []
        for seed in range(4):
            mesh = meshes[habit, seed]
            scene.reset()
            scene.ground()
            scene.tree("t", mesh, paths, scene.TINTS[habit][seed])
            scene.label(f"{conifer.TITLES[habit]}, seed {seed + 1}  -  {len(mesh.tris)} tris",
                        (0, -4.0, 0.55), 0.42)
            path = OUT / "cells" / f"{habit}_{seed}.png"
            scene.render(path, (w, h), (0, 0, 6.2), 10.4, pitch=5)
            row.append(scene.read_png(path))
        rows.append(np.concatenate(row, axis=1))
    out = np.concatenate(rows, axis=0)
    out[h - 2:h + 2] = out[2 * h - 2:2 * h + 2] = (40, 52, 70, 255)
    scene.reset()
    scene.save_png(OUT / "conifer-sheet.png", out)


def close(meshes, paths):
    """Three habits side by side, near."""
    scene.reset()
    scene.ground()
    for x, habit, seed in ((-7.0, "spruce", 2), (0.0, "pine", 1), (6.6, "spire", 0)):
        obj = scene.tree(habit, meshes[habit, seed], paths, scene.TINTS[habit][seed])
        obj.location = (x, 0, 0)
    scene.render(OUT / "conifer-close.png", (2000, 1400), (0, 0, 6.5), 22.0, pitch=7)


main()
