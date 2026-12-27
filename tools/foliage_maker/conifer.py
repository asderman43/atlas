"""The seeded conifer: three habits, four seeds each.

Heights and widths are the plan's (docs/plans/graphics/art-plants.md). The seed picks the
knobs; knobs that should differ between the four seeds are dealt from a shuffled hand.
"""

import random
from math import pi, radians

from mathutils import Vector

import textures as tx
from mesh import UP, Mesh, rolled, turned

HABITS = ("spruce", "spire", "pine")
TITLES = {"spruce": "full spruce", "spire": "narrow spire", "pine": "open pine"}
HEIGHT = 13.0
TRUNK_RADIUS = 0.35
CARDS = 240
GOLDEN = 2.39996


def knobs(habit, seed):
    rng = random.Random(f"conifer:{habit}")

    def dealt(*hand):
        hand = list(hand)
        rng.shuffle(hand)
        return hand[seed % 4]

    k = {
        "height": HEIGHT * dealt(0.97, 0.99, 1.0, 1.025),
        "whorls": dealt(8, 9, 10, 11),
        "boughs": dealt(4, 5, 5, 6),
        "droop": radians(dealt(11, 20, 30, 40)),
        "forked": dealt(False, False, False, True),
        "lean": dealt(0.0, 0.15, 0.3, 0.5),
        # How unlike its neighbours a whorl is: deep saw teeth or an even cone.
        "tiers": dealt(0.05, 0.14, 0.24, 0.34),
    }
    if habit == "spruce":
        k.update(radius=dealt(1.6, 1.85, 2.05, 2.25), bare=dealt(1.0, 1.4, 2.0, 2.6))
    elif habit == "spire":
        k.update(radius=dealt(0.85, 1.05, 1.3, 1.6), bare=dealt(1.0, 1.6, 2.3, 3.0),
                 whorls=dealt(8, 10, 11, 12), boughs=dealt(4, 4, 5, 6))
    else:
        k.update(radius=dealt(1.7, 2.1, 2.45, 2.75), bare=dealt(3.4, 4.4, 5.4, 6.4),
                 lean=dealt(0.15, 0.4, 0.65, 0.9), boughs=dealt(11, 14, 17, 20))
    return k


class Trunk:
    """A slightly bent, tapered pole; `at(z)` is its axis point."""

    def __init__(self, rng, height, lean):
        a = rng.uniform(0, 2 * pi)
        self.bend = turned(a, 0) * lean
        self.kink = turned(a + rng.uniform(1.5, 4.5), 0) * lean * 0.5
        self.height = height

    def at(self, z):
        f = max(z, 0) / self.height
        return self.bend * f * f + self.kink * 4 * f * (1 - f) * (1 - f) + UP * z

    def radius(self, z):
        f = min(max(z, 0) / self.height, 1)
        flare = 1 + 0.35 * max(1 - z / 0.8, 0)
        return TRUNK_RADIUS * flare * (1 - f) ** 0.8 + 0.035

    def build(self, mesh, top):
        zs = [-0.3, 0.6] + [0.6 + (top - 0.6) * i / 7 for i in range(1, 8)]
        radii = [self.radius(z) for z in zs[:-1]] + [0.0]
        mesh.tube([self.at(z) for z in zs], radii, 8, self.height)


def share(total, weights, least):
    """Deal `total` cards over boughs by weight, exactly."""
    spare = total - least * len(weights)
    raw = [spare * w / sum(weights) for w in weights]
    counts = [int(r) for r in raw]
    for i in sorted(range(len(raw)), key=lambda i: counts[i] - raw[i])[:spare - sum(counts)]:
        counts[i] += 1
    return [c + least for c in counts]


def clamp(v, lo, hi):
    return max(lo, min(v, hi))


