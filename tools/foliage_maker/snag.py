"""The snag: a dead grey trunk. Forked, a broken stump top, or one long spike; four seeds each."""

import random
from math import cos, pi, sin

from mathutils import Vector

import extra_mesh as em
import extra_tex as tx
from mesh import UP, turned

NAME = "snag"
HABITS = ("forked", "stump", "spike")
TITLES = {"forked": "forked", "stump": "broken stump top", "spike": "long spike"}
HEIGHT = 8.0
RADIUS = 0.42
BUDGET = 600
HOLE = 1.7  # height of a hollow's middle
VIEW = 7.4  # units across a cell


def knobs(habit, seed):
    rng = random.Random(f"snag:{habit}")

    def dealt(*hand):
        hand = list(hand)
        rng.shuffle(hand)
        return hand[seed % 4]

    return {
        "stubs": dealt(2, 3, 5, 6),
        "bend": dealt(0.08, 0.25, 0.42, 0.6),
        "hollow": dealt(False, False, False, True),
        "twist": dealt(-1.6, -0.7, 0.9, 1.8),
        "height": HEIGHT * dealt(0.95, 0.98, 1.0, 1.0),
        "variant": seed % 4,
    }


def _sway(p):
    return em.clamp(p.z / HEIGHT) ** 2 * 0.25


def limb(mesh, rng, points, radii, sides, end="point", twist=0.0, flute=0.12, roots=0.0, hole=None):
    """A gnarled limb along `points`. `end` is a point or a splintered, hollow break."""
    frames = em.frames(points)
    lumps = [rng.uniform(1 - flute * 2, 1 + flute) for _ in range(sides)]
    rows, uvs, aos, run = [], [], [], 0.0
    around = max(round(2 * pi * radii[0] / 1.4), 1)
    for i, (p, r) in enumerate(zip(points, radii)):
        if i:
            run += (p - points[i - 1]).length
        spin = twist * i / max(len(points) - 1, 1)
        row = em.ring(p, frames[i], r, sides, lambda s: lumps[s], spin)
        if roots and i < 2:  # root toes at the foot
            for s in range(sides):
                if s % 3 == 0:
                    out = row[s] - p
                    row[s] = p + out * (1 + roots * (1.0 if i == 0 else 0.25)) - UP * (0.12 if i == 0 else 0)
            row[sides] = row[0].copy()
        ao = [em.clamp(0.66 + 0.34 * p.z / 2.0, 0.6, 1.0) * (0.84 if lumps[s % sides] < 1 - flute else 1.0)
              for s in range(sides + 1)]
        rows.append(row)
        uvs.append([(s / sides * around + spin * 0.12, run / 2.6) for s in range(sides + 1)])
        aos.append(ao)
    if end == "break":
        top, r, d = points[-1], radii[-1], (points[-1] - points[-2]).normalized()
        tall = [rng.uniform(-0.3, 0.45) for _ in range(sides)]
        tall[rng.randrange(sides)] = rng.uniform(1.0, 1.5)
        tall[rng.randrange(sides)] = rng.uniform(0.6, 0.9)
        jag = [p + d * tall[s % sides] * r * 2.2 for s, p in enumerate(rows[-1])]
        rows.append(jag)
        uvs.append([(u, v + tall[s % sides] * r) for s, (u, v) in enumerate(uvs[-1])])
        aos.append([1.0] * (sides + 1))
    ids = em.grid(mesh, rows, uvs, aos, tx.SNAG_WOOD, _sway)
    if hole:
        mid = min(range(len(points)), key=lambda i: abs(points[i].z - HOLE))
        hollow(mesh, ids, mid, hole)
    if end == "break":
        # The splintered inside: down from the teeth into a dark heart.
        heart = top - d * r * 0.7
        inner = [heart.lerp(p, 0.55) for p in jag]
        core = [heart - d * r * 0.5 for _ in jag]
        em.grid(mesh, [jag, inner, core],
                [[(s / sides * 2, v) for s in range(sides + 1)] for v in (0.8, 0.35, 0.0)],
                [[1.0] * (sides + 1), [0.7] * (sides + 1), [0.42] * (sides + 1)], tx.SNAG_END, _sway)


