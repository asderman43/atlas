"""Short wild meadow from above: clumps of blades over dark soil, clover, dry blades, few flowers."""

import numpy as np

from common import (band, cavity, flatten, flatten_hue, noise, quantise, ramp, rgb, stamp, stroke,
                    to_height, walk)

SIZE = 512
GREEN = ["28451b", "6e9e32", "a9c45b"]
FLOWERS = ["cad0d2", "cab83c", "cad0d2", "8c6cc8"]


def blade(colour, height, rng, x, y, heading, length, width, low, high, halo):
    """A curved leaf from a clump's heart: dim at its foot, light towards its tip."""
    path = walk(rng, length, 0.14, (x, y), heading)
    third = max(length // 3, 1)
    for part, (begin, end) in enumerate(((0, third + 1), (third, 2 * third + 1), (2 * third, length))):
        light = low + (high - low) * part / 2
        stroke(colour, height, rng, path[begin:end], width * (1 - 0.22 * part),
               ramp(np.float32(light), GREEN), 1.2 + 0.9 * part, halo)


def clump(colour, height, rng, x, y, r, level):
    """A shaded foot, then crowded blades swept one way: dim ones under, bright ones over."""
    stamp(colour, height, rng, x + 1, y + 1, r, lambda u, d, rows, cols: u * 0.66, -0.5, 0.82, 1.3)
    lean = rng.uniform(0, 6.3)
    sweep = np.array([np.cos(lean), np.sin(lean)])
    for count, spread, low, high, halo in ((14, 0.6, level - 0.2, level + 0.04, 0.74),
                                           (11, 0.34, level - 0.03, level + 0.27, 0.8)):
        for _ in range(count):
            off = rng.normal(0, r * spread * 0.75, 2)
            way = off / (np.linalg.norm(off) + 1e-6) * 0.9 + sweep * 1.25 + rng.normal(0, 0.35, 2)
            heading = np.arctan2(way[1], way[0])
            length = max(int(r * rng.uniform(0.55, 1.05)), 4)
            light = rng.uniform(-0.09, 0.09)
            blade(colour, height, rng, x + off[0], y + off[1], heading, length, 1.25,
                  low + light, high + light, halo)


def make(seed=41):
    rng = np.random.default_rng(seed)
    body = 0.27 + 0.09 * noise(SIZE, 7, rng) + 0.08 * noise(SIZE, 3, rng)
    colour = ramp(body, GREEN).astype(np.float32)
    soil = np.clip((noise(SIZE, 13, rng) + 0.6 * noise(SIZE, 5, rng) - 0.4) * 2, 0, 1)[..., None]
    colour = colour * (1 - soil) + rgb("42381c") * soil
    height = np.zeros((SIZE, SIZE), np.float32)

    # Short stray blades fill the ground between the clumps.
    for _ in range(5200):
        x, y = rng.uniform(0, SIZE, 2)
        paint = ramp(np.float32(rng.uniform(0.3, 0.62)), GREEN)
        path = walk(rng, int(rng.integers(4, 9)), 0.16, (x, y))
        stroke(colour, height, rng, path, 1.0, paint, 0.8, 0.85)

    # Clumps on a jittered grid, in thicker and thinner drifts, the tall ones last.
    drifts = band(SIZE, 30, 110, rng)
    cells = 28
    places = []
    for i in range(cells):
        for j in range(cells):
            x = (i + rng.uniform(0, 1)) * SIZE / cells % SIZE
            y = (j + rng.uniform(0, 1)) * SIZE / cells % SIZE
            rich = np.clip(drifts[int(y), int(x)], -1.5, 1.5)
            places.append((x, y, rng.uniform(7, 12.5) + rich, 0.55 + 0.05 * rich + rng.uniform(-0.12, 0.12)))
    rng.shuffle(places)
    places.sort(key=lambda p: p[2] + rng.uniform(-3, 3))
    for place in places:
        clump(colour, height, rng, *place)

    # Young blades where the clumps left a gap.
    for _ in range(6000):
        x, y = rng.uniform(0, SIZE, 2)
        if height[int(y), int(x)] > 1.0:
            continue
        paint = ramp(np.float32(rng.uniform(0.3, 0.55)), GREEN)
        path = walk(rng, int(rng.integers(3, 7)), 0.16, (x, y))
        stroke(colour, height, rng, path, 0.9, paint, 0.6, 0.88)

    # Clover in small patches.
    for _ in range(34):
        cx, cy = rng.uniform(0, SIZE, 2)
        for _ in range(int(rng.integers(2, 5))):
            x, y = np.array([cx, cy]) + rng.normal(0, 7, 2)
            paint = ramp(np.float32(rng.uniform(0.5, 0.68)), GREEN)
            a = rng.uniform(0, 6.3)
            for k in range(3):
                px, py = x + 2.8 * np.cos(a + k * 2.09), y + 2.8 * np.sin(a + k * 2.09)
                stamp(colour, height, rng, px % SIZE, py % SIZE, 2.3,
                      lambda u, d, r, c: paint * (0.85 + 0.25 * d)[..., None], 1.5, 0.72, 1.2, 0.15)
    for _ in range(170):
        x, y = rng.uniform(0, SIZE, 2)
        paint = rgb(["a08c44", "b4a05a", "80702e"][rng.integers(3)])
        path = walk(rng, int(rng.integers(5, 11)), 0.15, (x, y))
        stroke(colour, height, rng, path, 0.8, paint, 2.5, 0.85)
    # One flower to a cell of 3.2 m or none, so they lie evenly.
    for i in range(6):
        for j in range(6):
            x = (i + rng.uniform(0.1, 0.9)) * SIZE / 6
            y = (j + rng.uniform(0.1, 0.9)) * SIZE / 6
            paint = rgb(FLOWERS[rng.integers(len(FLOWERS))])
            for k in range(4):
                px, py = x + 2 * np.cos(k * 1.57), y + 2 * np.sin(k * 1.57)
                stamp(colour, height, rng, px % SIZE, py % SIZE, 1.5,
                      lambda u, d, r, c: paint + 0 * u, 1, 0.75, 1.0, 0.1)
            stamp(colour, height, rng, x % SIZE, y % SIZE, 1.1,
                  lambda u, d, r, c: rgb("b89830") + 0 * u, 0.5, 1.0, 1.0, 0)

    colour *= (1 + 0.09 * noise(SIZE, 2, rng))[..., None]
    cavity(colour, height, 7, 0.04, -0.25, 0.14)
    colour = flatten_hue(flatten(colour.astype(np.float32), 20, 0.15), 24, 0.25)
    return quantise(colour, 32), to_height(height)