def _bough_cards(mesh, rng, root, out_angle, length, droop, count, height, fat):
    """Needle sprays in a fan along one drooping limb. Returns the limb's three points."""
    out = turned(out_angle, 0)
    lift = -droop * 0.75

    def spine(t):
        # Falls from the trunk, then turns up at the tip.
        rise = length * (lift * t * 0.9 + droop * 0.42 * t * t)
        return root + out * length * t + UP * rise

    clump = root + out * length * 0.55 - UP * 0.35
    size = clamp(0.95 + 0.27 * length, 0.9, 1.75) * fat
    # The tip spray.
    tip_dir = (spine(1.0) - spine(0.7)).normalized()
    mesh.card(spine(1.0) - tip_dir * size * 0.82, tip_dir * size, rolled(tip_dir, rng.choice((-1, 1)) * rng.uniform(0.4, 0.8)),
              size * 0.85, size * 0.15, tx.BOUGH, clump, height)
    for i in range(count - 1):
        t = 0.12 + 0.7 * (i + 0.5) / (count - 1)
        side = 1 if i % 2 else -1
        d = turned(out_angle + side * rng.uniform(0.45, 1.15), lift * 0.6 - rng.uniform(0.0, 0.35))
        s = size * rng.uniform(0.82, 1.12)
        hang = i % 3 == 2
        roll = side * rng.uniform(1.0, 1.35) if hang else side * rng.uniform(0.45, 0.85)
        drop = UP * (-0.22 * s if hang else rng.uniform(-0.12, 0.18))
        layer = tx.TUFT if i % 4 == 1 else tx.BOUGH
        mesh.card(spine(t) + drop - d * s * 0.2, d * s, rolled(d, roll),
                  s * 0.9, s * 0.2, layer, clump, height)
    return [root, spine(0.55), spine(0.92)]


def _top(mesh, rng, trunk, tip_z, size, lean, height):
    """The sharp leader: crossed upright sprays and two small skirts below."""
    tip = trunk.at(tip_z) + lean
    base = trunk.at(tip_z - size) + lean * 0.3
    spin = rng.uniform(0, pi)
    for i in range(3):
        mesh.card(base, tip - base, turned(spin + i * pi / 3, 0), size * 0.55, 0.0,
                  tx.BOUGH, base, height)
    for level, (drop, reach, n) in enumerate(((0.85, 0.75, 4), (0.55, 0.55, 3))):
        root = base.lerp(tip, 1 - drop)
        for i in range(n):
            d = turned(spin + i * 2 * pi / n + level, rng.uniform(-0.45, -0.15))
            mesh.card(root - d * 0.1, d * size * reach, rolled(d, rng.choice((-1, 1)) * rng.uniform(0.45, 0.85)),
                      size * reach * 0.85, 0.12, tx.BOUGH, root - UP * 0.4, height)


TOP_CARDS = 10


