"""Jungle tree: one umbrella, stacked tiers, emergent with a side plate; 13 units high."""

import random
from math import pi

from mathutils import Matrix, Vector

from bja_common import LEAF, OTHER, Crown, dealer, finish, share
from mesh import UP, rolled, turned

KIND = "jungle"
HABITS = ("umbrella", "tiers", "emergent")
TITLES = {"umbrella": "one umbrella", "tiers": "stacked tiers", "emergent": "emergent + side plate"}
TINTS = {"umbrella": [(1.0, 1.0, 1.0), (1.5, 1.2, 0.7), (0.75, 0.98, 1.35), (1.2, 1.18, 0.85)],
         "tiers": [(1.3, 1.15, 0.8), (0.8, 1.02, 1.25), (1.0, 1.0, 1.0), (1.6, 1.22, 0.65)],
         "emergent": [(0.8, 0.98, 1.3), (1.05, 1.0, 1.0), (1.4, 1.18, 0.75), (1.1, 1.2, 0.9)]}
CARDS = 300
HEIGHT = 13.0


def build(habit, seed, spans):
    rng = random.Random(f"jungle:{habit}:{seed}")
    dealt = dealer(KIND, habit, seed)
    mesh = Crown(spans, ["jungle_rosette", "jungle_vine", "jungle_bark"])
    height = HEIGHT * dealt(0.97, 0.99, 1.0, 1.02)
    bend = turned(rng.uniform(0, 2 * pi), 0) * dealt(0.15, 0.55, 1.0, 1.5)
    buttresses = dealt(3, 4, 5, 4)
    vines = dealt(0, 2, 4, 6)
    spin = rng.uniform(-0.4, 0.4) + rng.choice((0, pi))

    def axis(z):
        f = max(z, 0) / height
        return bend * 4 * f * (1 - f) + bend * f * 0.3 + UP * z

    # (centre, radius, half thickness)
    thick = dealt(1.0, 1.25, 1.55, 1.9)
    if habit == "umbrella":
        r = dealt(3.4, 4.1, 4.6, 5.0)
        discs = [(axis(height) - UP * thick, r, thick)]
    elif habit == "tiers":
        n = dealt(2, 3, 2, 3)
        r = dealt(3.7, 3.9, 4.2, 4.4)
        discs = [(axis(height) - UP * 0.95, r * 0.68, 0.95)]
        gap = 2.7 if n == 2 else 2.35
        for i in range(1, n):
            side = turned(spin + (i - 1) * pi, 0) * rng.uniform(0.9, 1.5)
            discs.append((axis(height - gap * i) + side - UP * 0.9, r * (1.0 if i == 1 else 0.68), 0.8))
    else:
        r = dealt(3.0, 3.25, 3.5, 3.75)
        out = dealt(3.0, 3.3, 3.6, 3.9)
        z = dealt(7.6, 8.2, 8.8, 9.4)
        discs = [(axis(height) - UP * thick + turned(spin + pi, 0) * 0.5, r, thick * 1.1),
                 (axis(z) + turned(spin, 0) * out, dealt(1.9, 2.1, 2.3, 2.5), 0.7)]

    top = max(d[0].z for d in discs) - 0.3
    zs = [-0.3, 0.35, 1.2, 3.0, 5.0, 7.0, 9.0]
    zs = [z for z in zs if z < top - 0.8] + [top]
    radii = [0.95 if z < 0.4 else 0.6 - 0.34 * z / height for z in zs]
    mesh.tube([axis(z) for z in zs], radii, 10, height)

    # Buttress roots: thin fins, tall at the trunk, running out along the ground.
    turn = rng.uniform(0, 2 * pi)
    for i in range(buttresses):
        d = turned(turn + i * 2 * pi / buttresses + rng.uniform(-0.25, 0.25), 0)
        reach, high = rng.uniform(1.5, 2.1), rng.uniform(1.8, 2.8)
        mesh.tube([axis(high) + d * 0.3, axis(high * 0.45) + d * 0.72,
                   d * reach * 0.75 + UP * 0.25, d * reach - UP * 0.2],
                  [0.1, 0.27, 0.22, 0.0], 5, height)
        mesh.tube([axis(high * 0.5) + d * 0.3, d * reach * 0.5 + UP * 0.05], [0.3, 0.1], 4, height)

    counts = share(CARDS - vines, [d[1] ** 1.6 for d in discs], 24)
    hang = []
    for (centre, r, th), count in zip(discs, counts):
        under = centre - UP * th * 0.35
        fork = axis(min(max(under.z - 1.7, 6.6), top - 0.4))
        arms = 7 if r > 3.2 else 5
        turn = rng.uniform(0, 2 * pi)
        for i in range(arms):
            d = turned(turn + i * 2 * pi / arms + rng.uniform(-0.25, 0.25), 0)
            end = under + d * r * rng.uniform(0.6, 0.82) + UP * th * 0.2
            out = end - fork
            mid = fork + out * 0.5 + UP * (0.35 - 0.1 * out.z)
            mesh.tube([fork - UP * 0.2, fork + out * 0.22 + UP * 0.25, mid, end],
                      [0.24, 0.17, 0.11, 0.0], 6, height)
            hang.append(under + d * r * rng.uniform(0.5, 0.8) + UP * th * 0.15)
        tilt = Matrix.Rotation(rng.uniform(-0.09, 0.09), 3, turned(rng.uniform(0, 2 * pi), 0))
        size = min(max(r * 0.42, 1.2), 1.8)
        inner = count // 5
        mesh.plate(rng, centre - UP * th * 0.15, r * 0.95, th, count - inner, size, height, tilt)
        mesh.dome(rng, centre - UP * th * 0.3, r * 0.6, th * 0.6, inner, size * 1.05, height,
                  low=-0.7, tilt=tilt, poke=0.15)

    rng.shuffle(hang)
    for p in hang[:vines]:
        length = rng.uniform(2.4, 5.2)
        face = turned(rng.uniform(-0.8, 0.8), 0)
        sway = Vector((rng.uniform(-0.12, 0.12), rng.uniform(-0.05, 0.05), -1)).normalized()
        mesh.leaf(p, sway * length, face * rng.choice((-1, 1)), min(length * 0.42, 1.5), 0.0, OTHER,
                  p - UP * length * 0.5 + Vector((0, 0.6, 0)), 1.0, 1.0, height)
    finish(mesh, 4.5, height)
    mesh.title = f"{TITLES[habit]}, seed {seed + 1}, {vines} vines"
    return mesh
