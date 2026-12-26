"""Old wind-packed snow: soft drifts, blue hollows, crust edges, grain, a little litter."""

import numpy as np

from common import (band, flatten, noise, quantise, ramp, rgb, sample, stamp, stroke,
                    to_height, walk)

SIZE = 512
SNOW = ["9cacc8", "bcc8dc", "cad1df"]


def drawn(rng, angle, along, across):
    """Noise whose features are about `along` by `across` texels, turned by `angle`; wraps."""
    fy = np.fft.fftfreq(SIZE)[:, None]
    fx = np.fft.rfftfreq(SIZE)[None, :]
    u = fx * np.cos(angle) + fy * np.sin(angle)
    v = -fx * np.sin(angle) + fy * np.cos(angle)
    keep = np.exp(-((u * along) ** 2) - (np.abs(v) * across - 1) ** 2 * 3)
    out = np.fft.irfft2(np.fft.rfft2(rng.standard_normal((SIZE, SIZE))) * keep, s=(SIZE, SIZE))
    return (out / out.std()).astype(np.float32)


def make(seed=63):
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(np.float32)
    # The wind drew everything out one way, on a slant, and bent it.
    wx = x + 9 * band(SIZE, 40, 140, rng) + 1.0 * band(SIZE, 14, 40, rng)
    wy = y + 9 * band(SIZE, 40, 140, rng) + 1.0 * band(SIZE, 14, 40, rng)
    drift = sample(drawn(rng, 0.38, along=150, across=58), wx, wy)
    small = sample(drawn(rng, 0.5, along=50, across=24), wx, wy)
    # Rounded backs with narrow blue troughs.
    swell = np.tanh(1.2 * drift)
    height = 5 * swell + 1.5 * small + 0.6 * noise(SIZE, 6, rng)

    level = 0.66 + 0.22 * swell + 0.055 * small
    # Lee edges: blue just below a drift's back, pale on it.
    lip = np.clip((drift - np.roll(drift, (-7, 2), (0, 1))) * 1.7, -1, 1)
    level += 0.13 * lip
    level += 0.03 * noise(SIZE, 4, rng)

    colour = ramp(level, SNOW).astype(np.float32)
    colour *= (1 + 0.018 * noise(SIZE, 2, rng))[..., None]
    pit = noise(SIZE, 3, rng)
    colour[pit > 0.68] *= 0.955
    colour[noise(SIZE, 2, rng) < -0.8] = rgb("cad1df")

    for _ in range(30):
        px, py = rng.uniform(0, SIZE, 2)
        stamp(colour, height, rng, px, py, rng.uniform(0.9, 1.4),
              lambda u, d, r, c: rgb("8c90a8") + 0 * u, 0.5, 0.95, 1.5, 0.3)
    for _ in range(9):
        path = walk(rng, int(rng.integers(5, 11)), 0.22)
        stroke(colour, height, rng, path, 0.75, rgb("8a889a"), 0.6, 0.95)

    colour = flatten(colour.astype(np.float32), 45, 0.25)
    return quantise(colour, 32), to_height(height)