def _fir(mesh, rng, k, habit):
    """Spruce and spire: whorls of drooping boughs."""
    height, bare, radius = k["height"], k["bare"], k["radius"]
    trunk = Trunk(rng, height, k["lean"] * 0.5)
    trunk.build(mesh, height - (2.3 if k["forked"] else 0.45))
    top_size = 1.9 if habit == "spruce" else 2.2
    crown_top = height - top_size * 0.75
    whorls, per = k["whorls"], k["boughs"]

    def radius_at(z):
        f = clamp((z - bare) / (height - bare), 0, 1)
        return radius * (1 - f) ** 0.85 + 0.45

    # One run of boughs is missing on one side: the sky gap. A second, small one higher up.
    gaps = [(rng.randrange(1, whorls // 2), rng.uniform(0, 2 * pi), 2),
            (rng.randrange(whorls // 2, whorls - 2), rng.uniform(0, 2 * pi), 1)]
    boughs, turn = [], rng.uniform(0, 2 * pi)
    step = (crown_top - bare - 0.5) / (whorls - 0.4)
    for w in range(whorls):
        z = bare + 0.75 + step * w + rng.uniform(-0.15, 0.15)
        turn += GOLDEN
        swell = (1 + k["tiers"] * (1 if w % 2 == 0 else -1)) * rng.uniform(0.9, 1.1)
        count = per if w < whorls * 0.7 else max(per - 1, 4)
        for i in range(count):
            a = turn + i * 2 * pi / count + rng.uniform(-0.22, 0.22)
            if any(w0 <= w < w0 + n and abs((a - g + pi) % (2 * pi) - pi) < (0.55 if habit == "spruce" else 0.75) for w0, g, n in gaps):
                continue
            zz = z + rng.uniform(-0.22, 0.22)
            length = max((radius_at(zz) - 0.15) * swell * rng.uniform(0.82, 1.14), 0.45)
            zz = max(zz, bare + 0.2 + length * k["droop"] * 0.75)
            boughs.append((zz, a, length))

    core = 26 if habit == "spruce" else 30
    forked = 12 if k["forked"] else 0
    counts = share(CARDS - TOP_CARDS - core - forked, [b[2] ** 1.3 for b in boughs], 2)
    for (z, a, length), count in zip(boughs, counts):
        droop = k["droop"] * rng.uniform(0.85, 1.15)
        line = _bough_cards(mesh, rng, trunk.at(z), a, length, droop, count, height,
                            1.12 if habit == "spruce" else 0.9)
        if len(boughs) <= 24:  # few enough to afford a bent limb
            mesh.tube(line, [trunk.radius(z) * 0.32, 0.045, 0.0], 3, height)
        else:
            mesh.tube([line[0], line[2]], [trunk.radius(z) * 0.3, 0.0], 3, height)
    # Dark sprays close to the trunk, so the heart of the crown is not see-through.
    for i in range(core):
        z = bare + 0.6 + (crown_top - bare - 0.6) * (i + 0.5) / core
        d = turned(i * GOLDEN * 1.3, rng.uniform(-0.7, -0.2))
        s = clamp(radius_at(z) * 0.62, 0.7, 1.55)
        mesh.card(trunk.at(z) + UP * 0.25, d * s, rolled(d, rng.uniform(-0.9, 0.9)), s, 0.1,
                  tx.TUFT, trunk.at(z - 0.3), height)

    if k["forked"]:
        side = turned(rng.uniform(-0.5, 0.5) + rng.choice((0, pi)), 0)
        _top(mesh, rng, trunk, height, top_size * 0.9, side * 0.55, height)
        z0 = height - 2.5
        lean = -side * 0.75
        mesh.tube([trunk.at(z0), trunk.at(height - 1.6) + lean * 0.7, trunk.at(height - 0.8) + lean],
                  [0.11, 0.06, 0.0], 4, height)
        base = trunk.at(height - 2.1) + lean * 0.55
        for i in range(12):
            t = i / 12
            d = turned(i * GOLDEN, rng.uniform(-0.3, 0.1)) if i > 2 else (UP + lean * 0.2).normalized()
            s = 1.0 - 0.35 * t if i > 2 else 1.4
            at = base + UP * t * 1.1 + lean * 0.35 * t if i > 2 else base + UP * 0.2
            mesh.card(at, d * s, rolled(d, rng.choice((-1, 1)) * rng.uniform(0.6, 1.3)), s * 0.7, 0.08,
                      tx.BOUGH, at - UP * 0.3, height)
    else:
        _top(mesh, rng, trunk, height, top_size, Vector((0, 0, 0)), height)
    # The skirt stays clear of the ground: what hangs under it is pressed up.
    floor = bare * 0.75
    for i, p in enumerate(mesh.co):
        if mesh.layer[i] != tx.BARK and p.z < floor:
            p.z = floor - (floor - p.z) * 0.2
    return radius_at


def _clump_cards(mesh, rng, centre, size, count, height):
    """A flattened round clump of crossing sprays."""
    spin = rng.uniform(0, 2 * pi)
    for i in range(count):
        a = spin + i * GOLDEN
        high = (i + 0.5) / count * 2 - 1
        offset = turned(a, 0) * size * (0.55 - 0.25 * abs(high)) + UP * size * high * 0.3
        d = turned(a + rng.uniform(-0.7, 0.7), rng.uniform(-0.35, 0.45))
        s = size * rng.uniform(0.95, 1.25)
        roll = rng.uniform(0.5, 1.3) * rng.choice((-1, 1))
        layer = tx.TUFT if i % 3 != 2 else tx.BOUGH
        mesh.card(centre + offset - d * s * 0.45, d * s, rolled(d, roll), s * 0.95, s * 0.12,
                  layer, centre - UP * 0.35, height)


def _pine(mesh, rng, k):
    """A high, open crown: bare limbs that end in round needle clumps."""
    height, bare, radius = k["height"], k["bare"], k["radius"]
    trunk = Trunk(rng, height, k["lean"])
    trunk.build(mesh, height - 0.9)
    limbs = k["boughs"]

    def radius_at(z):
        f = clamp((z - bare) / (height - bare), 0, 1)
        return radius * max(1 - (1.15 * f - 0.3) ** 2, 0.1) ** 0.5

    plan, turn = [], rng.uniform(0, 2 * pi)
    top = height - 1.7
    for i in range(limbs):
        f = i / (limbs - 1)
        z = bare + 0.35 + (top - bare - 0.35) * f + rng.uniform(-0.3, 0.3)
        turn += GOLDEN
        length = max((radius_at(z + 0.5) - 0.35) * rng.uniform(0.72, 1.15), 0.5)
        plan.append((z, turn + rng.uniform(-0.3, 0.3), length))

    crown_cards, forked = 34, 16 if k["forked"] else 0
    counts = share(CARDS - crown_cards - forked, [0.6 + b[2] for b in plan], 6)
    for (z, a, length), count in zip(plan, counts):
        root = trunk.at(z)
        lift = rng.uniform(-0.05, 0.35) + 0.5 * (z - bare) / (height - bare) - k["droop"] * 0.45
        d = turned(a, lift)
        mid = root + d * length * 0.55 - UP * 0.12
        end = root + d * length + UP * 0.25
        mesh.tube([root, mid, end], [trunk.radius(z) * 0.5, 0.07, 0.0], 3, height)
        size = clamp(0.7 + 0.2 * length, 0.85, 1.35)
        inner = count * 2 // 5 if length > 1.3 else 0
        _clump_cards(mesh, rng, end + UP * 0.1, size, count - inner, height)
        if inner:
            _clump_cards(mesh, rng, mid + UP * 0.3 + turned(a + pi / 2, 0) * rng.uniform(-0.5, 0.5),
                         size * 0.9, inner, height)
    _clump_cards(mesh, rng, trunk.at(height - 1.55), 1.35, 14, height)
    _clump_cards(mesh, rng, trunk.at(height - 0.85) + turned(turn, 0) * 0.3, 0.95, 10, height)
    _top(mesh, rng, trunk, height, 1.45, Vector((0, 0, 0)), height)
    if k["forked"]:
        z0 = height - 4.0
        side = turned(rng.uniform(-0.6, 0.6), 0) * 1.5
        end = trunk.at(height - 1.3) + side
        mesh.tube([trunk.at(z0), trunk.at(height - 2.6) + side * 0.75, end], [0.16, 0.1, 0.0], 4, height)
        _clump_cards(mesh, rng, end + UP * 0.1, 1.2, 16, height)
    # Snapped stubs on the bare trunk.
    for i in range(4):
        z = 1.3 + (bare - 1.3) * (i + rng.random() * 0.6) / 4
        root = trunk.at(z)
        d = turned(rng.uniform(0, 2 * pi), rng.uniform(-0.3, 0.3))
        mesh.tube([root, root + d * rng.uniform(0.5, 1.1)], [0.09, 0.0], 3, height)
    return lambda z: radius_at(z) + 0.4


def build(habit, seed, spans):
    """One variant: `habit` in HABITS, `seed` 0 to 3. Same arguments, same mesh."""
    rng = random.Random(f"conifer:{habit}:{seed}")
    k = knobs(habit, seed)
    mesh = Mesh(spans)
    radius_at = _pine(mesh, rng, k) if habit == "pine" else _fir(mesh, rng, k, habit)
    mesh.occlude(radius_at, k["height"])
    mesh.knobs = k
    return mesh
