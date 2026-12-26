"""The seeded broadleaf: round oak, wide and low, lopsided with a dead limb. Four seeds each.

A short forked trunk and a dome of big lumpy clumps, with a low skirt and sky gaps.
"""

import random
from math import acos, cos, pi, radians, sin

from mathutils import Vector

from mesh import UP, Mesh, rolled, turned
from stem import Stem, dealer, share

HABITS = ("oak", "wide", "lopsided")
TITLES = {"oak": "round oak", "wide": "wide and low", "lopsided": "lopsided, dead limb"}
HEIGHT = 9.0
TRUNK = 0.42
CARDS = 236
GOLDEN = 2.39996


def knobs(habit, seed):
    rng = random.Random(f"broadleaf:{habit}")
    dealt = dealer(rng, seed)
    k = {
        "height": HEIGHT * dealt(0.97, 0.99, 1.0, 1.02),
        "limbs": dealt(3, 4, 5, 5),
        "fork": dealt(2.0, 2.4, 2.9, 3.4),
        "spread": radians(dealt(38, 46, 55, 64)),
        "skirt": dealt(1, 2, 2, 3),
        "size": dealt(0.92, 0.98, 1.04, 1.1),
    }
    if habit == "oak":
        k.update(radius=dealt(3.3, 3.55, 3.8, 4.0))
    elif habit == "wide":
        k.update(radius=dealt(3.8, 4.0, 4.15, 4.3), fork=dealt(1.7, 1.9, 2.2, 2.5),
                 spread=radians(dealt(55, 60, 65, 70)), limbs=dealt(4, 4, 5, 6))
    else:
        k.update(radius=dealt(3.2, 3.35, 3.5, 3.7))
    return k


def _puff(mesh, rng, centre, radius, count, height, flat):
    """A lump of leaf cards lying on a ball, facing out, leaf tips falling."""
    spin = rng.uniform(0, 2 * pi)
    inner = count // 5
    for i in range(count):
        if i < inner:  # dark heart, so the lump is not see-through
            y, ring = rng.uniform(-0.4, 0.4), 0.35
        else:
            y = 1 - 1.75 * (i - inner + 0.5) / (count - inner)
            ring = 1.0
        a = spin + i * GOLDEN
        flatr = max(1 - y * y, 0) ** 0.5
        n = Vector((cos(a) * flatr, sin(a) * flatr, y))
        at = centre + Vector((n.x, n.y, n.z * flat)) * radius * ring * rng.uniform(0.74, 1.04)
        down = -UP + n * n.z
        down = down.normalized() if down.length > 0.15 else turned(a, 0)
        along = (down + rolled(n, rng.uniform(0, pi)) * rng.uniform(-0.8, 0.8)).normalized()
        along = (along + n * rng.uniform(-0.1, 0.5)).normalized()
        across = n.cross(along)
        if across.length < 1e-3:
            across = rolled(along, 0)
        size = rng.uniform(0.9, 1.2) * min(0.45 + radius * 0.62, 1.6)
        layer = 1 if i % 4 == 2 else 0
        mesh.card(at - along * size * 0.5, along * size, across, size, size * 0.08, layer,
                  centre - UP * 0.3, height)


def _limb(mesh, rng, start, end, radius, height):
    """A crooked limb from the fork to a clump, with a side branch."""
    across = turned(rng.uniform(0, 2 * pi), 0)
    a = start.lerp(end, 0.35) + across * rng.uniform(0.15, 0.45) - UP * 0.1
    b = start.lerp(end, 0.7) - across * rng.uniform(0.0, 0.3) + UP * 0.25
    mesh.tube([start, a, b, end], [radius, radius * 0.7, radius * 0.45, 0.0], 5, height)
    side = b + turned(rng.uniform(0, 2 * pi), rng.uniform(0.1, 0.7)) * rng.uniform(1.0, 1.7)
    mesh.tube([a, a.lerp(side, 0.55) + UP * 0.2, side], [radius * 0.4, radius * 0.25, 0.0], 3, height)


