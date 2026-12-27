"""The cactus: a ribbed green column. Single, candelabra, or a cluster; four seeds each."""

import random
from math import cos, pi, sin

from mathutils import Vector

import extra_mesh as em
import extra_tex as tx
from mesh import UP, turned

NAME = "cactus"
HABITS = ("single", "candelabra", "cluster")
TITLES = {"single": "single column", "candelabra": "candelabra", "cluster": "cluster"}
HEIGHT = 3.6
RADIUS = 0.34
BUDGET = 600
VIEW = 4.4


# Which skin and bloom each variant wears: green, blue-green or olive.
SKINS = {"single": (tx.CACTUS_SKIN, tx.CACTUS_BLUE, tx.CACTUS_SKIN, tx.CACTUS_OLIVE),
         "candelabra": (tx.CACTUS_OLIVE, tx.CACTUS_SKIN, tx.CACTUS_BLUE, tx.CACTUS_SKIN),
         "cluster": (tx.CACTUS_BLUE, tx.CACTUS_OLIVE, tx.CACTUS_SKIN, tx.CACTUS_BLUE)}
BLOOMS = {"single": (tx.CACTUS_BLOOM, tx.BLOOM_YELLOW, tx.BLOOM_WHITE, tx.CACTUS_BLOOM),
          "candelabra": (tx.BLOOM_WHITE, tx.CACTUS_BLOOM, tx.BLOOM_YELLOW, tx.CACTUS_BLOOM),
          "cluster": (tx.BLOOM_YELLOW, tx.CACTUS_BLOOM, tx.BLOOM_YELLOW, tx.BLOOM_WHITE)}
# Thickness up a trunk, at five heights: straight, club-headed, bottle-footed, waisted.
PROFILES = {"straight": (0.82, 0.98, 1.05, 1.05, 0.94), "club": (0.66, 0.72, 0.92, 1.3, 1.2),
            "bottle": (1.12, 1.36, 1.08, 0.82, 0.76), "waisted": (0.95, 1.14, 0.78, 1.14, 1.0)}
SHAPES = {"single": ("club", "straight", "bottle", "waisted"),
          "candelabra": ("straight", "bottle", "straight", "club")}


def knobs(habit, seed):
    rng = random.Random(f"cactus:{habit}")

    def dealt(*hand):
        hand = list(hand)
        rng.shuffle(hand)
        return hand[seed % 4]

    k = {"ribs": dealt(6, 7, 7, 8), "height": HEIGHT * dealt(0.95, 0.98, 1.0, 1.0),
         "flowers": dealt(0, 0, 2, 4), "fat": dealt(0.88, 1.0, 1.08, 1.18), "variant": seed % 4}
    k["arms"] = {"single": (0, 1, 1, 0), "candelabra": (2, 3, 2, 3), "cluster": (0, 0, 0, 0)}[habit][seed % 4]
    if habit == "cluster":
        k["flowers"] = (3, 2, 0, 4)[seed % 4]
    k["skin"], k["bloom"] = SKINS[habit][seed % 4], BLOOMS[habit][seed % 4]
    return k


def _sway(p):
    return 0.0


def column(mesh, points, radii, ribs, skin, pinch=(), dome=(0.55, 0.9, 1.0)):
    """A ribbed sweep with a domed top; returns the apex and the way it points."""
    d = (points[-1] - points[-2]).normalized()
    top, r = points[-1], radii[-1]
    for f in dome:
        points = points + [top + d * r * 1.15 * sin(f * pi / 2)]
        radii = radii + [r * cos(f * pi / 2)]
    frames = em.frames(points)
    sides = ribs * 2
    rows, uvs, aos, run = [], [], [], 0.0
    for i, (p, radius) in enumerate(zip(points, radii)):
        if i:
            run += (p - points[i - 1]).length
        radius *= 0.86 if i in pinch else 1.0
        rows.append(em.ring(p, frames[i], max(radius, 0.0), sides, lambda s: 1.2 if s % 2 else 0.82))
        uvs.append([(s / 2, run / 1.3) for s in range(sides + 1)])
        low = em.clamp(0.62 + 0.38 * p.z / 1.2, 0.62, 1.0)
        aos.append([low * (1.0 if s % 2 else 0.72) for s in range(sides + 1)])
    em.grid(mesh, rows, uvs, aos, skin, _sway)
    return points[-1], d


