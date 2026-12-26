"""A bent, tapered pole for a trunk, and dealing cards over clumps. Z is up."""

from math import pi

from mathutils import Vector

from mesh import UP, turned


class Stem:
    """From `foot` up to height `top`, ending `lean` away sideways, with a kink of `bend`."""

    def __init__(self, rng, top, radius, lean=Vector((0, 0, 0)), bend=0.3, foot=Vector((0, 0, 0))):
        self.top, self.r0, self.lean, self.foot = top, radius, lean, foot
        a = rng.uniform(0, 2 * pi)
        self.kink = turned(a, 0) * bend
        self.wiggle = turned(a + 1.8, 0) * bend * 0.35

    def at(self, z):
        f = min(max(z, 0) / self.top, 1)
        return (self.foot + self.lean * f ** 1.4 + self.kink * 4 * f * (1 - f) * (1 - f)
                + self.wiggle * 6 * f * (1 - f) * (f - 0.5) + UP * z)

    def radius(self, z):
        f = min(max(z, 0) / self.top, 1)
        return self.r0 * (1 + 0.45 * max(1 - z / 0.7, 0)) * (1 - f) ** 0.75 + 0.03

    def build(self, mesh, height, sides=8, segments=8, end=None):
        """`end` is where the tube stops; None closes it to a point at the top."""
        stop = end or self.top
        zs = [-0.3, 0.5, 1.1] + [1.1 + (stop - 1.1) * i / segments for i in range(1, segments + 1)]
        radii = [self.radius(z) for z in zs]
        if end is None:
            radii[-1] = 0.0
        mesh.tube([self.at(z) for z in zs], radii, sides, height)


def share(total, weights, least):
    """Deal `total` cards over clumps by weight, exactly."""
    spare = total - least * len(weights)
    raw = [spare * w / sum(weights) for w in weights]
    counts = [int(r) for r in raw]
    for i in sorted(range(len(raw)), key=lambda i: counts[i] - raw[i])[:spare - sum(counts)]:
        counts[i] += 1
    return [c + least for c in counts]


def dealer(rng, seed):
    """A knob that differs between the four seeds: deal from a shuffled hand."""
    def dealt(*hand):
        hand = list(hand)
        rng.shuffle(hand)
        return hand[seed % 4]

    return dealt
