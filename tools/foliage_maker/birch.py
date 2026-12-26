"""The seeded birch: single, twin and leaning, four seeds each.

A tall slim crown of hanging sprays, dark toward the trunk and light outside, on a pale
trunk. Each of the twelve has its own outline, from the table SHAPES.
"""

import random
from math import cos, pi, sin

from mathutils import Vector

from mesh import UP, Mesh, rolled, turned
from stem import Stem, dealer, share

HABITS = ("single", "twin", "lean")
TITLES = {"single": "single birch", "twin": "twin birch", "lean": "leaning birch"}
HEIGHT = 10.0
TRUNK = 0.235
CARDS = 228
GOLDEN = 2.39996

# base: where the crown starts. radius: how far clumps reach. tiers: (from, to) shares of
# the crown that hold clumps. taper: reach at the crown's bottom, middle and top.
SHAPES = {
    "single": [
        dict(base=2.3, radius=1.05, clumps=17, bend=0.1, hang=1.0, taper=(0.8, 1.0, 0.55)),  # column
        dict(base=5.2, radius=1.75, clumps=12, bend=0.7, hang=0.7, taper=(0.55, 1.0, 0.7)),  # high head
        dict(base=2.6, radius=1.6, clumps=13, bend=0.3, hang=0.9, taper=(1.0, 0.95, 0.6),
             tiers=((0.0, 0.3), (0.62, 1.0))),  # two tiers, bare trunk between
        dict(base=2.7, radius=1.95, clumps=16, bend=0.15, hang=1.25, taper=(1.0, 0.6, 0.2)),  # cone
    ],
    "twin": [
        dict(base=3.6, radius=0.95, bend=0.15, hang=0.9, clumps=16, taper=(0.7, 1.0, 0.6),
             stems=((-0.3, 1.0), (0.4, 0.9))),  # tight pair
        dict(base=3.8, radius=1.25, bend=0.3, hang=1.1, clumps=15, taper=(0.9, 1.0, 0.45),
             stems=((-0.45, 1.0), (1.35, 0.62))),  # tall and short
        dict(base=4.0, radius=1.1, bend=0.2, hang=0.6, clumps=15, taper=(0.55, 1.0, 0.7),
             stems=((-1.45, 1.0), (1.45, 0.9))),  # wide V
        dict(base=4.6, radius=1.1, bend=0.35, hang=0.8, clumps=15, taper=(0.8, 1.0, 0.5),
             stems=((-1.0, 1.0), (1.05, 0.83)), fork=2.8),  # one foot, forked
    ],
    "lean": [
        dict(base=3.6, radius=1.3, clumps=12, bend=0.35, hang=0.9, taper=(0.7, 1.0, 0.6),
             over=2.0, counter=True),  # lean with a side crown
        dict(base=4.0, radius=1.35, clumps=15, bend=0.9, hang=1.5, taper=(0.55, 0.9, 1.0),
             over=2.4, arch=True),  # arched over, weeping
        dict(base=2.8, radius=1.35, clumps=15, bend=0.2, hang=0.75, taper=(0.75, 1.0, 0.5),
             over=1.0, wind=1.0),  # wind-swept, leaves on one side
        dict(base=4.8, radius=1.2, clumps=10, bend=1.0, hang=1.0, taper=(0.8, 1.0, 0.65),
             over=0.7, counter=True, low=True),  # crooked, with a low bough
    ],
}


def knobs(habit, seed):
    rng = random.Random(f"birch:{habit}")
    dealt = dealer(rng, seed)
    k = dict(SHAPES[habit][seed])
    k["height"] = HEIGHT * dealt(0.97, 0.99, 1.0, 1.02)
    return k


def _spray_clump(mesh, rng, centre, radius, count, hang, height, axis):
    """Sprays hanging from a tall dome: its cap faces out, its skirt falls.

    Every fourth spray hangs deeper in, toward `axis`, and is dark."""
    spin = rng.uniform(0, 2 * pi)
    for i in range(count):
        f = (i + 0.5) / count  # 0 at the top of the clump
        a = spin + i * GOLDEN
        out = turned(a, 0)
        ring = radius * (0.2 + 0.7 * min(f * 1.7, 1.0)) * rng.uniform(0.7, 1.15)
        root = centre + out * ring * 0.6 + UP * radius * (0.95 - 1.6 * f)
        fall = 0.35 + 1.6 * f
        d = (out * rng.uniform(0.5, 0.9) - UP * fall * (0.5 + 0.6 * hang)
             + turned(a + pi / 2, 0) * rng.uniform(-0.5, 0.5)).normalized()
        size = rng.uniform(0.85, 1.2) * (0.66 + 0.3 * radius) * (0.8 + 0.3 * hang * f)
        inner = i % 4 == 2
        if inner:
            root = root.lerp(Vector((axis.x, axis.y, root.z - 0.2)), 0.6)
        layer = 1 if i % 3 == 0 else 0
        first = len(mesh.co)
        mesh.card(root - d * size * 0.15, d * size, rolled(d, rng.uniform(-0.7, 0.7)),
                  size * 0.9, size * 0.12, layer, centre - UP * 0.2, height)
        if inner:
            for v in range(first, len(mesh.co)):
                mesh.shadow[v] *= 0.55


