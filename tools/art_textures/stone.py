"""Layered rock: flat-lying blocks in uneven courses, some broken, small lichen stains."""

import numpy as np

from common import (blur, cavity, flatten, flatten_hue, grit, noise, noise2, quantise, ramp, rgb,
                    stamp, stroke, to_height, walk)

SIZE = 512

STONE = dict(
    ramp=["3b383d", "767372", "b1ada0"],
    stains=["9a7c4c", "8a6c44", "6f7a60", "82886c"],
    stain_count=700,
    course=(15, 44),
    block=(1.4, 3.6),
    merge=0.28,
    broken=0.09,
    cracks=170,
    veins=0,
    warp=1.0,
)
DEEP = dict(
    ramp=["3c3c54", "4c4c64", "676576"],
    stains=["58586e", "424258"],
    stain_count=300,
    course=(34, 66),
    block=(1.0, 2.0),
    merge=0.15,
    broken=0.12,
    cracks=45,
    veins=34,
    warp=0.8,
)


def splits(rng, low, high):
    """Cuts 0..SIZE into uneven pieces; returns where each begins."""
    sizes = []
    while sum(sizes) < SIZE:
        sizes.append(rng.uniform(low, high))
    sizes = np.array(sizes) * SIZE / sum(sizes)
    return (np.concatenate([[0], np.cumsum(sizes)[:-1]]) + rng.uniform(0, SIZE)) % SIZE


def wrapped(a):
    return (a + SIZE / 2) % SIZE - SIZE / 2


def layout(rng, style, u, v):
    """Which block every texel belongs to."""
    starts = np.sort(splits(rng, *style["course"]))
    course = np.searchsorted(starts, v % SIZE, side="right") - 1
    course %= len(starts)
    ident = np.zeros(u.shape, np.int32)
    total = 0
    for c in range(len(starts)):
        tall = (starts[(c + 1) % len(starts)] - starts[c]) % SIZE
        cuts = np.sort(splits(rng, tall * style["block"][0], tall * style["block"][1]))
        here = course == c
        # Sides lean a little, so that no joint stands plumb.
        lean = rng.uniform(-0.45, 0.45)
        at = (u[here] + lean * wrapped(v[here] - starts[c] - tall / 2)) % SIZE
        ident[here] = total + (np.searchsorted(cuts, at, side="right") - 1) % len(cuts)
        total += len(cuts)
    return ident, total


def merge(rng, ident, count, share):
    """Joins some neighbours, so that joints stop and start and make no net."""
    root = np.arange(count)

    def find(i):
        while root[i] != i:
            root[i] = root[root[i]]
            i = root[i]
        return i

    pairs = set()
    for axis in (0, 1):
        other = np.roll(ident, -4, axis)
        differ = ident != other
        pairs |= set(zip(ident[differ].tolist(), other[differ].tolist()))
    for a, b in sorted(pairs):
        if rng.random() < share / 3:
            root[find(a)] = find(b)
    return np.array([find(i) for i in range(count)])[ident]


def break_up(rng, ident, count, share, u, v):
    """Splits some blocks into smaller pieces along slanting lines."""
    picked = rng.random(count) < share
    # Whole numbers of steps each way, so the lines meet themselves over the wrap.
    ways = np.array([(1, 0), (3, 1), (3, -1), (0, 1)])
    way = ways[rng.choice(len(ways), count, p=[0.55, 0.2, 0.2, 0.05])]
    # Pieces wide enough that the shade of their two joints does not fill them.
    pieces = np.round(SIZE / (np.hypot(*way.T) * rng.uniform(22, 40, count)))
    wave = (way[:, 0][ident] * u + way[:, 1][ident] * v) % SIZE
    piece = np.floor(wave * pieces[ident] / SIZE).astype(np.int64)
    return ident.astype(np.int64) * 1000 + np.where(picked[ident], piece, 0)


