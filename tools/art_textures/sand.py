"""Warm sand: low ripples that wave, fork and die out, grain, rare pebbles and shell bits."""

import numpy as np

from common import (flatten, flatten_hue, noise, quantise, ramp, rgb, stamp, to_height)

SIZE = 512
SAND = ["93693a", "c79e5b", "cab47c"]


def ripples(rng, x, y, down, across):
    """Whole numbers of waves each way, so the picture wraps."""
    wave = (down * y + across * x) / SIZE
    wave += 0.55 * noise(SIZE, 64, rng) + 0.22 * noise(SIZE, 23, rng) + 0.07 * noise(SIZE, 8, rng)
    t = wave % 1
    # A long windward side and a short lee side.
    return np.where(t < 0.68, t / 0.68, (1 - t) / 0.32).astype(np.float32)


def make(seed=52):
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(np.float32)
    one, two = ripples(rng, x, y, 34, 5), ripples(rng, x, y, 39, -3)
    pick = np.clip(noise(SIZE, 57, rng) * 3 + 0.5, 0, 1)
    wave = one * pick + two * (1 - pick)
    strength = np.clip(0.85 + 0.9 * noise(SIZE, 37, rng), 0.15, 1)

    level = 0.56 + (wave - 0.5) * 0.56 * strength
    level += 0.07 * noise(SIZE, 11, rng) + 0.08 * noise(SIZE, 4, rng)
    colour = ramp(level, SAND).astype(np.float32)
    height = 5 * wave * strength + noise(SIZE, 5, rng)

    colour *= (1 + 0.07 * noise(SIZE, 2, rng))[..., None]
    speck = noise(SIZE, 2, rng)
    colour[speck > 0.62] *= 0.82
    colour[speck < -0.7] *= 1.1

    for _ in range(170):
        px, py = rng.uniform(0, SIZE, 2)
        paint = rgb(["8a6844", "a07c50", "786450", "b09468"][rng.integers(4)])
        stamp(colour, height, rng, px, py, rng.uniform(1.2, 2.8),
              lambda u, d, r, c: paint * (0.8 + 0.35 * d)[..., None], 2, 0.72, 1.5, 0.3)
    for _ in range(70):
        px, py = rng.uniform(0, SIZE, 2)
        stamp(colour, height, rng, px, py, rng.uniform(1.1, 2.2),
              lambda u, d, r, c: rgb("cabfa0") * (0.9 + 0.12 * d)[..., None], 1.5, 0.75, 2.2, 0.3)

    colour = flatten_hue(flatten(colour.astype(np.float32), 16, 0.1), 20, 0.2)
    return quantise(colour, 32), to_height(height)
