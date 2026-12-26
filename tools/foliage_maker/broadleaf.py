"""The seeded broadleaf: round oak, wide and low, lopsided with a dead limb. Four of each.

A short forked trunk and separate leaf masses on visible limbs, with sky between them.
The layouts are in broadleaf_shapes.py; the seed only jitters them.
"""

import random
from math import cos, pi, sin

from mathutils import Vector

from broadleaf_shapes import SHAPES
from mesh import UP, Mesh, rolled, turned
from stem import Stem, share

HABITS = ("oak", "wide", "lopsided")
TITLES = {"oak": "round oak", "wide": "wide and low", "lopsided": "lopsided, dead limb"}
TRUNK = 0.42
CARDS = 236
GOLDEN = 2.39996
DEADWOOD = 3  # the fourth picture: bleached wood


def _puff(mesh, rng, centre, radius, count, height, flat):
    """A ragged mass of leaf cards on a flattened ball, open underneath."""
    spin = rng.uniform(0, 2 * pi)
    inner = count // 6
    for i in range(count):
        if i < inner:  # dark heart, so the mass is not see-through
            y, ring = rng.uniform(0.0, 0.4), 0.35
        else:
            y = 1 - 1.45 * (i - inner + 0.5) / (count - inner)
            ring = rng.uniform(1.04, 1.14) if i % 7 == 3 else rng.uniform(0.7, 1.0)
        a = spin + i * GOLDEN
        flatr = max(1 - y * y, 0) ** 0.5
        n = Vector((cos(a) * flatr, sin(a) * flatr, y))
        at = centre + Vector((n.x, n.y, n.z * flat)) * radius * ring
        down = -UP + n * n.z
        down = down.normalized() if down.length > 0.15 else turned(a, 0)
        along = (down + rolled(n, rng.uniform(0, pi)) * rng.uniform(-0.8, 0.8)).normalized()
        along = (along + n * rng.uniform(-0.1, 0.5)).normalized()
        across = n.cross(along)
        if across.length < 1e-3:
            across = rolled(along, 0)
        size = rng.uniform(0.85, 1.15) * min(0.5 + radius * 0.58, 1.4)
        layer = 1 if i % 4 == 2 else 0
        first = len(mesh.co)
        mesh.card(at - along * size * 0.5, along * size, across, size, size * 0.08, layer,
                  centre - UP * 0.3, height)
        # Lit crown of the mass, dark belly: each mass reads on its own.
        tone = 0.55 if i < inner else min(0.86 + 0.32 * y, 1.0)
        for v in range(first, len(mesh.co)):
            mesh.shadow[v] *= tone


def _limb(mesh, rng, start, end, radius, height):
    """A crooked limb from the trunk to a mass, with a side branch."""
    across = turned(rng.uniform(0, 2 * pi), 0)
    a = start.lerp(end, 0.35) + across * rng.uniform(0.15, 0.4) - UP * 0.1
    b = start.lerp(end, 0.7) - across * rng.uniform(0.0, 0.3) + UP * 0.2
    mesh.tube([start, a, b, end], [radius, radius * 0.75, radius * 0.5, 0.0], 5, height)
    side = b + turned(rng.uniform(0, 2 * pi), rng.uniform(0.1, 0.7)) * rng.uniform(0.8, 1.3)
    mesh.tube([a, a.lerp(side, 0.55) + UP * 0.2, side], [radius * 0.45, radius * 0.28, 0.0], 3, height)


def build(habit, seed, spans):
    """One variant: `habit` in HABITS, `seed` 0 to 3. Same arguments, same mesh."""
    rng = random.Random(f"broadleaf:{habit}:{seed}")
    k = SHAPES[habit][seed]
    mesh = Mesh(spans)
    height, fork = k["top"], k["fork"]
    lop = habit == "lopsided"
    mirror = rng.choice((-1, 1)) if lop else 1

    def place(x, y, z):
        return Vector((x * mirror, y, z))

    masses = [(place(x * 0.9, y, z) + turned(rng.uniform(0, 2 * pi), 0) * 0.12, r) for x, y, z, r in k["masses"]]
    stem = Stem(rng, fork + 3.2, TRUNK, turned(rng.uniform(0, 2 * pi), 0) * rng.uniform(0.0, 0.35), 0.25)
    stem.build(mesh, height, sides=9, segments=5, end=fork + 0.8)
    head = stem.at(fork)
    for i in range(5):  # root flare
        d = turned(i * 2 * pi / 5 + rng.uniform(-0.3, 0.3), 0)
        mesh.tube([stem.at(0.75) + d * 0.2, d * rng.uniform(0.85, 1.15) - UP * 0.15], [0.24, 0.0], 4, height)

    for centre, size in masses:
        z = fork + 0.5 - rng.uniform(0.0, 0.5) if centre.z > fork + 1.2 else fork * 0.75
        _limb(mesh, rng, stem.at(z), centre + UP * size * 0.15,
              stem.radius(fork) * min(0.3 + size * 0.28, 0.75), height)

    dead = range(0)
    if lop:  # the dead limb: bare, broken, bleached
        points, twigs = k["dead"]
        # Kept near the trunk's plane, so it grows out of the bark and not in front of it.
        points = [place(x, y * 0.45, z) for x, y, z in points]
        first = len(mesh.co)
        root = stem.at(fork - 0.5) + Vector((0, 0.1, 0))
        mesh.tube([root] + points, [0.22, 0.24, 0.18, 0.12, 0.0], 6, height)
        for at, tip in twigs:
            tip = place(*tip)
            knee = points[at].lerp(tip, 0.55) + UP * 0.15
            mesh.tube([points[at], knee, tip], [0.14, 0.08, 0.0], 3, height)
        dead = range(first, len(mesh.co))

    # Two small lobes on each mass, so none reads as a ball.
    puffs = []
    for centre, size in masses:
        puffs.append((centre, size * 1.13))
        turn = rng.uniform(-0.6, 0.6) + rng.choice((0, pi))
        for i, scale in enumerate((0.68, 0.52)):
            d = turned(turn + i * rng.uniform(2.2, 3.6), rng.uniform(-0.5, 0.35))
            puffs.append((centre + d * size * rng.uniform(0.9, 1.1), size * scale))
    counts = share(CARDS, [s ** 2 for _, s in puffs], 4)
    for (centre, size), count in zip(puffs, counts):
        _puff(mesh, rng, centre, size, count, height, k["flat"])

    floor = 1.5
    for i, p in enumerate(mesh.co):
        if mesh.layer[i] != 2 and p.z < floor:
            p.z = floor - (floor - p.z) * 0.25
    # Keep the height and the width the tree is meant to have.
    lift = (height - 2.0) / (max(p.z for p in mesh.co) - 2.0)
    wide = max(p.x for p in mesh.co) - min(p.x for p in mesh.co)
    squeeze = min(9.4 / wide, 1.0)
    for p in mesh.co:
        if p.z > 2.0:
            p.z = 2.0 + (p.z - 2.0) * lift
        p.x *= squeeze

    reach = max(abs(c.x) + r for c, r in masses)

    def radius_at(z):
        f = min(max((z - fork) / (height - fork), 0), 1)
        return reach * max(1 - (1.25 * f - 0.4) ** 2, 0.15) ** 0.5

    mesh.occlude(radius_at, height)
    for i in dead:
        mesh.layer[i] = DEADWOOD
        mesh.ao[i] = 0.9
    mesh.knobs = k
    return mesh
