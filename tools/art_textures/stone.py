"""Natural rock: broken faces of two sizes, open cracks in every direction, lichen speckle.

No courses and no closed blocks, and nothing wider than a few metres, so that no
feature gives the tile's period away.
"""

import numpy as np

from common import (band, blur, facets, flatten, flatten_hue, grit, quantise, ramp, rgb,
                    stamp, stroke, to_height, walk)

SIZE = 512

STONE = dict(
    ramp=["3b383d", "767372", "b1ada0"],
    stains=["9a7c4c", "8a6c44", "6f7a60", "82886c"],
    stain_count=420,
    faces=(9, 21),
    relief=0.9,
    cracks=8,
    veins=0,
    grain=0.08,
)
DEEP = dict(
    ramp=["3c3c54", "4c4c64", "676576"],
    stains=["58586e", "424258"],
    stain_count=350,
    faces=(8, 18),
    relief=1.3,
    cracks=6,
    veins=7,
    grain=0.055,
)


def broken_faces(rng, cells, x, y):
    """Tilted flat faces: tone of each texel, and where two faces meet."""
    ident, border, off = facets(SIZE, cells, x, y, rng)
    n = cells * cells
    tone = rng.uniform(-1, 1, n)[ident]
    tilt = rng.normal(0, 1, (n, 2))[ident]
    slope = (tilt * off).sum(-1)
    return (0.4 * tone + 0.8 * slope).astype(np.float32), border


def shifted(a, down, right):
    return np.roll(a, (down, right), (0, 1))


def jagged(rng, legs, start, heading):
    """Short straight legs with sharp kinks, as rock splits."""
    points = [start]
    for _ in range(legs):
        turn = heading + rng.normal(0, 0.65)
        points += walk(rng, int(rng.integers(6, 15)), 0.07, points[-1], turn)
    return points[1:]


def cracks(colour, height, rng, cells, paint):
    """One wandering, forking crack to a cell, heading anywhere."""
    step = SIZE / cells
    for j in range(cells):
        for i in range(cells):
            start = ((i + rng.uniform(0, 1)) * step, (j + rng.uniform(0, 1)) * step)
            path = jagged(rng, int(rng.integers(2, 6)), start, rng.uniform(0, 6.3))
            stroke(colour, height, rng, path, rng.uniform(0.8, 1.35), paint, -4, 0.82)
            if rng.random() < 0.35:
                at = path[int(rng.integers(len(path) // 4, 3 * len(path) // 4))]
                branch = jagged(rng, int(rng.integers(1, 3)), at, rng.uniform(0, 6.3))
                stroke(colour, height, rng, branch, 0.9, paint, -3, 0.88)


def make(seed=23, style=STONE):
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(np.float32)
    # Bend everything, so that no face has straight sides.
    wx = x + 9 * band(SIZE, 30, 120, rng) + 1.0 * band(SIZE, 7, 26, rng)
    wy = y + 9 * band(SIZE, 30, 120, rng) + 1.0 * band(SIZE, 7, 26, rng)

    big, big_border = broken_faces(rng, style["faces"][0], wx, wy)
    small, small_border = broken_faces(rng, style["faces"][1], wx + 0.4 * (wy - y), wy)
    # Small faces show only in places: elsewhere the large form stays whole.
    broken = np.clip(band(SIZE, 30, 130, rng) * 0.6 + 0.55, 0, 1)
    swell = band(SIZE, 24, 110, rng)
    rough = band(SIZE, 4, 26, rng)

    k = style["relief"]
    level = 0.55 + k * (0.25 * big + 0.15 * small * broken + 0.0 * swell) + 0.035 * rough
    # No face stands out: the palest and darkest would be found again in every tile.
    level = 0.55 + 0.17 * np.tanh((level - 0.55) / 0.17)
    height = 4 * big + 2.5 * small * broken + 1.5 * swell + 1.2 * rough

    # Sharp edges, only along stretches of a border: a dark seam here, a pale arris there.
    seam = np.zeros_like(level)
    for border, share, width in ((big_border, 0.45, 2.8), (small_border, 0.0, 2.0)):
        mask = np.clip((band(SIZE, 14, 60, rng) - 0.35 + share) * 1.6, 0, 1)
        seam = np.maximum(seam, np.clip(1 - border / width, 0, 1) * mask)
    arris = np.clip(shifted(seam, 3, 1) - seam, 0, 1)
    level += 0.2 * arris - 0.04 * np.clip(blur(seam, 3) * 2.5, 0, 1)

    colour = ramp(level, style["ramp"]).astype(np.float32)
    # Warm and cool stone in soft patches.
    warm = np.clip(band(SIZE, 30, 110, rng) * 0.5, -1, 1)[..., None]
    colour *= 1 + warm * np.array([0.04, 0.005, -0.045], np.float32)

    dark = rgb(style["ramp"][0]) * 0.9
    colour = colour * (1 - seam[..., None] * 0.75) + dark * seam[..., None] * 0.75
    height -= 4 * seam

    for _ in range(style["stain_count"]):
        tint = rgb(style["stains"][rng.integers(len(style["stains"]))])
        cx, cy = rng.uniform(0, SIZE, 2)
        for _ in range(int(rng.integers(1, 6))):
            px, py = (np.array([cx, cy]) + rng.normal(0, 3.5, 2)) % SIZE
            mix = rng.uniform(0.3, 0.7)
            stamp(colour, height, rng, px, py, rng.uniform(1.1, 3.2),
                  lambda under, d, r, c: under * (1 - mix) + tint * mix, 0, 1.0, 1.6, 0.6)

    for _ in range(style["veins"] ** 2):
        path = walk(rng, int(rng.integers(12, 40)), 0.2)
        stroke(colour, height, rng, path, 0.9, rgb("6c6a7e"), 0)
    cracks(colour, height, rng, style["cracks"], dark * 1.3)

    grit(colour, rng, style["grain"], 0.56, -0.64)
    colour = flatten(colour.astype(np.float32), 24, 0.1)
    colour = flatten_hue(colour, 20, 0.15)
    if style is DEEP:
        colour = np.maximum(colour, rgb("34344a"))
    return quantise(colour, 32), to_height(height)
