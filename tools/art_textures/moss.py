"""Forest moss: a low soft mat of cushions, fine nap, shallow creases, dry tips, small twigs."""

import numpy as np

from common import (band, blur, flatten, flatten_hue, noise, quantise, ramp, rgb, stamp, stroke,
                    to_height, walk)

SIZE = 512
MOSS = ["3a5420", "58782a", "80a83c"]


def cushions(rng, cells, radius):
    """Low wide domes melted into one another: the height of the mat."""
    mound = np.zeros((SIZE, SIZE), np.float32)
    spare = np.zeros((SIZE, SIZE, 3), np.float32)
    step = SIZE / cells
    for n in rng.permutation(cells * cells):
        i, j = divmod(int(n), cells)
        x = ((i + rng.uniform(0, 1)) * step) % SIZE
        y = ((j + rng.uniform(0, 1)) * step) % SIZE
        r = rng.uniform(*radius)
        peak = rng.uniform(0.65, 1.0)
        one = np.zeros((SIZE, SIZE), np.float32)
        stamp(spare, one, rng, x, y, r, lambda u, d, rows, cols: u, peak, 1.0, 1.35, 0.3)
        mound = np.maximum(mound, one)
    return mound


def make(seed=85):
    rng = np.random.default_rng(seed)
    mound = blur(0.8 * cushions(rng, 19, (15, 23)) + 0.35 * cushions(rng, 34, (7, 12)), 1.8)
    nap = noise(SIZE, 2.5, rng)
    frond = band(SIZE, 3, 9, rng)
    patch = band(SIZE, 20, 90, rng)

    # Soft shade in the creases only; the crowns stay broad and quiet.
    hollow = np.clip((mound - blur(mound, 9)) * 3.2, -0.42, 0.24)
    level = 0.55 + hollow + 0.07 * frond + 0.085 * nap + 0.05 * patch
    colour = ramp(level, MOSS).astype(np.float32)
    # Yellower and bluer greens drift through the mat.
    warm = np.clip(band(SIZE, 16, 60, rng) * 0.6, -1, 1)[..., None]
    colour *= 1 + warm * np.array([0.09, 0.02, -0.06], np.float32)
    height = 8 * mound + 0.8 * frond + 0.5 * nap

    # Tiny star leaves catching the light on the crowns.
    for _ in range(1700):
        x, y = rng.uniform(0, SIZE, 2)
        if mound[int(y), int(x)] < 0.6:
            continue
        a = rng.uniform(0, 6.3)
        paint = ramp(np.float32(rng.uniform(0.82, 1.0)), MOSS)
        for k in range(3):
            path = walk(rng, 2, 0.1, (x, y), a + k * 2.09)
            stroke(colour, height, rng, path, 0.75, paint, 0.4)

    # Dry brown tips, in small gatherings.
    for _ in range(80):
        cx, cy = rng.uniform(0, SIZE, 2)
        for _ in range(int(rng.integers(3, 9))):
            x, y = (np.array([cx, cy]) + rng.normal(0, 4, 2)) % SIZE
            stamp(colour, height, rng, x, y, rng.uniform(0.8, 1.4),
                  lambda u, d, r, c: rgb("8c7c34") + 0 * u, 0.3, 0.92, 1.5, 0.2)
    for _ in range(30):
        path = walk(rng, int(rng.integers(8, 18)), 0.2)
        stroke(colour, height, rng, path, 0.8, rgb("5c4428"), 0.6, 0.85)

    colour = flatten_hue(flatten(colour.astype(np.float32), 24, 0.15), 30, 0.35)
    return quantise(colour, 32), to_height(height)