def hollow(mesh, rows, mid, face):
    """A cavity cut into the trunk: two quads wide, two high, facing `face`.

    `rows` are the trunk's vertex ids, ring by ring, and `mid` the ring at the hole's middle.
    """
    ring = rows[mid][:-1]
    sides = len(ring)
    axis = sum((mesh.co[v] for v in ring), Vector()) / sides
    at = max(range(sides), key=lambda s: (mesh.co[ring[s]] - axis).normalized().dot(face))
    cols = [(at - 1) % sides, at, at + 1 if at + 1 < sides else 0]
    cells = []
    for row in (mid - 1, mid):
        for s in ((at - 1) % sides, at):
            cells.append({rows[r][c] for r in (row, row + 1) for c in (s, s + 1)})
    mesh.tris = [t for t in mesh.tris if not any(set(t) <= cell for cell in cells)]
    # Round the corners, on every copy of a corner vertex, so the mouth is an oval.
    for row, lift in ((mid - 1, 0.24), (mid + 1, -0.24)):
        for s in (cols[0], cols[2]):
            for c in ((s, sides) if s == 0 else (s,)):
                v = rows[row][c]
                mesh.co[v] = mesh.co[v] + UP * lift
    path = [(mid - 1, 0), (mid - 1, 1), (mid - 1, 2), (mid, 2), (mid + 1, 2), (mid + 1, 1), (mid + 1, 0), (mid, 0)]
    mouth = [mesh.co[rows[r][cols[c]]].copy() for r, c in path]
    for r, c in path:  # the bark darkens toward the hole
        mesh.ao[rows[r][cols[c]]] *= 0.72
    centre = sum(mouth, Vector()) / len(mouth)
    depth = (mouth[1] - axis).xy.length * 0.6
    throat = [p.lerp(centre, 0.3) - face * depth * 0.7 for p in mouth]
    back = centre - face * depth - UP * 0.08
    loops = [(mouth, 0.46, 0.6), (throat, 0.13, 0.5)]
    ids = [[mesh.vertex(p, (centre - p + face * 0.5).normalized(), (i / 16, v) if v > 0.55 else (0.5, v), tx.SNAG_END, 0.0, ao)
            for i, p in enumerate(loop + loop[:1])] for loop, ao, v in loops]
    end = mesh.vertex(back, face, (0.5, 0.0), tx.SNAG_END, 0.0, 0.04)
    for i in range(len(mouth)):
        a, b = ids[0][i], ids[0][i + 1]
        c, d = ids[1][i + 1], ids[1][i]
        # The mouth runs counter-clockwise seen from outside, so these face the viewer.
        mesh.tris += [(a, b, c), (a, c, d), (d, c, end)]


