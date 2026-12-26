"""Forest moss: lumpy cushions of fine nap, deep clefts, dry tips, small twigs."""

import numpy as np

from common import (cavity, flatten, flatten_hue, noise, quantise, ramp, rgb, stamp, stroke,
                    to_height, walk)

SIZE = 512
MOSS = ["3a5420", "58782a", "80a83c"]


def cushions(colour, height, rng, cells, radius, nap):
    step = SIZE / cells
    for n in rng.permutation(cells * cells):
        i, j = divmod(int(n), cells)
        x = ((i + rng.uniform(0, 1)) * step) % SIZE
        y = ((j + rng.uniform(0, 1)) * step) % SIZE
        tone = rng.uniform(-0.12, 0.12)

        def paint(under, dome, rows, cols):
            return ramp(0.02 + 0.82 * dome**0.8 + tone + 0.3 * nap[rows, cols], MOSS)

        stamp(colour, height, rng, x, y, rng.uniform(*radius), paint, 4, 0.7, 1.3, 0.22)


def make(seed=85):
    rng = np.random.default_rng(seed)
    colour = ramp(0.08 + 0.2 * noise(SIZE, 5, rng), MOSS).astype(np.float32) * 0.82
    height = np.zeros((SIZE, SIZE), np.float32)
    nap = noise(SIZE, 2.5, rng) + 0.5 * noise(SIZE, 5, rng)
    cushions(colour, height, rng, 30, (8, 14), nap)
    cushions(colour, height, rng, 36, (3.5, 8), nap)

    # Dry brown tips, in small gatherings.
    for _ in range(120):
        cx, cy = rng.uniform(0, SIZE, 2)
        for _ in range(int(rng.integers(3, 12))):
            x, y = (np.array([cx, cy]) + rng.normal(0, 4, 2)) % SIZE
            stamp(colour, height, rng, x, y, rng.uniform(0.9, 1.6),
                  lambda u, d, r, c: rgb("8c7c34") + 0 * u, 0.5, 0.85, 1.5, 0.2)
    for _ in range(45):
        path = walk(rng, int(rng.integers(8, 20)), 0.2)
        stroke(colour, height, rng, path, 0.85, rgb("5c4428"), 1.5, 0.65)

    colour *= (1 + 0.12 * noise(SIZE, 2, rng))[..., None]
    cavity(colour, height, 5, 0.04)
    colour = flatten_hue(flatten(colour.astype(np.float32), 18, 0.15), 22, 0.25)
    return quantise(colour, 32), to_height(height)
