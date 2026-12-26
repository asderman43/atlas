"""Acacia: one disc, two offset discs, split trunk; 4 seeds each; 7.5 units high."""

import random
from math import pi, radians

from mathutils import Matrix, Vector

from bja_common import Crown, dealer, finish, share
from mesh import UP, turned

KIND = "acacia"
HABITS = ("disc", "offset", "split")
TITLES = {"disc": "one disc", "offset": "two discs", "split": "split trunk"}
TINTS = {"disc": [(1.0, 1.0, 1.0), (1.2, 1.05, 0.8), (0.82, 1.0, 1.05), (1.1, 1.1, 0.9)],
         "offset": [(1.1, 1.05, 0.9), (0.9, 1.05, 1.0), (1.3, 1.08, 0.7), (1.0, 1.0, 1.0)],
         "split": [(0.88, 1.02, 1.1), (1.15, 1.08, 0.85), (1.0, 1.0, 1.0), (1.25, 1.0, 0.7)]}
CARDS = 200
HEIGHT = 7.5


def build(habit, seed, spans):
    rng = random.Random(f"acacia:{habit}:{seed}")
    dealt = dealer(KIND, habit, seed)
    mesh = Crown(spans, ["acacia_spray", "acacia_spray", "acacia_bark"])
    height = HEIGHT * dealt(0.97, 0.99, 1.0, 1.025)
    fork = dealt(2.5, 3.0, 3.5, 4.0)
    spin = rng.uniform(-0.5, 0.5) + rng.choice((0, pi))  # the offset shows from the front
    across = turned(spin, 0)

    # Discs: (centre, radius, half thickness of the dome).
    thick = dealt(0.85, 1.0, 1.15, 1.3)
    if habit == "disc":
        r = dealt(3.6, 3.95, 4.3, 4.6)
        shift = dealt(0.0, 0.5, 0.9, 1.2)
        discs = [(across * shift + UP * (height - thick), r, thick)]
        if dealt(False, True, False, True):
            discs.append((across * (shift - r * 0.8) + UP * (height - thick - 1.25), 1.45, 0.55))
    elif habit == "offset":
        high = dealt(2.6, 2.8, 3.1, 3.4)
        low = dealt(2.0, 2.3, 2.6, 2.9)
        drop = dealt(1.4, 1.7, 2.0, 2.3)
        discs = [(across * 1.5 + UP * (height - thick * 0.9), high, thick * 0.9),
                 (across * -2.4 + UP * (height - thick - drop), low, 0.72)]
    else:
        fork = dealt(0.5, 0.9, 1.3, 1.8)
        a = dealt(2.3, 2.6, 2.9, 3.1)
        drop = dealt(0.1, 0.6, 1.1, 1.6)
        discs = [(across * 2.1 + UP * (height - thick * 0.9), a, thick * 0.9),
                 (across * -2.3 + UP * (height - 0.9 - drop), 5.0 - a, 0.8)]
        if dealt(False, False, True, True):
            discs.append((turned(spin + pi / 2, 0) * 1.7 + UP * (height - 2.3), 1.6, 0.6))

    lean = turned(rng.uniform(0, 2 * pi), 0) * dealt(0.1, 0.25, 0.4, 0.55)
    crotch = lean + UP * fork
    mesh.tube([Vector((0, 0, -0.3)), Vector((0, 0, 0.25)), lean * 0.25 + UP * fork * 0.5, crotch],
              [0.52, 0.34, 0.27, 0.25 if habit != "split" else 0.33], 8, height)

    counts = share(CARDS, [d[1] ** 1.8 for d in discs], 14)
    for n, ((centre, r, th), count) in enumerate(zip(discs, counts)):
        tilt = Matrix.Rotation(radians(rng.uniform(0, 10)), 3, turned(rng.uniform(0, 2 * pi), 0))
        under = centre - UP * th * 0.45
        # One heavy limb to under the disc, then thin arms fanning up to its rim.
        knee = crotch.lerp(under, 0.55) + (under - crotch).cross(UP).normalized() * rng.uniform(-0.4, 0.4)
        r0 = 0.24 if n == 0 else 0.18
        mesh.tube([crotch - UP * 0.15, crotch.lerp(knee, 0.5) - UP * 0.1, knee], [r0, r0 * 0.85, r0 * 0.7], 6, height)
        arms = 5 if r > 2.4 else 3
        turn = rng.uniform(0, 2 * pi)
        for i in range(arms):
            d = turned(turn + i * 2 * pi / arms + rng.uniform(-0.3, 0.3), 0)
            end = centre + tilt @ (d * r * rng.uniform(0.55, 0.8)) + UP * th * 0.15
            mid = knee.lerp(end, 0.45) - UP * 0.15
            mesh.tube([knee, mid, end.lerp(mid, 0.3) + UP * 0.1, end], [r0 * 0.65, r0 * 0.42, r0 * 0.25, 0.0], 5, height)
        # A lumpy flat plate, and inner sprays that close its belly a little.
        size = min(max(r * 0.46, 1.1), 1.7)
        inner = count // 7
        mesh.plate(rng, centre - UP * th * 0.2, r * 0.94, th, count - inner, size, height, tilt,
                   low=-0.15)
        mesh.dome(rng, centre - UP * th * 0.35, r * 0.6, th * 0.5, inner, size, height,
                  low=-0.6, tilt=tilt, poke=0.1)
    finish(mesh, 4.5, height, floor=0.58)
    mesh.title = f"{TITLES[habit]}, seed {seed + 1}"
    return mesh
