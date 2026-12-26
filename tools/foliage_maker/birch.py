"""The seeded birch: single, twin and leaning, four seeds each.

A pale trunk that shows through the crown, thin pale limbs going up and out, and many
small clumps of hanging sprays with sky between them.
"""

import random
from math import cos, pi, radians, sin

from mathutils import Vector

from mesh import UP, Mesh, rolled, turned
from stem import Stem, dealer, share

HABITS = ("single", "twin", "lean")
TITLES = {"single": "single birch", "twin": "twin birch", "lean": "leaning birch"}
HEIGHT = 10.0
TRUNK = 0.235
CARDS = 228
GOLDEN = 2.39996


def knobs(habit, seed):
    rng = random.Random(f"birch:{habit}")
    dealt = dealer(rng, seed)
    return {
        "height": HEIGHT * dealt(0.97, 0.99, 1.0, 1.02),
        "clumps": dealt(13, 15, 16, 18),
        "bend": dealt(0.08, 0.25, 0.5, 0.75),
        "base": dealt(2.7, 3.1, 3.6, 4.3),
        "hang": dealt(0.5, 0.75, 0.95, 1.2),
        "radius": dealt(1.65, 1.9, 2.1, 2.3),
        # Where the crown is widest, 0 at its base and 1 at the top.
        "belly": dealt(0.2, 0.35, 0.5, 0.65),
    }


def _spray_clump(mesh, rng, centre, radius, count, hang, height):
    """Sprays hanging from a small dome: its cap faces out, its skirt falls."""
    spin = rng.uniform(0, 2 * pi)
    for i in range(count):
        f = (i + 0.5) / count  # 0 at the top of the clump
        a = spin + i * GOLDEN
        out = turned(a, 0)
        ring = radius * (0.25 + 0.75 * min(f * 1.7, 1.0)) * rng.uniform(0.7, 1.05)
        root = centre + out * ring * 0.6 + UP * radius * (0.75 - 1.1 * f)
        fall = 0.25 + 1.5 * f
        d = (out * rng.uniform(0.6, 1.0) - UP * fall * (0.5 + 0.6 * hang)
             + turned(a + pi / 2, 0) * rng.uniform(-0.5, 0.5)).normalized()
        size = rng.uniform(0.95, 1.2) * (0.72 + 0.28 * radius) * (0.8 + 0.3 * hang * f)
        layer = 1 if i % 3 == 0 else 0
        mesh.card(root - d * size * 0.15, d * size, rolled(d, rng.uniform(-0.7, 0.7)),
                  size * 0.95, size * 0.12, layer, centre - UP * 0.2, height)


def _crown(mesh, rng, k, stem, base, top, radius, clumps, side=None):
    """Limbs up one stem. Returns the clumps: (centre, radius). `side` pushes the crown over."""
    plan, turn = [], rng.uniform(0, 2 * pi)
    span = top - 0.9 - base
    for i in range(clumps):
        f = (i + 0.5 + rng.uniform(-0.3, 0.3)) / clumps
        z = base + span * f
        turn += GOLDEN
        belly = k["belly"]
        g = (f - belly) / (1 - belly + 0.15) if f > belly else (belly - f) / (belly + 0.45)
        reach = radius * max(1 - g * g, 0.12) ** 0.5 * rng.uniform(0.7, 1.12)
        a = turn + rng.uniform(-0.3, 0.3)
        end = stem.at(z) + turned(a, 0) * reach
        if side is not None:
            end += side * (1 - abs(f - 0.4))
        size = (0.62 + 0.2 * (1 - f)) * rng.uniform(0.85, 1.15)
        root = stem.at(max(z - reach * 0.75, base * 0.72))
        mid = root.lerp(end, 0.55) + UP * 0.3 + turned(a + pi / 2, 0) * rng.uniform(-0.25, 0.25)
        mesh.tube([root, mid, end + UP * size * 0.4],
                  [stem.radius(root.z) * 0.55, stem.radius(root.z) * 0.32 + 0.02, 0.0], 4, mesh.height)
        twig = mid + turned(a + rng.choice((-1, 1)) * 1.3, rng.uniform(0.1, 0.6)) * reach * 0.5
        mesh.tube([mid, twig], [0.04, 0.0], 3, mesh.height)
        plan.append((end + UP * 0.1, size))
        # A bare pale tip past the leaves, so the branching reads from outside.
        out = (end - mid).normalized()
        mesh.tube([mid.lerp(end, 0.6), end + out * size * 0.75 + UP * size * 0.55], [0.045, 0.0], 3, mesh.height)
    tip = stem.at(top - 0.75)
    plan.append((tip, 0.68))
    plan.append((stem.at(top - 1.9) + turned(turn + 2.0, 0) * 0.55, 0.75))
    return plan


