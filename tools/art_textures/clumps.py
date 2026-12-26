"""Broad leaves: the two broadleaf clusters, the birch spray and the three bushes."""

import numpy as np

from card import Card

BROAD = [["0c240e", "143416", "1c4418"], ["1c4418", "31691e", "4c8c22"], ["3c7c20", "64a22a", "a4cc48"]]
BIRCH = [["2a4a14", "3c6a18", "56861e"], ["3c6a18", "62961f", "8cbc32"], ["5c8e1e", "90bc34", "c0ca58"]]
BUSH = [["12280e", "1a3614", "24481c"], ["24481c", "386a22", "4a8428"], ["3c7224", "66a030", "90c040"]]


class Outline:
    """A lumpy ellipse that leaves are thrown into, with a few gaps kept clear."""

    def __init__(self, rng, centre, rx, ry, lumps=0.13, holes=()):
        self.rng, self.centre, self.rx, self.ry = rng, centre, rx, ry
        self.waves = [(k, rng.uniform(0.3, 1) * lumps, rng.uniform(0, 6.3)) for k in (3, 5, 7)]
        self.holes = holes

    def at(self, a, t):
        edge = 1 + sum(h * np.cos(k * a + p) for k, h, p in self.waves)
        return (self.centre[0] + np.cos(a) * self.rx * edge * t,
                self.centre[1] + np.sin(a) * self.ry * edge * t)

    def throw(self, count, low, high):
        """Points spread evenly over the ring low..high, and the way out from each."""
        out, turn = [], self.rng.uniform(0, 6.3)
        for i in range(count * 3):
            t = np.sqrt(self.rng.uniform(low**2, high**2))
            a = turn + i * 2.39996 + self.rng.uniform(-0.3, 0.3)
            x, y = self.at(a, t)
            if not any(np.hypot(x - hx, y - hy) < r for hx, hy, r in self.holes):
                out.append(((x, y), a))
            if len(out) == count:
                break
        return out


def scatter(card, outline, count, ring, length, stops, shapes, width, lean=0.8, **how):
    """Leaves centred on thrown points, pointing outward and a little astray."""
    rng = card.rng
    for (x, y), a in outline.throw(count, *ring):
        angle = a + rng.normal(0, lean)
        size = rng.uniform(*length)
        base = (x - np.cos(angle) * size / 2, y - np.sin(angle) * size / 2)
        shape = shapes[rng.integers(len(shapes))]
        wide = rng.uniform(*width) * (1.25 if shape == "round" else 0.7 if shape == "lance" else 1)
        card.leaf(base, angle, size, stops, wide, shape, **how)


def stems(card, outline, foot, angles, width):
    """Curved branches from a short trunk, each leaving it at its own height."""
    rng = card.rng
    fork = (foot[0] + rng.uniform(-3, 3), foot[1] - 22)
    trunk = card.twig(foot, fork, rng.uniform(-3, 3), width)
    for n, a in enumerate(angles):
        root = trunk[3 + (n * 3) % 6]
        end = outline.at(a, rng.uniform(0.55, 0.85))
        way = card.twig(root, end, rng.uniform(5, 11) * rng.choice([-1, 1]), width * 0.62)
        mid = way[int(rng.integers(3, 6))]
        card.twig(mid, outline.at(a + rng.uniform(0.3, 0.6) * rng.choice([-1, 1]), 0.7),
                  rng.uniform(-4, 4), width * 0.36, steps=5)


def broadleaf():
    card = Card(9)
    rng = card.rng
    out = Outline(rng, (64, 63), 54, 54, 0.16, holes=((43, 52, 8), (84, 74, 9), (72, 34, 6)))
    mix = ["ovate", "ovate", "lobed", "round", "lance"]
    scatter(card, out, 85, (0.0, 0.8), (20, 30), BROAD[0], mix, (0.55, 0.72), 1.3)
    stems(card, out, (60, 124), (-2.7, -1.9, -1.15, -0.35, 2.75, 0.35), 2.7)
    scatter(card, out, 105, (0.1, 0.92), (18, 27), BROAD[1], mix, (0.52, 0.7))
    scatter(card, out, 30, (0.55, 0.93), (13, 20), BROAD[2], mix, (0.5, 0.68), 0.6)
    scatter(card, out, 8, (0.1, 0.55), (15, 20), BROAD[2], mix, (0.5, 0.68), 1.4, level=0.3)
    return card.image()


