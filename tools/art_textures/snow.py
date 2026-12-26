"""Old wind-packed snow: soft lumps, blue hollows, crust edges, grain, a little litter."""

import numpy as np

from common import (blur, flatten, noise, noise2, quantise, ramp, rgb, stamp, stroke, to_height,
                    walk)

SIZE = 512
SNOW = ["9cacc8", "bcc8dc", "cad1df"]


def make(seed=63):
    rng = np.random.default_rng(seed)
    height = 6 * noise(SIZE, 27, rng) + 3.5 * noise(SIZE, 13, rng) + 1.2 * noise(SIZE, 6, rng)
    hollow = height - blur(height, 8)
    level = 0.6 + 0.085 * hollow + 0.06 * noise(SIZE, 4, rng)

    # Wind crust: a short step, pale on its edge and blue at its foot.
    drift = noise2(SIZE, 34, 12, rng) + 0.35 * noise(SIZE, 7, rng)
    step = (drift > 0.2).astype(np.float32)
    front = np.clip(blur(step - np.roll(step, 2, 0), 0.7) * 2, -1, 1)
    front *= np.clip(noise(SIZE, 29, rng) * 2 + 0.4, 0, 1)
    level += 0.34 * front
    height += 1.5 * step

    colour = ramp(level, SNOW).astype(np.float32)
    colour *= (1 + 0.025 * noise(SIZE, 2, rng))[..., None]
    pit = noise(SIZE, 3, rng)
    colour[pit > 0.62] *= 0.94
    colour[noise(SIZE, 2, rng) < -0.78] = rgb("cad1df")

    for _ in range(70):
        x, y = rng.uniform(0, SIZE, 2)
        stamp(colour, height, rng, x, y, rng.uniform(1.0, 1.7),
              lambda u, d, r, c: rgb("8c90a8") + 0 * u, 0.5, 0.92, 1.5, 0.3)
    for _ in range(30):
        path = walk(rng, int(rng.integers(5, 13)), 0.22)
        stroke(colour, height, rng, path, 0.8, rgb("807c88"), 0.6, 0.92)

    colour = flatten(colour.astype(np.float32), 15, 0.1)
    return quantise(colour, 32), to_height(height)
