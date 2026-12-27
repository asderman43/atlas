"""Packs the maker's glb files into what the game loads: full and middle shapes of every tree
and bush in one file, and the pictures they use.

    python tools/foliage_maker/pack.py [maker output, default data/foliage]

Writes `assets/foliage/models.bin` (read by `src/render/foliage/models/library.rs`) and copies
the pictures to `assets/textures/foliage/`. Needs no Blender and no packages.

The middle shape is made here from the full one: every third leaf card, 1.7 times as large and
of four triangles; the wood with half the sides and rows, twigs left out.
"""

import json
import math
import shutil
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent

# The game's kinds, in the order of `impostors.rs` `KINDS`: name in the maker, habits.
KINDS = [
    ("broadleaf", ("oak", "wide", "lopsided")),
    ("conifer", ("spruce", "spire", "pine")),
    ("birch", ("single", "twin", "lean")),
    ("snag", ("forked", "stump", "spike")),
    ("bush", ("round", "wide", "upright")),
    ("cactus", ("single", "candelabra", "cluster")),
    ("acacia", ("disc", "offset", "split")),
]
SEEDS = 4

# The pictures of `extra_tex.py`, by the layer numbers in snag and cactus files.
EXTRA = {
    3: "snag_wood", 4: "snag_end", 5: "cactus_skin", 6: "cactus_bloom", 12: "cactus_skin_blue",
    13: "cactus_skin_olive", 14: "cactus_bloom_yellow", 15: "cactus_bloom_white",
}

# A vertex's flags: it takes the tree's tint and dryness; and its autumn.
LEAF, TURNS = 1, 2


def pictures_of(kind, name, source):
    """The pictures a model's layer numbers mean."""
    if kind == "conifer":
        return {0: "conifer_bough", 1: "conifer_tuft", 2: "conifer_bark"}
    if kind == "birch":
        return {0: "birch_spray", 1: "birch_tuft", 2: "birch_bark"}
    if kind == "broadleaf":
        return {0: "broadleaf_cluster", 1: "broadleaf_edge", 2: "broadleaf_bark", 3: "broadleaf_deadwood"}
    if kind in ("bush", "acacia"):
        layers = json.loads((source / f"{kind}-layers.json").read_text())
        return dict(enumerate(layers[name]))
    return EXTRA


def flags_of(picture):
    if picture.startswith("cactus_skin"):
        return LEAF
    if any(picture.endswith(end) for end in ("bough", "tuft")) and picture.startswith("conifer"):
        return LEAF
    if picture in ("birch_spray", "birch_tuft", "broadleaf_cluster", "broadleaf_edge",
                   "bush_round", "bush_spiky", "bush_berry", "acacia_spray"):
        return LEAF | TURNS
    return 0


def cut_out(picture):
    return flags_of(picture) & TURNS != 0 or picture in ("conifer_bough", "conifer_tuft")


def read_glb(path):
    """The one primitive: a list per attribute, and the indices."""
    raw = path.read_bytes()
    length = struct.unpack_from("<I", raw, 12)[0]
    doc = json.loads(raw[20:20 + length])
    data = raw[20 + length + 8:]
    primitive = doc["meshes"][0]["primitives"][0]

    def read(number):
        a = doc["accessors"][number]
        view = doc["bufferViews"][a["bufferView"]]
        count = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}[a["type"]]
        code = {5121: "B", 5123: "H", 5125: "I", 5126: "f"}[a["componentType"]]
        fmt = f"<{count}{code}"
        step = view.get("byteStride", struct.calcsize(fmt))
        start = view.get("byteOffset", 0) + a.get("byteOffset", 0)
        rows = [struct.unpack_from(fmt, data, start + i * step) for i in range(a["count"])]
        if a.get("normalized"):
            top = {"B": 255, "H": 65535}[code]
            rows = [tuple(v / top for v in row) for row in rows]
        return rows

    at = primitive["attributes"]
    mesh = {key: read(at[name]) for key, name in (
        ("pos", "POSITION"), ("normal", "NORMAL"), ("uv", "TEXCOORD_0"), ("layer", "TEXCOORD_1"), ("ao", "COLOR_0"))}
    return mesh, [row[0] for row in read(primitive["indices"])]


