"""Short wild meadow from above: blade tufts, dark soil, clover, dry blades, few flowers."""

import numpy as np

from common import (cavity, flatten, flatten_hue, grit, noise, quantise, ramp, rgb, stamp, stroke,
                    to_height, walk)

SIZE = 512
GREEN = ["28451b", "467226", "7fad41"]
FLOWERS = ["cad0d2", "cab83c", "cad0d2", "8c6cc8"]


def tuft(colour, height, rng, x, y, level):
    lean = rng.uniform(0, 6.3)
    stamp(colour, height, rng, x, y, rng.uniform(2.5, 4.5), lambda u, d, r, c: u * 0.72, -0.5, 0.85)
    for _ in range(int(rng.integers(5, 10))):
        heading = lean + rng.normal(0, 1.1)
        start = (x + rng.normal(0, 2.2), y + rng.normal(0, 2.2))
        blade = walk(rng, int(rng.integers(6, 14)), 0.1, start, heading)
        light = level + rng.uniform(-0.14, 0.14)
        half = len(blade) // 2
        stroke(colour, height, rng, blade, 1.15, ramp(np.float32(light), GREEN), 2.0, 0.74)
        # Light tips.
        tip = ramp(np.float32(light + 0.24), GREEN)
        stroke(colour, height, rng, blade[half:], 0.8, tip, 2.5)


def make(seed=41):
    rng = np.random.default_rng(seed)
    body = 0.12 + 0.14 * noise(SIZE, 7, rng) + 0.1 * noise(SIZE, 3, rng)
    colour = ramp(body, GREEN).astype(np.float32)
    soil = np.clip((noise(SIZE, 9, rng) + 0.7 * noise(SIZE, 4, rng) - 0.3) * 2, 0, 1)[..., None]
    colour = colour * (1 - soil) + rgb("3a3018") * soil
    height = np.zeros((SIZE, SIZE), np.float32)

    # Thrown on a jittered grid, so that no bare field is left.
    cells = 40
    places = [((i + rng.uniform(0, 1)) * SIZE / cells, (j + rng.uniform(0, 1)) * SIZE / cells)
              for i in range(cells) for j in range(cells)]
    for i in rng.permutation(len(places)):
        tuft(colour, height, rng, *places[i], rng.uniform(0.38, 0.76))

    for _ in range(90):
        x, y = rng.uniform(0, SIZE, 2)
        paint = ramp(np.float32(rng.uniform(0.55, 0.8)), GREEN)
        a = rng.uniform(0, 6.3)
        for k in range(3):
            px, py = x + 3.1 * np.cos(a + k * 2.09), y + 3.1 * np.sin(a + k * 2.09)
            stamp(colour, height, rng, px, py, 2.4,
                  lambda u, d, r, c: paint * (0.85 + 0.3 * d)[..., None], 2.5, 0.65, 1.2, 0.15)
    for _ in range(420):
        x, y = rng.uniform(0, SIZE, 2)
        paint = rgb(["a08c44", "c0aa60", "80702e"][rng.integers(3)])
        stroke(colour, height, rng, walk(rng, int(rng.integers(5, 11)), 0.15, (x, y)), 0.8, paint, 2.5, 0.8)
    # One flower to a cell of 6.4 m, so they lie evenly.
    for i in range(6):
        for j in range(6):
            x = (i + rng.uniform(0.1, 0.9)) * SIZE / 6
            y = (j + rng.uniform(0.1, 0.9)) * SIZE / 6
            paint = rgb(FLOWERS[rng.integers(len(FLOWERS))])
            for _ in range(int(rng.integers(1, 3))):
                stamp(colour, height, rng, x % SIZE, y % SIZE, rng.uniform(1.8, 2.3),
                      lambda u, d, r, c: paint * (0.85 + 0.2 * d)[..., None], 3, 0.65, 1.1, 0.1)
                x, y = x + rng.uniform(3, 6), y + rng.uniform(-4, 4)

    grit(colour, rng, 0.11)
    cavity(colour, height, 4, 0.05)
    colour = flatten_hue(flatten(colour.astype(np.float32), 17, 0.15), 20, 0.2)
    return quantise(colour, 32), to_height(height)
