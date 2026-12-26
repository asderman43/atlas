"""Loose river gravel: packed round and broken stones of several hues, dark between."""

import numpy as np

from common import (cavity, flatten, flatten_hue, grit, noise, quantise, ramp, rgb, stamp,
                    to_height)

SIZE = 512
BED = ["2e2824", "4a4038", "675a4c"]
HUES = ["92743e", "7c4a34", "5a5e6a", "a89c86", "6e6050", "948470", "857058"]


def layer(colour, height, rng, cells, radius, lift, grain):
    """One stone to a cell of a jittered grid: sizes stay mixed evenly."""
    step = SIZE / cells
    order = rng.permutation(cells * cells)
    for n in order:
        i, j = divmod(int(n), cells)
        x = ((i + rng.uniform(0, 1)) * step) % SIZE
        y = ((j + rng.uniform(0, 1)) * step) % SIZE
        stone = rgb(HUES[rng.integers(len(HUES))]) * rng.uniform(0.86, 1.14)

        def paint(under, dome, rows, cols):
            shade = 0.6 + 0.5 * np.minimum(dome * 1.3, 1) + 0.14 * grain[rows, cols]
            return stone * shade[..., None]

        broken = rng.random() < 0.35
        stamp(colour, height, rng, x, y, rng.uniform(*radius), paint, lift, 0.58, 1.6,
              0.55 if broken else 0.18)


def make(seed=74):
    rng = np.random.default_rng(seed)
    colour = ramp(0.45 + 0.4 * noise(SIZE, 5, rng) + 0.3 * noise(SIZE, 2, rng), BED).astype(np.float32)
    height = noise(SIZE, 7, rng)
    grain = noise(SIZE, 3, rng) + 0.7 * noise(SIZE, 7, rng)
    layer(colour, height, rng, 72, (2.6, 4.6), 2, grain)
    layer(colour, height, rng, 42, (3.6, 6.4), 4, grain)
    layer(colour, height, rng, 22, (4.5, 9), 6, grain)
    grit(colour, rng, 0.11)
    cavity(colour, height, 5, 0.035)
    colour = flatten_hue(flatten(colour.astype(np.float32), 17, 0.15), 22, 0.3)
    return quantise(colour, 32), to_height(height)