def body(mesh, rng, base, lean, height, r, ribs, skin, shape="straight", waist=True, bow=Vector((0, 0, 0))):
    """An upright column from the ground; returns (axis function, apex, direction)."""
    profile = PROFILES[shape]
    tall = height - r * profile[-1] * 1.15

    def axis(z):
        f = max(z, 0) / tall
        return base + lean * f * f + bow * sin(pi * f) + UP * z

    zs = [-0.15, tall * 0.28, tall * 0.55, tall * 0.72, tall]
    apex, d = column(mesh, [axis(z) for z in zs], [r * p for p in profile], ribs, skin,
                     dome=(0.6, 0.92, 1.0), pinch=(2,) if waist else ())
    return axis, apex, d


def barrel(mesh, base, r, ribs, skin):
    """A squat ribbed ball; returns (apex, direction)."""
    zs = [-0.1, r * 0.3, r * 0.75, r * 1.15]
    return column(mesh, [base + UP * z for z in zs], [r * 0.86, r * 1.1, r * 1.1, r * 0.9], ribs, skin,
                  dome=(0.5, 0.85, 1.0))


def arm(mesh, root, out, reach, rise, r, ribs, skin, sag=0.0):
    """Out from the trunk, round an elbow, then straight up. `sag` dips the elbow first."""
    bend = 0.42
    pts = [root,
           root + out * (reach - bend) + UP * (0.02 - sag),
           root + out * (reach - bend * 0.15) + UP * (bend * 0.45 - sag),
           root + out * reach * 1.02 + UP * (bend + rise * 0.45),
           root + out * reach * 0.98 + UP * (bend + rise)]
    return column(mesh, pts, [r * 0.75, r * 0.85, r * 0.98, r * 1.1, r * 0.94], ribs, skin, dome=(0.7, 1.0))