def veins(colour, rng, count):
    for _ in range(count):
        path = walk(rng, int(rng.integers(20, 70)), 0.16, heading=rng.uniform(-0.7, 0.7))
        stroke(colour, np.zeros(colour.shape[:2], np.float32), rng, path, 0.9, rgb("6c6a7e"), 0)


def make(seed=23, style=STONE):
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(np.float32)
    k = style["warp"]
    jag = lambda big: k * (big * noise(SIZE, 46, rng) + 3.5 * noise(SIZE, 15, rng)
                           + 1.6 * noise(SIZE, 6, rng))
    u, v = x + jag(9), y + jag(11)
    ident, count = layout(rng, style, u, v)
    ident = merge(rng, ident, count, style["merge"])
    ident = break_up(rng, ident, count, style["broken"], u, v)
    ident = np.unique(ident, return_inverse=True)[1].reshape(u.shape)
    count = int(ident.max()) + 1

    across = ident != np.roll(ident, -1, 0)
    edge = (across | (ident != np.roll(ident, -1, 1))).astype(np.float32)
    wide = np.clip(0.8 + 1.1 * noise(SIZE, 31, rng) + 0.5 * noise(SIZE, 9, rng), 0.3, 2.0)
    joint = np.clip(blur(edge, 0.9) * (1.2 + 1.7 * wide) - 0.12, 0, 1)
    foot = np.clip(blur(edge, 4.0) * 3.0, 0, 1)
    # The pale upper lip: just under a bed joint.
    lip = blur(np.roll(across.astype(np.float32), 3, 0), 1.4) * 2.4
    lip = np.clip(lip, 0, 1) * np.clip(noise(SIZE, 19, rng) + 0.7, 0, 1) * (1 - joint)

    tone = rng.random(count).astype(np.float32)[ident]
    level = 0.56 + 0.2 * (tone - 0.5)
    level += 0.08 * noise(SIZE, 21, rng) + 0.11 * noise(SIZE, 8, rng) + 0.11 * noise(SIZE, 4, rng)
    # Bedding lines inside the blocks, level like the courses.
    bed = noise2(SIZE, 30, 3, rng) * np.clip(noise(SIZE, 17, rng) + 0.4, 0, 1)
    level += 0.14 * bed
    colour = ramp(level, style["ramp"]).astype(np.float32)
    height = 6 * tone + 2.5 * noise(SIZE, 9, rng) + 1.2 * noise(SIZE, 3, rng)

    for _ in range(style["stain_count"]):
        tint = rgb(style["stains"][rng.integers(len(style["stains"]))])
        cx, cy = rng.uniform(0, SIZE, 2)
        for _ in range(int(rng.integers(1, 5))):
            px, py = (np.array([cx, cy]) + rng.normal(0, 3.5, 2)) % SIZE
            mix = rng.uniform(0.35, 0.75)
            stamp(colour, height, rng, px, py, rng.uniform(1.2, 3.4),
                  lambda under, d, r, c: under * (1 - mix) + tint * mix, 0, 1.0, 1.6, 0.6)

    colour *= (1 + 0.24 * lip - 0.16 * foot * (1 - lip))[..., None]
    height -= 3 * foot
    dark = rgb(style["ramp"][0]) * 0.86
    colour = colour * (1 - joint[..., None] * 0.9) + dark * joint[..., None] * 0.9
    height -= joint * 8

    veins(colour, rng, style["veins"])
    for _ in range(style["cracks"]):
        path = walk(rng, int(rng.integers(6, 24)), 0.18, heading=rng.normal(1.57, 0.7))
        stroke(colour, height, rng, path, rng.uniform(0.75, 1.1), dark * 1.3, -3, 0.85)

    grit(colour, rng, 0.14 if style is STONE else 0.09, 0.56, -0.64)
    cavity(colour, height, 5, 0.03, -0.2, 0.14)
    colour = flatten(colour.astype(np.float32), 17, 0.1)
    colour = flatten_hue(colour, 14, 0.1)
    if style is DEEP:
        colour = np.maximum(colour, rgb("34344a"))
    return quantise(colour, 32), to_height(height)
