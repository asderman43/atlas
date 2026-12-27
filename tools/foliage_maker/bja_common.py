"""Shared by the bush, jungle tree and acacia: seed knobs and domed crowns of cards."""

import random
from math import cos, pi, sin, sqrt

from mathutils import Matrix, Vector

import textures as tx
from mesh import UP, Mesh, turned

GOLDEN = 2.39996
LEAF, OTHER = 0, 1  # layer slots; the third is tx.BARK


def dealer(kind, habit, seed):
    """`dealt(a, b, c, d)` gives each of the four seeds a different one, in a shuffled order."""
    rng = random.Random(f"{kind}:{habit}")

    def dealt(*hand):
        hand = list(hand)
        rng.shuffle(hand)
        return hand[seed % 4]

    return dealt


class Crown(Mesh):
    """A Mesh whose three layer slots name their pictures."""

    def __init__(self, spans, pictures):
        super().__init__([spans.get(p) for p in pictures[:2]])
        self.pictures = pictures
        self.domes = []

    def dome(self, rng, centre, radius, thick, count, size, height, low=-0.45,
             layer=LEAF, tilt=None, poke=0.45):
        """`count` cards over a squashed ball: the upper part down to `low` of `thick`.

        Each card lies along the surface with its tip poking out, so the outline is ragged.
        """
        tilt = tilt or Matrix.Identity(3)
        spin = rng.uniform(0, 2 * pi)
        for i in range(count):
            h = low + (1 - low) * (i + 0.5) / count
            a = spin + i * GOLDEN
            r = sqrt(max(1 - h * h, 0))
            unit = Vector((r * cos(a), r * sin(a), h))
            reach = rng.uniform(0.76, 1.0)
            p = centre + tilt @ Vector((unit.x * radius, unit.y * radius, unit.z * thick)) * reach
            n = (tilt @ Vector((unit.x / radius, unit.y / radius, unit.z / thick))).normalized()
            side = n.cross(UP)
            side = side.normalized() if side.length > 1e-3 else turned(a, 0)
            down = n.cross(side)
            turn = rng.uniform(-pi, pi)
            along = (side * cos(turn) + down * sin(turn) + n * rng.uniform(0.0, poke)).normalized()
            s = size * rng.uniform(0.82, 1.18)
            across = Matrix.Rotation(rng.uniform(-0.7, 0.7), 3, along) @ n.cross(along)
            self.leaf(p - along * s * 0.5, along * s, across, s * 0.98, s * 0.1, layer,
                      centre, radius, thick, height)

    def leaf(self, base, along, across, width, sag, layer, centre, radius, thick, height):
        """A card whose normals point out of its dome."""
        first = len(self.co)
        self.card(base, along, across, width, sag, layer, centre - UP * thick * 0.3, height)
        for i in range(first, len(self.co)):
            d = self.co[i] - centre
            n = Vector((d.x / radius, d.y / radius, d.z / max(thick, 0.3) * 0.7))
            n = n.normalized() if n.length > 1e-3 else UP
            self.normal[i] = (n + UP * 0.35).normalized()

    def plate(self, rng, centre, radius, thick, count, size, height, tilt, low=-0.2):
        """A lumpy flat crown: a middle dome and lobes of unlike height round it.

        One lobe in the ring is left small: a notch in the outline.
        """
        lobes = 6 if radius > 3 else 5
        turn = rng.uniform(0, 2 * pi)
        notch = rng.randrange(lobes)
        parts = [(Vector((0, 0, thick * 0.15)), 0.66, 1.0)]
        for i in range(lobes):
            a = turn + i * 2 * pi / lobes + rng.uniform(-0.25, 0.25)
            r = 0.24 if i == notch else rng.uniform(0.34, 0.46)
            out = turned(a, 0) * radius * (0.98 - r) + UP * thick * rng.uniform(-0.55, 0.45)
            parts.append((out, r, rng.uniform(0.6, 0.85)))
        counts = share(count, [p[1] ** 1.7 for p in parts], 6)
        for (off, r, t), n in zip(parts, counts):
            self.dome(rng, centre + tilt @ off, radius * r, thick * t, n,
                      size * min(0.72 + r * 0.45, 1.0), height, low=low, tilt=tilt, poke=0.4)

    def lift_off_ground(self, floor=0.04):
        for p in self.co:
            if p.z < floor and p.z > -0.29:
                p.z = floor + p.z * 0.05


def share(total, weights, least):
    spare = total - least * len(weights)
    raw = [spare * w / sum(weights) for w in weights]
    counts = [int(r) for r in raw]
    for i in sorted(range(len(raw)), key=lambda i: counts[i] - raw[i])[:spare - sum(counts)]:
        counts[i] += 1
    return [c + least for c in counts]


def finish(mesh, radius, height, floor=0.55):
    """Bake occlusion, then keep it in the guide's `floor` to 1.0."""
    mesh.occlude(lambda z: radius, height)
    lo, hi = min(mesh.ao), max(mesh.ao)
    mesh.ao = [floor + (1 - floor) * ((a - lo) / max(hi - lo, 1e-6)) ** 0.8 for a in mesh.ao]