def build(habit, seed, spans):
    """One variant: `habit` in HABITS, `seed` 0 to 3. Same arguments, same mesh."""
    rng = random.Random(f"broadleaf:{habit}:{seed}")
    k = knobs(habit, seed)
    mesh = Mesh(spans)
    height, radius, fork = k["height"], k["radius"], k["fork"]
    lop = habit == "lopsided"
    side = turned(rng.uniform(-0.4, 0.4) + rng.choice((0, pi)), 0)  # where a lopsided crown goes
    stem = Stem(rng, fork + 3.2, TRUNK, side * (0.9 if lop else rng.uniform(-0.25, 0.25)), 0.25)
    stem.build(mesh, height, sides=9, segments=5, end=fork + 0.6)
    head = stem.at(fork)
    for i in range(5):  # root flare
        d = turned(i * 2 * pi / 5 + rng.uniform(-0.3, 0.3), 0)
        mesh.tube([stem.at(0.75) + d * 0.2, d * rng.uniform(0.85, 1.15) - UP * 0.15], [0.24, 0.0], 4, height)

    big = (1.72 if habit != "wide" else 1.62) * k["size"]
    if habit == "wide":
        big *= 0.98
    clumps = []  # (centre, radius, has a limb)
    crown_top = height - big * 0.72
    low = fork + 1.3
    turn = rng.uniform(0, 2 * pi)
    ring = k["limbs"]
    for i in range(ring):
        a = turn + i * 2 * pi / ring + rng.uniform(-0.3, 0.3)
        reach = max(radius - big * 0.85, 1.2) * rng.uniform(0.85, 1.15)
        lift = (cos(k["spread"]) - 0.4) * 2.6 + rng.uniform(-0.5, 0.6) + (0.7 if i % 2 else 0)
        z = min(max(low + 0.7 + lift, low), crown_top - 0.8)
        centre = turned(a, 0) * reach + UP * z
        size = big * rng.uniform(0.86, 1.08)
        if lop:
            facing = turned(a, 0).dot(side)
            if facing < -0.35:  # the empty side, where the dead limb shows
                continue
            centre += side * (0.4 + 0.25 * facing) - UP * 0.3 * facing
        clumps.append((centre, size, True))
    top = stem.at(0) + side * (0.6 if lop else 0.0) + turned(turn, 0) * 0.5 + UP * crown_top
    clumps.append((top, big * (0.95 if habit != "wide" else 0.9), True))
    mid_z = (crown_top + low) / 2 + 0.6
    for i in range(2 if habit != "wide" else 3):  # shoulders between the top and the ring
        a = turn + pi / ring + i * 2 * pi / (2 if habit != "wide" else 3) + rng.uniform(-0.4, 0.4)
        c = turned(a, 0) * radius * 0.36 + UP * (mid_z + rng.uniform(-0.2, 0.8))
        clumps.append((c + (side * 0.7 if lop else Vector((0, 0, 0))), big * 0.8, False))
    for i in range(k["skirt"]):  # low lumps hanging under the dome
        a = turn + 1.0 + i * 2 * pi / k["skirt"] + rng.uniform(-0.4, 0.4)
        if lop:
            a = Vector((side.x, side.y)).angle_signed(Vector((1, 0))) + (i - (k["skirt"] - 1) / 2) * 1.2
        z = fork + rng.uniform(0.1, 0.6)
        c = turned(a, 0) * radius * rng.uniform(0.58, 0.72) + UP * z
        clumps.append((c, big * rng.uniform(0.52, 0.66), True))

    if lop:  # nothing hangs over the dead limb
        for centre, _, _ in clumps:
            centre += side * max(0.6 - centre.dot(side), 0.0)

    for centre, size, limb in clumps:
        if limb:
            start = stem.at(fork - rng.uniform(0.0, 0.5) if centre.z > fork + 0.9 else fork * 0.75)
            _limb(mesh, rng, start, centre + UP * size * 0.2, stem.radius(fork) * rng.uniform(0.55, 0.72), height)

    if lop:  # the dead limb: bare, broken, reaching to the empty side
        start = stem.at(fork - 0.2)
        front = Vector((0, -0.7, 0))
        a = head - side * (radius * 0.55) + UP * 1.5 + front
        b = head - side * (radius * 0.85) + UP * 2.3 + front * 1.6
        c = head - side * (radius * 0.95 + 0.2) + UP * 3.5 + front * 1.8
        first = len(mesh.co)
        mesh.tube([start, a, b, c], [0.25, 0.17, 0.11, 0.0], 5, height)
        mesh.tube([a, a + (-side * 0.8 + UP * 1.3)], [0.11, 0.0], 3, height)
        mesh.tube([b, b + (-side * 1.0 - UP * 0.1)], [0.08, 0.0], 3, height)
        dead = range(first, len(mesh.co))
    else:
        dead = range(0)

    counts = share(CARDS, [s ** 2 for _, s, _ in clumps], 6)
    for (centre, size, _), count in zip(clumps, counts):
        _puff(mesh, rng, centre, size, count, height, 0.85 if habit != "wide" else 0.74)
    floor = 1.5
    for i, p in enumerate(mesh.co):
        if mesh.layer[i] != 2 and p.z < floor:
            p.z = floor - (floor - p.z) * 0.25

    def radius_at(z):
        f = min(max((z - fork) / (height - fork), 0), 1)
        return radius * max(1 - (1.25 * f - 0.4) ** 2, 0.15) ** 0.5

    mesh.occlude(radius_at, height)
    for i in dead:  # bleached: brighter than living bark
        mesh.ao[i] = 1.0
    mesh.knobs = k
    return mesh