def _reach(taper, f):
    lo, mid, hi = taper
    return lo + (mid - lo) * f * 2 if f < 0.5 else mid + (hi - mid) * (f * 2 - 1)


def _crown(mesh, rng, k, stem, base, top, radius, clumps, side=None, wind=None):
    """Limbs up one stem. Returns the clumps: (centre, radius, axis). `side` pushes it over."""
    plan, turn = [], rng.uniform(0, 2 * pi)
    span = top - 0.8 - base
    tiers = k.get("tiers", ((0.0, 1.0),))
    used = sum(b - a for a, b in tiers)
    for i in range(clumps):
        f = (i + 0.5 + rng.uniform(-0.3, 0.3)) / clumps
        left = f * used
        for a, b in tiers:  # skip the bare bands
            if left <= b - a:
                f = a + left
                break
            left -= b - a
        z = base + span * f
        turn += GOLDEN
        reach = radius * _reach(k["taper"], f) * rng.uniform(0.55, 1.2)
        a = turn + rng.uniform(-0.3, 0.3)
        d = turned(a, 0)
        if wind is not None:
            d = (d * 0.55 + wind).normalized()
        end = stem.at(z) + d * reach
        if side is not None:
            end += side * (1 - abs(f - 0.4))
        size = (0.56 + 0.22 * (1 - f)) * rng.uniform(0.8, 1.2) * (0.75 + 0.25 * min(radius, 1.6))
        end.z = min(end.z, top - size * 1.25)
        root = stem.at(max(z - reach * 0.9, base * 0.72))
        mid = root.lerp(end, 0.55) + UP * 0.3 + turned(a + pi / 2, 0) * rng.uniform(-0.25, 0.25)
        mesh.tube([root, mid, end],
                  [stem.radius(root.z) * 0.55, stem.radius(root.z) * 0.32 + 0.02, 0.0], 4, mesh.height)
        plan.append((end + UP * 0.1, size, stem.at(end.z)))
    plan.append((stem.at(top - 0.45), 0.55, stem.at(top - 0.45)))
    plan.append((stem.at(top - 1.6) + turned(turn + 2.0, 0) * 0.35, 0.68, stem.at(top - 1.6)))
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
    across = turned(spin + pi / 2, 0)
    stems, clumps = [], []
    if habit == "single":
        stem = Stem(rng, height, TRUNK, turned(rng.uniform(0, 2 * pi), 0) * k["bend"] * 0.6, k["bend"])
        stem.build(mesh, height, segments=9)
        stems.append(stem)
        clumps = _crown(mesh, rng, k, stem, base, height, radius, k["clumps"])
    elif habit == "twin":
        fork = k.get("fork", 0.0)
        foot = Stem(rng, height, TRUNK * 1.25, Vector(), 0.1)
        if fork:
            foot.build(mesh, height, segments=4, end=fork)
        total = sum(t for _, t in k["stems"])
        for (apart, tall), thick in zip(k["stems"], (0.95, 0.78)):
            start = foot.at(fork) if fork else side * (0.2 if apart > 0 else -0.2)
            top = height * tall
            if fork:  # an arm: out fast, then up
                pts = [start, start + side * apart * 0.6 + UP * 1.1]
                for j in range(1, 5):
                    z = fork + 1.1 + (top - fork - 1.1) * j / 4
                    pts.append(foot.at(fork) * 0.5 + side * apart * (0.6 + 0.12 * j) + UP * z)
                mesh.tube(pts[:-1], [TRUNK * thick * r for r in (0.9, 0.72, 0.6, 0.45, 0.0)], 7, height)
                stem = _Arm(pts, TRUNK * thick * 0.8)
            else:
                stem = Stem(rng, top, TRUNK * thick, side * apart, k["bend"] * 0.5, start)
                stem.build(mesh, height, segments=8)
            stems.append(stem)
            clumps += _crown(mesh, rng, k, stem, max(base * (1.0 if tall > 0.8 else 0.6), fork + 0.8), top,
                             radius, max(round(k["clumps"] * tall / total), 5), side * (0.2 if apart > 0 else -0.2))
    else:
        over = k["over"]
        if k.get("arch"):  # rises, then the top droops sideways
            stem = Stem(rng, height, TRUNK * 1.05, side * over * 1.15, 0.0, -side * over * 0.55)
        else:
            stem = Stem(rng, height, TRUNK * 1.05, side * over, k["bend"] * 0.7, -side * over * 0.5)
        stem.build(mesh, height, segments=9)
        stems.append(stem)
        wind = side * k["wind"] if "wind" in k else None
        clumps = _crown(mesh, rng, k, stem, base, height, radius, k["clumps"], wind=wind)
        if k.get("arch"):
            for i in range(3):  # weeping streamers past the top
                end = stem.at(height - 0.6) + side * (0.5 + 0.45 * i) + across * (i - 1) * 0.4 - UP * (0.5 + 0.7 * i)
                mesh.tube([stem.at(height - 1.6), stem.at(height - 0.6) + side * 0.4 * (i + 1) * 0.6, end],
                          [0.08, 0.05, 0.0], 4, height)
                clumps.append((end, 0.6, end - side))
        if k.get("counter"):  # one big limb going back against the lean
            low = k.get("low", False)
            z = 2.4 if low else base - 0.5
            root = stem.at(z)
            end = root - side * (1.9 if low else 2.1) + UP * (0.9 if low else 1.8)
            mid = root.lerp(end, 0.5) + UP * 0.55
            mesh.tube([root, mid, end], [stem.radius(z) * 0.7, stem.radius(z) * 0.45, 0.0], 5, height)
            for p, s in ((end, 0.9), (mid + UP * 0.45, 0.72), (end - side * 0.25 - UP * 0.75, 0.55),
                         (root.lerp(end, 0.75) + UP * 0.95 + across * 0.35, 0.65)):
                clumps.append((p, s, mid))
    # Snapped dark stubs on the bare trunk.
    for i in range(4):
        stem = stems[i % len(stems)]
        z = 1.2 + max(base - 1.6, 0.6) * (i + rng.random() * 0.6) / 4
        d = turned(rng.uniform(0, 2 * pi), rng.uniform(0.2, 0.7))
        first = len(mesh.co)
        mesh.tube([stem.at(z), stem.at(z) + d * rng.uniform(0.3, 0.5)], [0.07, 0.0], 3, height)
        for v in range(first, len(mesh.co)):
            mesh.shadow[v] = 0.45

    counts = share(CARDS, [s ** 2 for _, s, _ in clumps], 6)
    for (centre, size, axis), count in zip(clumps, counts):
        _spray_clump(mesh, rng, centre, size * 0.98, count, hang, height, axis)
    floor = min(base, 3.2) * 0.62
    for i, p in enumerate(mesh.co):
        if mesh.layer[i] != 2 and p.z < floor:
            p.z = floor - (floor - p.z) * 0.25
        p.z = min(p.z, height)

    # Depth: how far out of its own clump's trunk a leaf is, taken before occlude.
    depth = []
    for p in mesh.co:
        near = min(Vector((p.x - q.x, p.y - q.y)).length for q in (s.at(p.z) for s in stems))
        depth.append(min(near / max(radius * 1.25, 1.0), 1.0))

    mesh.occlude(lambda z: radius + 0.5, height)
    for i, p in enumerate(mesh.co):
        if mesh.layer[i] == 2:  # the trunk stays pale; its foot and the stubs are dark
            foot = min(max((p.z - 0.3) / 1.0, 0.0), 1.0)
            mesh.ao[i] = max(mesh.ao[i], 0.9) * (0.4 + 0.6 * foot) if mesh.shadow[i] > 0.5 else 0.3
        else:
            high = min(max((p.z - floor) / (height - floor), 0.0), 1.0)
            tone = (0.34 + 0.68 * depth[i] + 0.12 * high) * mesh.shadow[i]
            mesh.ao[i] = min(max(tone * (0.55 + 0.45 * mesh.ao[i]) * 1.06, 0.3), 1.0)
    mesh.knobs = k
    return mesh


class _Arm:
    """A forked stem along `points`, answering like a Stem."""

    def __init__(self, points, radius):
        self.points, self.r0 = points, radius

    def at(self, z):
        pts = self.points
        for a, b in zip(pts, pts[1:]):
            if z <= b.z:
                return a.lerp(b, min(max((z - a.z) / max(b.z - a.z, 1e-3), 0.0), 1.0))
        return pts[-1].copy()

    def radius(self, z):
        f = min(max((z - self.points[0].z) / (self.points[-1].z - self.points[0].z), 0.0), 1.0)
        return self.r0 * (1 - f) ** 0.6 + 0.03