def components(count, indices):
    """The triangles of each connected piece, pieces in the order of their first vertex."""
    root = list(range(count))

    def find(i):
        while root[i] != i:
            root[i] = root[root[i]]
            i = root[i]
        return i

    for t in range(0, len(indices), 3):
        a, b, c = (find(i) for i in indices[t:t + 3])
        root[b] = a
        root[find(c)] = a
    pieces = {}
    for t in range(0, len(indices), 3):
        pieces.setdefault(find(indices[t]), []).append(tuple(indices[t:t + 3]))
    return sorted(pieces.values(), key=lambda tris: min(min(t) for t in tris))


def vertices(tris):
    return sorted({i for t in tris for i in t})


def grid_width(tris):
    """The vertices a row of a tube has, if `tris` is one as `mesh.py` `tube` lays it."""
    of = vertices(tris)
    first = of[0]
    if of != list(range(first, first + len(of))) or len(tris) < 2:
        return None
    a, b, c = tris[0]
    width = c - b
    if a != first or b != first + 1 or width < 3 or len(of) % width:
        return None
    return width


def thin_tube(mesh, tris, width):
    """The tube with half its sides and rows, or nothing if it is a twig."""
    first = min(vertices(tris))
    rows = len(vertices(tris)) // width
    sides = width - 1

    def radius(row):
        ring = [mesh["pos"][first + row * width + s] for s in range(sides)]
        mid = [sum(p[k] for p in ring) / sides for k in range(3)]
        return sum(math.dist(p, mid) for p in ring) / sides

    if max(radius(r) for r in range(rows)) < 0.09:
        return []
    few = max(3, round(sides / 2))
    cols = [round(i * sides / few) for i in range(few + 1)]
    keep = sorted({*range(0, rows, 2), rows - 1})
    out = []
    for lo, hi in zip(keep, keep[1:]):
        for s, t in zip(cols, cols[1:]):
            a, b = first + lo * width + s, first + lo * width + t
            c, d = first + hi * width + s, first + hi * width + t
            out += [(a, b, d), (a, d, c)]
    return out


def middle(mesh, indices, names, kind):
    """The full shape made simpler, as new vertex lists and indices."""
    mesh = {key: list(rows) for key, rows in mesh.items()}
    every, grow = (2, 1.35) if kind == "bush" else (3, 1.7)
    heavy = len(indices) // 3 > 400
    out, cards = [], {}
    for tris in components(len(mesh["pos"]), indices):
        of = vertices(tris)
        picture = names[int(mesh["layer"][of[0]][0] + 0.5)]
        if cut_out(picture) and len(of) == 8 and len(tris) == 6:
            number = cards.get(picture, 0)
            cards[picture] = number + 1
            if number % every:
                continue
            centre = [sum(mesh["pos"][i][k] for i in of) / 8 for k in range(3)]
            for i in of:
                p = [centre[k] + (mesh["pos"][i][k] - centre[k]) * grow for k in range(3)]
                if kind == "bush":
                    p[1] = max(p[1], 0.02)
                mesh["pos"][i] = tuple(p)
            # Rows 0, 2 and 3 of the four: four triangles.
            a = of
            for lo, hi in ((0, 4), (4, 6)):
                out += [(a[lo], a[lo + 1], a[hi + 1]), (a[lo], a[hi + 1], a[hi])]
            continue
        width = grid_width(tris)
        out += thin_tube(mesh, tris, width) if heavy and width else tris
    used = sorted({i for t in out for i in t})
    at = {old: new for new, old in enumerate(used)}
    return {key: [rows[i] for i in used] for key, rows in mesh.items()}, [at[i] for t in out for i in t]