def build(habit, seed):
    rng = random.Random(f"snag:{habit}:{seed}")
    k = knobs(habit, seed)
    mesh = em.new()
    height = k["height"]
    lean = turned(rng.choice((0, pi)) + rng.uniform(-0.7, 0.7), 0)

    def axis(z):
        f = max(z, 0) / height
        return lean * k["bend"] * 2.0 * f * f - lean * k["bend"] * 1.6 * sin(pi * f) + UP * z

    face = turned(-pi / 2 + rng.uniform(-0.6, 0.6), 0)
    hole = face if k["hollow"] else None

    def rings(zz):
        """Rings at the foot, middle and head of a hollow."""
        if not hole:
            return zz
        kept = [z for z in zz if z < HOLE - 0.8 or z > HOLE + 0.8]
        return sorted(kept + [HOLE - 0.6, HOLE, HOLE + 0.6])
    zs = [-0.15, 0.25, 0.8, 1.5, 2.2, 2.9, 3.6]
    across = lean.cross(UP).normalized()

    if habit == "forked":
        fork = height * (0.34, 0.46, 0.56, 0.4)[k["variant"]]
        zz = rings([z for z in zs if z < fork - 0.4] + [fork])
        limb(mesh, rng, [axis(z) for z in zz],
             [RADIUS * (1.25 if z < 0.3 else 1.0 - 0.22 * z / fork) for z in zz],
             9, twist=k["twist"] * (0.3 if hole else 1.0), roots=0.7, hole=hole)
        root = axis(fork - 0.25)
        spread = (1.45, 1.1, 1.6, 0.8)[k["variant"]]
        tall = root + across * spread * 0.7 + UP * (height - root.z)
        short = root - across * spread + lean * 0.3 + UP * (height - root.z) * (0.55, 0.75, 0.6, 0.9)[k["variant"]]
        arms = []
        for tip, r, end in ((tall, 0.33, "point"), (short, 0.29, "break")):
            elbow = root.lerp(tip, 0.42) + (tip - root - UP * (tip.z - root.z)) * 0.45
            mid2 = elbow.lerp(tip, 0.5) - across * rng.uniform(-0.25, 0.25)
            pts = [root, root.lerp(elbow, 0.55), elbow, mid2, tip]
            radii = [r * 1.05, r * 0.85, r * 0.7, r * 0.52, 0.0 if end == "point" else r * 0.45]
            limb(mesh, rng, pts, radii, 7, end, k["twist"] * 0.5)
            arms.append((pts, radii))
        perches = [(arms[0][0][2], 0.15), (arms[1][0][2], 0.13), (arms[0][0][3], 0.1),
                   (axis(fork * 0.55), 0.2), (arms[1][0][1], 0.14), (axis(fork * 0.8), 0.18)]
    elif habit == "stump":
        top = height * (0.55, 0.68, 0.76, 0.48)[k["variant"]]
        zz = rings([-0.15, 0.25, 0.8] + [0.8 + (top - 0.8) * i / 5 for i in range(1, 6)])
        fat = RADIUS * (1.55, 1.35, 1.2, 1.75)[k["variant"]]
        limb(mesh, rng, [axis(z) for z in zz],
             [fat * (1.3 if z < 0.3 else 1.0 - 0.3 * z / top) for z in zz],
             11, "break", k["twist"] * (0.3 if hole else 1.0), 0.16, roots=0.65, hole=hole)
        # One or two heavy boughs, snapped short.
        perches = [(axis(top * 0.5), 0.2), (axis(top * 0.68), 0.18), (axis(top * 0.34), 0.16),
                   (axis(top * 0.82), 0.14), (axis(top * 0.6), 0.13)]
        for i, z in enumerate([top * 0.62, top * 0.78][:(2, 1, 1, 1)[k["variant"]]]):
            d = across * (1 if i == 0 else -1) * (1 if k["variant"] % 2 else -1)
            a = axis(z)
            elbow = a + d * rng.uniform(0.9, 1.2) + UP * 0.35
            tip = elbow + d * rng.uniform(0.15, 0.45) + UP * rng.uniform(0.8, height - z - 0.4)
            limb(mesh, rng, [a, elbow, tip], [0.3, 0.24, 0.18], 6, "break")
    else:
        v = k["variant"]
        zz = zs + [4.5, 5.5, 6.5, height - 0.5, height + 0.3]
        zz = rings([z for z in zz if z <= height + 0.3])

        def crook(z):
            """Each seed its own outline: straight, bowed, elbowed or wound."""
            f = max(z, 0) / height
            if v == 0:
                return Vector()
            if v == 1:
                return across * sin(pi * f) * 0.9
            if v == 2:
                return across * em.clamp((f - 0.45) / 0.18) * 1.15
            return across * sin(2.3 * pi * f) * 0.5

        spine = axis
        axis = lambda z: spine(z) + crook(z)
        limb(mesh, rng, [axis(z) + turned(z * 2.1, 0) * 0.06 for z in zz],
             [0.0 if i == len(zz) - 1 else RADIUS * (1.3 if z < 0.3 else max(1.05 - 0.9 * (z / height) ** 1.3, 0.14))
              for i, z in enumerate(zz)],
             9, twist=k["twist"] * (0.4 if hole else 2.0), flute=0.16, roots=0.8, hole=hole)
        if v in (0, 3):  # a second, shorter splinter beside the long one
            a = axis(height * 0.6)
            d = across * (-1 if v == 0 else 1)
            limb(mesh, rng, [a, a + d * 0.5 + UP * 0.8, a + d * 0.65 + UP * (2.6 if v == 0 else 1.7)],
                 [0.2, 0.15, 0.0 if v == 0 else 0.1], 6, "point" if v == 0 else "break")
        perches = [(axis(height * f), 0.21 - 0.09 * f) for f in (0.5, 0.7, 0.36, 0.83, 0.62, 0.43)]

    # Broken stubs and dead branches, turning round the trunk.
    turn = rng.uniform(0, 2 * pi)
    for i, (root, r) in enumerate(perches[:k["stubs"]]):
        turn += 2.4
        d = across * (1 if i % 2 else -1) * cos(rng.uniform(-0.6, 0.6)) + lean * sin(rng.uniform(-1.0, 1.0))
        d.normalize()
        if hole and d.dot(face) > 0.2 and root.z < HOLE + 1.2:  # not across the hollow
            d = (d - face * 2 * d.dot(face)).normalized()
        long = i < 3
        reach = rng.uniform(1.1, 1.8) if long else rng.uniform(0.45, 0.75)
        mid = root + d * reach * 0.68 + UP * rng.uniform(-0.25, 0.35)
        tip = mid + d * reach * 0.35 + UP * rng.uniform(0.25, 0.8) * (1 if habit != "spike" or i % 3 else -0.6)
        if long:
            limb(mesh, rng, [root, mid, tip], [r * 1.3, r * 0.85, 0.0], 5)
            twig = mid + d * 0.2 + UP * rng.uniform(0.45, 0.75) + across * rng.uniform(-0.2, 0.2)
            limb(mesh, rng, [mid, twig], [r * 0.65, 0.0], 3)
        else:
            limb(mesh, rng, [root, mid], [r * 1.3, r], 5, "break")
    return mesh