def build(habit, seed):
    rng = random.Random(f"cactus:{habit}:{seed}")
    k = knobs(habit, seed)
    mesh = em.new()
    ribs, height, r, v, skin = k["ribs"], k["height"], RADIUS * k["fat"], k["variant"], k["skin"]
    crowns = []
    side = rng.choice((-1, 1))
    if habit == "cluster":
        cluster(mesh, rng, v, height, r, side, skin, crowns)
    else:
        main = r * (1.12 if habit == "single" else 1.0)
        lean = turned(rng.choice((0, pi)) + rng.uniform(-0.4, 0.4), 0) * rng.uniform(0.04, 0.22)
        tall = height if habit == "single" else height * (0.97, 1.0, 0.94, 0.98)[v]
        bow = Vector()
        if habit == "single" and v == 2:  # an S lean
            lean, bow = Vector((side * 0.55, 0, 0)), Vector((-side * 0.4, 0, 0))
        if habit == "single" and v == 3:
            lean = Vector((-side * 0.6, 0, 0))
        axis, apex, d = body(mesh, rng, Vector(), lean, tall, main, ribs, skin, SHAPES[habit][v], bow=bow)
        crowns.append((apex, d, main * PROFILES[SHAPES[habit][v]][-1]))
        if habit == "single":
            if v == 1:
                a, da = arm(mesh, axis(height * 0.42), Vector((side, -0.15, 0)).normalized(), 0.95,
                            height * 0.2, main * 0.72, 5, skin, sag=0.35)
                crowns.append((a, da, main * 0.72))
            elif v == 2:
                a, da = arm(mesh, axis(height * 0.55), Vector((-side * 0.4, -1, 0)).normalized(), 0.75,
                            height * 0.08, main * 0.62, 5, skin)
                crowns.append((a, da, main * 0.62))
            elif v == 3:  # two young pups at the foot
                for x, y, h, t in ((1.9, -0.3, 1.25, 0.68), (-1.6, -0.9, 0.7, 0.55)):
                    _, a, da = body(mesh, rng, Vector((side * main * x, main * y, 0)),
                                    Vector((side * 0.18 * x / 1.9, 0, 0)), h, main * t, 5, skin, waist=False)
                    crowns.append((a, da, main * t))
        else:
            # (height on trunk, side, forward, reach, top as a share of the whole, sag)
            plans = [[(0.5, 1, 0.0, 1.0, 0.74, 0.0), (0.34, -1, 0.0, 0.82, 0.62, 0.0)],
                     [(0.3, 1, 0.1, 0.9, 0.68, 0.0), (0.46, -1, 0.0, 0.85, 0.92, 0.0), (0.55, 0.2, -1, 0.7, 0.82, 0.0)],
                     [(0.3, 1, 0.0, 1.15, 0.55, 0.55), (0.5, -1, -0.1, 0.75, 1.0, 0.0)],
                     [(0.36, 1, -0.2, 0.95, 0.9, 0.0), (0.36, -1, -0.2, 0.95, 0.74, 0.0),
                      (0.5, 0.1, 1, 0.75, 0.8, 0.0)]][v]
            for f, sx, sy, reach, top, sag in plans:
                z = height * f
                thick = main * 0.68
                rise = max(height * top - z - 0.42 - thick * 1.15, 0.25)
                a, da = arm(mesh, axis(z), Vector((sx * side, sy, 0)).normalized(), reach, rise, thick, 5, skin, sag)
                crowns.append((a, da, thick))
    for i in range(k["flowers"]):
        apex, d, radius = crowns[i % len(crowns)]
        if i < len(crowns):
            at, n = apex - d * radius * 0.25, (d + Vector((0, -0.45, 0))).normalized()
        else:  # a second bloom on the shoulder
            n = (d * 0.7 + turned(rng.uniform(-2.6, -0.5), 0)).normalized()
            at = apex - d * radius * 0.6 + n * radius * 0.65
        size = radius * rng.uniform(0.75, 0.95)
        em.star(mesh, at, n, size, 10, 0.04, k["bloom"], 0.0, cup=size * 0.55, notch=0.62)
        em.star(mesh, at + n * size * 0.22, n, size * 0.3, 5, size * 0.3, k["bloom"], 0.0)
    return mesh


def cluster(mesh, rng, v, height, r, side, skin, crowns):
    """Four clumps: columns and a barrel, a tight fan, one tall between barrels, a row of organ pipes."""
    # Columns as (x, y, lean, height share, thickness); barrels as (x, y, radius).
    columns, barrels = [
        ([(0.0, 0.3, -0.1, 0.74, 1.0), (0.75, 0.1, 0.3, 0.5, 0.85)], [(-0.7, -0.25, 0.44)]),
        ([(0.0, 0.2, 0.0, 0.86, 1.0), (0.4, 0.0, 0.9, 0.66, 0.85), (-0.4, 0.0, -0.95, 0.6, 0.85)],
         []),
        ([(0.1, 0.35, 0.15, 0.98, 1.15)], [(-0.68, -0.15, 0.56), (0.68, -0.35, 0.4)]),
        ([(-0.82, 0.1, -0.2, 0.55, 0.72), (-0.27, 0.0, -0.06, 0.92, 0.72), (0.27, 0.15, 0.08, 0.72, 0.72),
          (0.82, -0.05, 0.25, 0.4, 0.72)], []),
    ][v]
    for x, y, lean, share, fat in columns:
        _, apex, d = body(mesh, rng, Vector((x * side, y, 0)), Vector((lean * side, 0, 0)), height * share,
                          r * fat, 5 if v else 6, skin, waist=share > 0.6)
        crowns.append((apex, d, r * fat * 0.94))
    for x, y, size in barrels:
        apex, d = barrel(mesh, Vector((x * side, y, 0)), size, 6, skin)
        crowns.append((apex, d, size * 0.9))