def broadleaf_edge():
    """The same cluster seen from the side: flat layers, leaves foreshortened."""
    card = Card(19)
    rng = card.rng
    out = Outline(rng, (64, 62), 58, 30, 0.14, holes=((45, 68, 7), (86, 56, 6)))
    mix = ["ovate", "lance", "lobed"]

    def flat(count, ring, length, stops, drop, lean):
        for (x, y), _ in out.throw(count, *ring):
            angle = (0 if x > 64 else np.pi) + rng.normal(0, lean)
            size = rng.uniform(*length)
            base = (x - np.cos(angle) * size / 2, y + drop - np.sin(angle) * size / 2)
            card.leaf(base, angle, size, stops, rng.uniform(0.3, 0.5), mix[rng.integers(3)])

    flat(56, (0, 0.85), (19, 28), BROAD[0], 6, 0.6)
    card.twig((62, 118), (58, 70), 3, 2.6)
    for end, sag in (((18, 66), -7), ((108, 62), 8), ((40, 46), 4), ((90, 46), -4), ((66, 36), 3)):
        card.twig((60, 80), end, sag, 1.6)
    flat(56, (0.0, 0.92), (17, 25), BROAD[1], 1, 0.5)
    flat(28, (0.35, 0.95), (13, 19), BROAD[2], -7, 0.45)
    return card.image()


def birch():
    """Small leaves hung on drooping threads, sky between."""
    card = Card(29)
    rng = card.rng
    card.twig((14, 28), (112, 20), -13, 1.6, "2c2a2c", "6a6660")
    card.twig((62, 4), (60, 16), 2, 1.7, "2c2a2c", "6a6660")
    for x in range(20, 112, 7):
        for _ in range(2):
            at = (x + rng.uniform(-4, 4), 17 + ((x - 63) / 26) ** 2 * 2.2 + rng.uniform(-4, 6))
            card.leaf(at, rng.uniform(0.3, 2.8), rng.uniform(8, 11), BIRCH[1], 0.7, "heart", shadow=0.75)
    threads = [(12, 30, 66), (24, 20, 100), (38, 14, 82), (48, 16, 122), (63, 13, 92),
               (76, 12, 114), (88, 13, 76), (100, 15, 104), (113, 20, 62), (56, 18, 58), (31, 18, 52), (70, 16, 48)]
    order = rng.permutation(len(threads))
    for rank, i in enumerate(order):
        x, top, low = threads[i]
        stops = BIRCH[min(rank * 3 // len(order), 2)]
        way = card.twig((x, top), (x + rng.uniform(-9, 9), low - 6), rng.uniform(-6, 6), 0.9,
                        "4c4420", None, 14)
        for n, point in enumerate(way[1:]):
            for _ in range(2 if rng.random() < 0.45 else 1):
                angle = np.pi / 2 + rng.uniform(0.3, 1.25) * (1 if n % 2 else -1) + rng.normal(0, 0.2)
                card.leaf(point, angle, rng.uniform(9, 13), stops, rng.uniform(0.62, 0.8),
                          "heart", shadow=0.75)
    return card.image()


def bush(seed, shapes, length, width, counts, berries=0, spray=False):
    card = Card(seed)
    rng = card.rng
    out = Outline(rng, (64, 68), 59, 57, 0.11, holes=((36, 66, 6), (88, 80, 6)))
    for dx, dy in ((-34, -20), (-10, -36), (20, -30), (40, -8), (-44, 6)):
        card.twig((64 + rng.uniform(-6, 6), 124), (64 + dx, 72 + dy), rng.uniform(-9, 9), 1.8)

    def layer(count, ring, stops):
        if not spray:
            scatter(card, out, count, ring, length, stops, shapes, width, 1.0)
            return
        # Spiky leaves stand in little stars at the ends of shoots.
        for (x, y), _ in out.throw(count // 6, ring[0], ring[1] * 0.86):
            turn, level = rng.uniform(0, 6.3), rng.uniform(0.25, 0.75)
            for k in range(6):
                card.leaf((x, y), turn + k * 1.05 + rng.uniform(-0.25, 0.25), rng.uniform(*length),
                          stops, rng.uniform(*width), "lance", level=level, shadow=0.75)

    layer(counts[0], (0, 0.85), BUSH[0])
    layer(counts[1], (0.1, 0.92), BUSH[1])
    layer(counts[2], (0.3, 0.95), BUSH[2])
    # Stems show low down, in front.
    for dx in (-24, -6, 15, 30):
        card.twig((64 + dx * 0.15, 125), (64 + dx, 96 + rng.uniform(-6, 8)), dx * 0.12, 1.7)
    for (x, y), _ in out.throw(berries, 0.2, 0.82):
        for _ in range(int(rng.integers(2, 5))):
            card.disc(x + rng.uniform(-4, 4), y + rng.uniform(-4, 4), rng.uniform(2.0, 2.8),
                      "c83424", "ca8c5c")
    return card.image()


def bush_round():
    return bush(39, ["round", "ovate"], (11, 15), (0.7, 0.84), (170, 190, 100))


def bush_spiky():
    return bush(49, ["lance"], (12, 19), (0.3, 0.42), (440, 510, 350), spray=True)


def bush_berries():
    return bush(59, ["ovate", "heart"], (11, 17), (0.56, 0.72), (180, 225, 115), berries=14)