def build(habit, seed, spans):
    """One variant: `habit` in HABITS, `seed` 0 to 3. Same arguments, same mesh."""
    rng = random.Random(f"birch:{habit}:{seed}")
    k = knobs(habit, seed)
    mesh = Mesh(spans)
    height = mesh.height = k["height"]
    radius, base, hang = k["radius"], k["base"], k["hang"]
    spin = rng.uniform(-0.5, 0.5)
    side = turned(spin + rng.choice((0, pi)), 0)  # mostly left or right in the front view
    stems, clumps = [], []
    if habit == "single":
        stem = Stem(rng, height, TRUNK, turned(rng.uniform(0, 2 * pi), 0) * k["bend"] * 0.6, k["bend"])
        stem.build(mesh, height, segments=9)
        stems.append(stem)
        clumps = _crown(mesh, rng, k, stem, base, height, radius, k["clumps"])
    elif habit == "twin":
        apart = 0.75 + k["bend"] * 0.9
        short = rng.uniform(0.76, 0.88)
        for sign, tall, thick, n in ((-1, 1.0, TRUNK * 0.95, k["clumps"] * 3 // 5),
                                     (1, short, TRUNK * 0.8, k["clumps"] * 2 // 5)):
            stem = Stem(rng, height * tall, thick, side * sign * apart * (1.0 if sign < 0 else 1.25),
                        k["bend"] * 0.5, side * sign * 0.2)
            stem.build(mesh, height, segments=8)
            stems.append(stem)
            clumps += _crown(mesh, rng, k, stem, base * (1.0 if sign < 0 else 0.85), height * tall,
                             radius * 0.74, n, side * sign * 0.35)
    else:
        over = 1.4 + k["bend"] * 1.6
        stem = Stem(rng, height, TRUNK * 1.05, side * over, -k["bend"] * 0.5, -side * over * 0.55)
        stem.build(mesh, height, segments=9)
        stems.append(stem)
        clumps = _crown(mesh, rng, k, stem, base + 0.4, height, radius * 0.85, k["clumps"] - 4)
        # The side crown: one big limb going back against the lean.
        z = base - 0.7
        root = stem.at(z)
        end = root - side * (radius * 1.05 + 0.5) + UP * (1.5 + rng.uniform(0, 0.8))
        mid = root.lerp(end, 0.5) + UP * 0.55
        mesh.tube([root, mid, end], [stem.radius(z) * 0.7, stem.radius(z) * 0.45, 0.0], 5, height)
        for p, s in ((end, 0.95), (mid + UP * 0.45, 0.8), (end - side * 0.3 - UP * 0.75, 0.65),
                     (root.lerp(end, 0.75) + UP * 1.0 + turned(spin + pi / 2, 0) * 0.5, 0.75)):
            clumps.append((p, s))
    # Dead stubs on the bare trunk.
    for i in range(5):
        stem = stems[i % len(stems)]
        z = 1.2 + (base - 1.0) * (i + rng.random() * 0.6) / 5
        d = turned(rng.uniform(0, 2 * pi), rng.uniform(0.2, 0.8))
        mesh.tube([stem.at(z), stem.at(z) + d * rng.uniform(0.3, 0.7)], [0.06, 0.0], 3, height)

    counts = share(CARDS, [s ** 2 for _, s in clumps], 6)
    for (centre, size), count in zip(clumps, counts):
        _spray_clump(mesh, rng, centre, size * 0.98, count, hang, height)
    floor = base * 0.72
    for i, p in enumerate(mesh.co):
        if mesh.layer[i] != 2 and p.z < floor:
            p.z = floor - (floor - p.z) * 0.25

    lo, hi = min(c.z for c, _ in clumps), height

    def radius_at(z):
        f = min(max((z - lo) / (hi - lo), 0), 1)
        return radius * max(1 - (1.5 * f - 0.6) ** 2, 0.15) ** 0.5 + 0.6

    mesh.occlude(radius_at, height)
    for i, p in enumerate(mesh.co):
        if mesh.layer[i] == 2:  # the trunk stays pale; its foot is dark
            foot = min(max((p.z - 0.3) / 1.0, 0.0), 1.0)
            mesh.ao[i] = max(mesh.ao[i], 0.9) * (0.4 + 0.6 * foot)
        else:  # airy leaves shade each other less than needles do
            mesh.ao[i] = 1 - (1 - mesh.ao[i]) * 0.75
    mesh.knobs = k
    return mesh
