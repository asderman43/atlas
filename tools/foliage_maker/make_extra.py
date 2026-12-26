"""Build 12 variants of snag, cactus and giant mushroom: textures, glb files, contact sheets.

    blender --background --factory-startup --python tools/foliage_maker/make_extra.py -- [kinds] [--no-renders]

Kinds are snag, cactus, mushroom (default all). Everything goes to data/foliage/.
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

import cactus
import extra_scene
import extra_tex
import mushroom
import scene
import snag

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


def sheet(kind, meshes, paths):
    w, h = 640, 900
    view = kind.VIEW
    rows = []
    for habit in kind.HABITS:
        row = []
        for seed in range(4):
            mesh = meshes[habit, seed]
            scene.reset()
            scene.ground()
            extra_scene.shape("t", mesh, paths)
            top = max(p.z for p in mesh.co)
            scene.label(f"{kind.TITLES[habit]}, seed {seed + 1}  -  {len(mesh.tris)} tris  -  {top:.1f} units",
                        (0, -view * 0.3, view * 0.035), view * 0.036)
            path = OUT / "cells" / f"{kind.NAME}_{habit}_{seed}.png"
            scene.render(path, (w, h), (0, 0, view * 0.6), view, pitch=5)
            row.append(scene.read_png(path))
        rows.append(np.concatenate(row, axis=1))
    out = np.concatenate(rows, axis=0)
    out[h - 2:h + 2] = out[2 * h - 2:2 * h + 2] = (40, 52, 70, 255)
    scene.reset()
    scene.save_png(OUT / f"{kind.NAME}-sheet.png", out)


def main():
    args = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    for sub in ("glb", "textures", "cells"):
        (OUT / sub).mkdir(parents=True, exist_ok=True)
    kinds = [k for k in (snag, cactus, mushroom) if k.NAME in args or not set(args) - {"--no-renders"}]
    scene.reset()
    paths = {}
    for layer, (name, img) in extra_tex.pictures().items():
        paths[layer] = OUT / "textures" / f"{name}.png"
        scene.save_png(paths[layer], img)
    for kind in kinds:
        meshes = {(h, s): kind.build(h, s) for h in kind.HABITS for s in range(4)}
        for (habit, seed), mesh in meshes.items():
            assert digest(mesh) == digest(kind.build(habit, seed)), "same seed, other mesh"
            scene.reset()
            obj = extra_scene.shape(f"{kind.NAME}_{habit}_{seed}", mesh, paths)
            path = OUT / "glb" / f"{kind.NAME}_{habit}_{seed}.glb"
            scene.export_glb(obj, path)
            tris, prims, attributes, top = inspect(path)
            wide = max((p.x ** 2 + p.y ** 2) ** 0.5 for p in mesh.co) * 2
            over = "  OVER BUDGET" if tris > kind.BUDGET else ""
            print(f"SHAPE {kind.NAME} {habit} {seed}: tris {tris}{over}, height {top:.2f}, "
                  f"widest {wide:.1f}, prims {prims}, {' '.join(attributes)}, mesh {digest(mesh)}")
        if "--no-renders" not in args:
            sheet(kind, meshes, paths)


main()
