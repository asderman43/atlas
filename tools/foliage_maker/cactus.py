"""The cactus: a ribbed green column. Single, candelabra, or a cluster of three; four seeds each."""

import random
from math import cos, pi, sin

from mathutils import Vector

import extra_mesh as em
import extra_tex as tx
from mesh import UP, turned

NAME = "cactus"
HABITS = ("single", "candelabra", "cluster")
TITLES = {"single": "single column", "candelabra": "candelabra", "cluster": "cluster of 3"}
HEIGHT = 3.6
RADIUS = 0.34
BUDGET = 600
VIEW = 4.4


def knobs(habit, seed):
    rng = random.Random(f"cactus:{habit}")

    def dealt(*hand):
        hand = list(hand)
        rng.shuffle(hand)
        return hand[seed % 4]

    k = {"ribs": dealt(6, 7, 7, 8), "height": HEIGHT * dealt(0.95, 0.98, 1.0, 1.0),
         "flowers": dealt(0, 0, 2, 4), "fat": dealt(0.88, 1.0, 1.08, 1.18), "variant": seed % 4}
    k["arms"] = {"single": (0, 1, 1, 0), "candelabra": (2, 3, 2, 3), "cluster": (0, 0, 0, 0)}[habit][seed % 4]
    return k


def _sway(p):
    return 0.0


def column(mesh, points, radii, ribs, pinch=(), dome=(0.55, 0.9, 1.0)):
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
    em.grid(mesh, rows, uvs, aos, tx.CACTUS_SKIN, _sway)
    return points[-1], d


def body(mesh, rng, base, lean, height, r, ribs, waist=True):
    """An upright column from the ground; returns (axis function, apex, direction)."""
    tall = height - r * 1.15

    def axis(z):
        f = max(z, 0) / tall
        return base + lean * f * f + UP * z

    zs = [-0.15, tall * 0.28, tall * 0.55, tall * 0.68, tall]
    radii = [r * 0.82, r * 0.98, r * 1.05, r * 1.05, r * 0.94]
    apex, d = column(mesh, [axis(z) for z in zs], radii, ribs, dome=(0.6, 0.92, 1.0), pinch=(3,) if waist else ())
    return axis, apex, d


def arm(mesh, root, out, reach, rise, r, ribs):
    """Out from the trunk, round an elbow, then straight up."""
    bend = 0.42
    pts = [root,
           root + out * (reach - bend) + UP * 0.02,
           root + out * (reach - bend * 0.15) + UP * bend * 0.45,
           root + out * reach * 1.02 + UP * (bend + rise * 0.45),
           root + out * reach * 0.98 + UP * (bend + rise)]
    return column(mesh, pts, [r * 0.75, r * 0.85, r * 0.98, r * 1.1, r * 0.94], ribs, dome=(0.7, 1.0))


def build(habit, seed):
    rng = random.Random(f"cactus:{habit}:{seed}")
    k = knobs(habit, seed)
    mesh = em.new()
    ribs, height, r, v = k["ribs"], k["height"], RADIUS * k["fat"], k["variant"]
    crowns = []
    side = rng.choice((-1, 1))
    if habit == "cluster":
        spin = rng.uniform(-0.5, 0.5)
        tall = (0.74, 0.86, 0.64, 0.95)[v]
        parts = [(Vector((0, 0.1, 0)), Vector((rng.uniform(-0.2, 0.2), 0, 0)), tall, 1.05),
                 (turned(spin, 0) * r * 2.0 * side, turned(spin, 0) * side * (0.25, 0.55, 0.4, 0.15)[v],
                  tall * (0.66, 0.55, 0.85, 0.5)[v], 0.92 if v != 2 else 1.25),
                 (turned(spin + pi + 0.6, 0) * r * 2.1 * side,
                  turned(spin + pi + 0.6, 0) * side * (0.4, 0.2, 0.6, 0.35)[v],
                  tall * (0.46, 0.38, 0.55, 0.3)[v], 0.95)]
        for base, lean, f, fat in parts:
            _, apex, d = body(mesh, rng, base, lean, height * f, r * fat, 6, waist=f > 0.6)
            crowns.append((apex, d, r * fat))
    else:
        main = r * (1.12 if habit == "single" else 1.0)
        lean = turned(rng.choice((0, pi)) + rng.uniform(-0.4, 0.4), 0) * rng.uniform(0.04, 0.22)
        tall = height if habit == "single" else height * (0.97, 1.0, 0.94, 0.98)[v]
        axis, apex, d = body(mesh, rng, Vector(), lean, tall, main, ribs)
        crowns.append((apex, d, main))
        if habit == "single":
            if k["arms"]:
                z = height * (0.3, 0.5)[v % 2]
                a, da = arm(mesh, axis(z), Vector((side, -0.15, 0)).normalized(), 0.8,
                            height * (0.18, 0.12)[v % 2], main * 0.7, 5)
                crowns.append((a, da, main * 0.7))
            elif v == 3:  # a young pup at the foot
                _, a, da = body(mesh, rng, Vector((side * main * 1.7, -0.15, 0)),
                                Vector((side * 0.15, 0, 0)), 1.0, main * 0.62, 6, waist=False)
                crowns.append((a, da, main * 0.62))
        else:
            # (height on trunk, side, forward, reach, top as a share of the whole)
            plans = [[(0.42, 1, 0.0, 0.88, 0.86), (0.42, -1, 0.0, 0.88, 0.86)],
                     [(0.3, 1, 0.1, 0.9, 0.68), (0.46, -1, 0.0, 0.85, 0.92), (0.55, 0.2, -1, 0.7, 0.82)],
                     [(0.24, 1, 0.0, 0.92, 0.55), (0.5, -1, -0.1, 0.8, 1.0)],
                     [(0.36, 1, -0.2, 0.95, 0.9), (0.36, -1, -0.2, 0.95, 0.74), (0.5, 0.1, 1, 0.75, 0.8)]][v]
            for f, sx, sy, reach, top in plans:
                z = height * f
                thick = main * 0.68
                rise = max(height * top - z - 0.42 - thick * 1.15, 0.25)
                a, da = arm(mesh, axis(z), Vector((sx * side, sy, 0)).normalized(), reach, rise, thick, 5)
                crowns.append((a, da, thick))
    for i in range(k["flowers"]):
        apex, d, radius = crowns[i % len(crowns)]
        if i < len(crowns):
            at, n = apex - d * radius * 0.25, (d + Vector((0, -0.45, 0))).normalized()
        else:  # a second bloom on the shoulder
            n = (d * 0.7 + turned(rng.uniform(-2.6, -0.5), 0)).normalized()
            at = apex - d * radius * 0.6 + n * radius * 0.65
        size = radius * rng.uniform(0.75, 0.95)
        em.star(mesh, at, n, size, 10, 0.04, tx.CACTUS_BLOOM, 0.0, cup=size * 0.55, notch=0.62)
        em.star(mesh, at + n * size * 0.22, n, size * 0.3, 5, size * 0.3, tx.CACTUS_BLOOM, 0.0)
    return mesh
