"""Bush: 3 habits (round, wide and flat, upright) by 4 seeds, 2.2 units high."""

import random
from math import cos, pi, sin

from mathutils import Vector

import textures as tx
from bja_common import LEAF, OTHER, Crown, dealer, finish
from mesh import UP, turned

KIND = "bush"
HABITS = ("round", "wide", "upright")
TITLES = {"round": "round bush", "wide": "wide flat bush", "upright": "upright bush"}
# Per instance in the game, not in the glb.
TINTS = {"round": [(1.0, 1.0, 1.0), (1.3, 1.1, 0.7), (0.8, 1.0, 1.25), (1.15, 1.12, 0.9)],
         "wide": [(1.12, 1.1, 0.85), (0.82, 0.98, 1.15), (1.05, 1.05, 1.0), (1.7, 0.9, 0.5)],
         "upright": [(0.9, 1.02, 1.1), (1.1, 1.08, 0.95), (1.35, 1.15, 0.6), (0.95, 1.1, 1.0)]}
CARDS = 34
SPRAYS = 6


def build(habit, seed, spans):
    rng = random.Random(f"bush:{habit}:{seed}")
    dealt = dealer(KIND, habit, seed)
    picture = dealt("bush_round", "bush_round", "bush_spiky", "bush_spiky")
    berries = dealt(False, False, False, True)
    humps = dealt(2, 3, 3, 2) if habit != "upright" else dealt(2, 2, 3, 3)
    mesh = Crown(spans, [picture, "bush_berry", "bush_bark"])
    height = 2.2 * dealt(0.97, 0.99, 1.01, 1.02)
    spin = rng.uniform(0, 2 * pi)

    # (centre, radius, half thickness): one big hump, the others lower beside it.
    if habit == "round":
        main_r = dealt(1.15, 1.2, 1.28, 1.34)
        parts = [(Vector((0, 0, 0.95)), main_r, height - 1.1)]
        side = (0.78, 0.7, 0.62)
    elif habit == "wide":
        main_r = dealt(1.15, 1.25, 1.3, 1.35)
        parts = [(Vector((0, 0, 0.62)), main_r, height * 0.66 - 0.75)]
        side = (0.95, 0.52, 0.55)
    else:
        main_r = dealt(0.82, 0.88, 0.95, 1.0)
        parts = [(Vector((0, 0, 1.15)), main_r, height - 1.2)]
        side = (0.85, 0.75, 0.75)
    reach, low_z, frac = side
    for i in range(humps - 1):
        a = spin + i * (pi + rng.uniform(-0.7, 0.7))
        r = main_r * rng.uniform(frac, frac + 0.14)
        z = low_z * rng.uniform(0.85, 1.1)
        if habit == "upright" and i == 0:
            z = height * 0.4
            r *= 1.1
        centre = turned(a, 0) * main_r * reach + UP * z
        parts.append((centre, r, min(z * 0.95, r * 0.85)))

    weights = [p[1] ** 2 for p in parts]
    counts = [max(8, round(CARDS * w / sum(weights))) for w in weights]
    counts[0] += CARDS - sum(counts)
    for (centre, r, thick), count in zip(parts, counts):
        size = min(max(r * 1.02, 0.85), 1.28)
        extra = count // 3 if berries else 0
        mesh.dome(rng, centre, r * 0.86, thick * 0.84, count - extra, size, height, low=-0.7)
        if extra:
            mesh.dome(rng, centre, r * 0.92, thick * 0.9, extra, size * 0.9, height, low=-0.2,
                      layer=OTHER, poke=0.2)
        foot = Vector((centre.x * 0.2, centre.y * 0.2, -0.15))
        mesh.tube([foot, foot.lerp(centre, 0.55) + UP * 0.1, centre + UP * thick * 0.3],
                  [0.1, 0.06, 0.0], 3, height)
    # A few loose sprays low and high break the outline.
    for i in range(SPRAYS):
        a = spin + 1.0 + i * 2.4 + rng.uniform(-0.4, 0.4)
        out = turned(a, 0)
        top = parts[0][0].z + parts[0][2] * 0.4
        root = out * main_r * 0.6 + UP * (0.35 if i % 3 else top)
        d = (out + UP * rng.uniform(0.1, 0.7)).normalized()
        mesh.leaf(root - d * 0.1, d * 0.8, turned(a + 1.57, rng.uniform(0.3, 0.8)), 0.85, 0.12,
                  LEAF, root - out * 0.5, main_r, 0.8, height)
    mesh.lift_off_ground()
    finish(mesh, main_r * 1.5, height)
    note = picture.split("_")[1] + (" + berries" if berries else "")
    mesh.title = f"{TITLES[habit]} {seed + 1}, {note}"
    return mesh
