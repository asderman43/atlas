"""Needles, big jungle leaves, the hanging vine and the acacia's leaflets."""

import numpy as np

from card import Card

NEEDLE = ["123828", "1f6040", "4c9a58"]
JUNGLE = ["083c28", "10743c", "48bc48"]
ACACIA = ["44541c", "7c9028", "c0c450"]


def needles(card, way, length, colour, step=1, width=0.85, forward=0.9):
    """Pairs of needle strokes along a twig, lying forward toward its tip."""
    rng = card.rng
    for i in range(0, len(way) - 1, step):
        here, d = way[i], way[i + 1] - way[i]
        heading = np.arctan2(d[1], d[0])
        for side in (-1, 1):
            a = heading + side * rng.uniform(forward - 0.35, forward + 0.25)
            n = length * rng.uniform(0.7, 1.15) * (1 - 0.35 * i / len(way))
            end = here + n * np.array([np.cos(a), np.sin(a)])
            card.line(here, end, width, colour, None, 0.5)
    # A tuft at the tip.
    d = way[-1] - way[-2]
    heading = np.arctan2(d[1], d[0])
    for a in (-0.5, -0.15, 0.2, 0.55):
        end = way[-1] + length * 0.7 * np.array([np.cos(heading + a), np.sin(heading + a)])
        card.line(way[-1], end, width, colour, None, 0.5)


def bough_layer(card, spine, shade, tip, reach, count, offset):
    """Side shoots lying forward off the spine, their ends hanging out and back."""
    rng = card.rng
    for n in range(count):
        t = (n + offset) / count
        root = spine[int(t * (len(spine) - 1))]
        side = 1 if n % 2 else -1
        # Widest low down, drawn out to a ragged point.
        long = reach * (1 - 0.68 * t) * rng.uniform(0.7, 1.2)
        lift = rng.uniform(0.15, 0.7)
        end = root + np.array([side * long, -long * lift + 7 * (1 - t)])
        way = card.twig(root, end, side * rng.uniform(7, 12), 1.2, "3a2018", "6a3c28", 16)
        needles(card, np.array(way), 11, shade, width=1.0)
        needles(card, np.array(way[8:]), 8, tip, 2, 1.0)


def conifer_bough():
    """A drooping spray from above: the root at the foot of the card, the tip at the top."""
    card = Card(69)
    spine = [np.array([64 + 5 * np.sin(t * 4), 116 - 104 * t]) for t in np.linspace(0, 1, 30)]
    bough_layer(card, spine, "123828", "1b5036", 66, 13, 0.2)
    card.twig((64, 125), tuple(spine[-3]), 3, 2.6, "3a2018", "6a3c28")
    bough_layer(card, spine, "1f6040", "34804a", 61, 12, 0.5)
    bough_layer(card, spine[5:], "2a7048", "4c9a58", 40, 9, 0.4)
    needles(card, np.array(spine[18:]), 11, "34804a", width=1.0)
    return card.image()


def conifer_tuft():
    """The small top: a leader with short upward shoots, a sharp point."""
    card = Card(79)
    rng = card.rng
    card.twig((64, 124), (64, 16), 1.5, 2.4, "3a2018", "6a3c28")
    for colour, tip, count, reach, start in (("123828", "1f6040", 17, 46, 0), ("1f6040", "4c9a58", 15, 36, 0.5)):
        for n in range(count):
            t = (n + start) / count
            y = 112 - 90 * t
            side = 1 if n % 2 else -1
            long = reach * (1 - 0.8 * t) * rng.uniform(0.8, 1.15) + 4
            end = (64 + side * long, y - long * rng.uniform(0.3, 0.7) + 5)
            way = card.twig((64, y), end, -side * 3, 1.1, "3a2018", "6a3c28", 12)
            needles(card, np.array(way), 10, colour)
            needles(card, np.array(way[7:]), 6, tip, 2)
    needles(card, np.array([(64, y) for y in range(40, 8, -3)], float), 8, "34804a", forward=0.6)
    return card.image()


def jungle_rosette():
    """Five very large leaves with midribs, from one heart."""
    card = Card(89)
    rng = card.rng
    heart = np.array([64.0, 70.0])
    leaves = [(-1.0, 60, 0.1), (2.75, 56, 0.2), (1.95, 56, 0.15), (0.75, 60, 0.3), (-2.85, 62, 0.45), (-0.35, 62, 0.5), (-1.68, 63, 0.68)]
    for angle, length, level in leaves:
        stalk = heart + 6 * np.array([np.cos(angle), np.sin(angle)])
        card.line(heart, stalk, 2.0, "083c28", "10743c", 0.1)
        card.leaf(tuple(stalk), angle + rng.uniform(-0.1, 0.1), length - 5, JUNGLE,
                  rng.uniform(0.74, 0.82), "ovate", level, 0.55, veins=True)
    for angle in (1.2, -0.95, -2.3):
        card.leaf(tuple(heart), angle, rng.uniform(46, 56), JUNGLE, 0.57, "lance", 0.62, veins=True)
    return card.image()


def jungle_vine():
    """A hanging strip: two twisting stems with heart leaves, thinning downward."""
    card = Card(99)
    rng = card.rng
    for x0, phase, low, shade in ((52, 0.5, 122, 0.3), (78, 3.4, 98, 0.55)):
        way = [np.array([x0 + 9 * np.sin(phase + y / 17), y]) for y in np.arange(2, low, 5.0)]
        for i in range(len(way) - 1):
            card.line(way[i], way[i + 1], 1.5, "384030", "707860", 0)
        for i, point in enumerate(way):
            side = 1 if i % 2 else -1
            size = rng.uniform(18, 29) * (1 - 0.45 * i / len(way))
            angle = np.pi / 2 - side * rng.uniform(0.55, 1.35)
            card.leaf(tuple(point), angle, size, JUNGLE, rng.uniform(0.62, 0.78), "heart",
                      shade + 0.15 * (i % 3 == 0), 0.6)
        card.leaf(tuple(way[-1]), np.pi / 2 + 0.2, 13, JUNGLE, 0.5, "lance", 0.75)
    return card.image()


def acacia():
    """A flat spray of tiny paired leaflets: feathery fronds in one wide layer."""
    card = Card(109)
    rng = card.rng
    card.twig((60, 118), (63, 80), 4, 2.8, "4c2c1c", "885030")
    ends = [(6, 66), (18, 36), (44, 24), (74, 22), (104, 34), (122, 62), (108, 90), (22, 94)]
    for end in ends:
        card.twig((63, 82), end, rng.uniform(-6, 6), 1.3, "4c2c1c", "885030", 12)
    # Fronds in rows, back to front, each a rachis with leaflets in pairs.
    for level, count in ((0.15, 30), (0.45, 30), (0.75, 22)):
        for _ in range(count):
            a, far = rng.uniform(0, 6.3), np.sqrt(rng.uniform(0, 1))
            here = np.array([64 + np.cos(a) * far * 50, 60 + np.sin(a) * far * 35 - level * 6])
            turn = rng.uniform(-0.55, 0.55) + (0 if here[0] > 64 else np.pi)
            d = np.array([np.cos(turn), np.sin(turn)])
            start = here - d * 9
            card.line(start, start + d * 18, 0.7, "4c5c1c", None, 0)
            for k in range(5):
                for side in (-1, 1):
                    card.leaf(tuple(start + d * (1.5 + 3.8 * k)), turn + side * 1.25, 7.5, ACACIA,
                              0.44, "round", level, 0.8, midrib=False)
    return card.image()