def within(p, radius, bottom, top):
    """`p` no farther out, lower or higher than the full shape reaches: what larger cards may."""
    out = math.hypot(p[0], p[2])
    k = min(1.0, radius / out) if out > 0 else 1.0
    return (p[0] * k, max(bottom, min(p[1], top)), p[2] * k)


def packed(mesh, indices, names, layers, top):
    """A shape's bytes: counts, 28 bytes a vertex, 16-bit indices."""
    count = len(mesh["pos"])
    assert count < 65536
    out = bytearray(struct.pack("<II", count, len(indices) // 3))
    for i in range(count):
        picture = names[int(mesh["layer"][i][0] + 0.5)]
        p = mesh["pos"][i]
        normal = [max(-127, min(127, round(v * 127))) for v in mesh["normal"][i]]
        # Swaying more the higher up.
        sway = max(0.0, min(p[1] / top, 1.0)) ** 2
        out += struct.pack("<3f3bx2f", *p, *normal, *mesh["uv"][i])
        out += struct.pack("<4B", layers[picture], round(sway * 255),
                           round(max(0.0, min(mesh["ao"][i][0], 1.0)) * 255), flags_of(picture))
    out += struct.pack(f"<{len(indices)}H", *indices)
    return out


def main():
    source = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT / "data" / "foliage"
    layers, models, stats = {}, bytearray(), []
    for kind, habits in KINDS:
        for habit in habits:
            for seed in range(SEEDS):
                name = f"{kind}_{habit}_{seed}"
                mesh, indices = read_glb(source / "glb" / f"{name}.glb")
                names = pictures_of(kind, name, source)
                for i, row in enumerate(mesh["layer"]):
                    layers.setdefault(names[int(row[0] + 0.5)], len(layers))
                # Trunks go a unit into the ground, so none floats on a slope.
                if kind not in ("bush", "cactus"):
                    mesh["pos"] = [(p[0], min(p[1], -1.0), p[2]) if p[1] < -0.1 else p for p in mesh["pos"]]
                top = max(p[1] for p in mesh["pos"])
                mid_mesh, mid_indices = middle(mesh, indices, names, kind)
                both = [(mesh, indices), (mid_mesh, mid_indices)]
                radius = max(math.hypot(p[0], p[2]) for p in mesh["pos"])
                high, low = top, min(p[1] for p in mesh["pos"])
                mid_mesh["pos"] = [within(p, radius, low, high) for p in mid_mesh["pos"]]
                models += struct.pack("<3f", radius, high, low)
                for m, i in both:
                    models += packed(m, i, names, layers, top)
                stats.append((kind, radius, high, low, len(indices) // 3, len(mid_indices) // 3,
                              len(mesh["pos"]), len(mid_mesh["pos"])))

    head = bytearray(b"ATFM" + struct.pack("<II", 1, len(layers)))
    textures = ROOT / "assets" / "textures" / "foliage"
    textures.mkdir(parents=True, exist_ok=True)
    for picture in layers:
        head += struct.pack("<B", len(picture)) + picture.encode()
        shutil.copyfile(source / "textures" / f"{picture}.png", textures / f"{picture}.png")
    out = ROOT / "assets" / "foliage" / "models.bin"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(head + models)
    print(f"{out}: {len(head) + len(models)} bytes, {len(layers)} pictures")
    for kind, _ in KINDS:
        of = [s[1:] for s in stats if s[0] == kind]
        mean = [sum(s[k] for s in of) / len(of) for k in (3, 4, 5, 6)]
        print(f"{kind}: radius {max(s[0] for s in of):.2f}, height {max(s[1] for s in of):.2f}, "
              f"low {min(s[2] for s in of):.2f}, triangles {mean[0]:.0f} full {mean[1]:.0f} middle, "
              f"vertices {mean[2]:.0f} / {mean[3]:.0f}")


main()
