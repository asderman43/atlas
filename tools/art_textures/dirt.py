"""Trodden earth: stone drifts, smooth paths, cracks, roots, dry grass and leaves."""

import numpy as np

from common import blob, blur, flatten, noise, quantise, ramp, rgb, stroke, to_height, walk

SIZE = 512
EARTH = ["4a2e1a", "7a5030", "a87848"]
STONES = ["887460", "726254", "9a7e58", "785a3a", "90846f", "5e524a", "a49076"]
STRAW = ["b19339", "cabc68", "8c7c30", "687028"]
LEAVES = ["8a4a1c", "a2711e", "6a3a18", "a88c48"]


def stamp(colour, height, rng, x, y, r, paint_of, lift, foot=0.9, long=1.5, rough=0.4):
    """One lump: darker on the ground all round it, domed, coloured by `paint_of`."""
    rows, cols, d = blob(SIZE, x, y, r * rng.uniform(1, long), r, rng.uniform(0, 3.2), rng, rough)
    under = colour[rows, cols]
    ring = np.clip((1.6 - d) / 0.6, 0, 1) * (d >= 1)
    under *= (1 - (1 - foot) * ring)[..., None]
    dome = np.sqrt(np.clip(1 - d * d, 0, 1))
    inside = d < 1
    colour[rows, cols] = np.where(inside[..., None], paint_of(under, dome, rows, cols), under)
    height[rows, cols] = np.where(inside, height[rows, cols] + lift * dome, height[rows, cols])


def crumbs(colour, height, rng, trod, count, radius, spread):
    placed = 0
    while placed < count:
        x, y = rng.uniform(0, SIZE, 2)
        if rng.random() < trod[int(y), int(x)] * 0.95:
            continue
        placed += 1
        tone = 1 + rng.uniform(-spread, spread)
        stamp(colour, height, rng, x, y, rng.uniform(*radius),
              lambda u, dome, r, c: u * (tone * (0.9 + 0.3 * dome))[..., None], 1.6, 0.82)


def pebble_places(rng, trod):
    """(x, y, radius): drifts round a big stone, and a few strays."""
    out = []
    for _ in range(55):
        cx, cy = rng.uniform(0, SIZE, 2)
        out.append((cx, cy, rng.uniform(4.2, 6.4)))
        spread = rng.uniform(7, 19)
        for _ in range(int(rng.integers(4, 19))):
            x, y = (np.array([cx, cy]) + rng.normal(0, spread, 2)) % SIZE
            out.append((x, y, 1.2 + 3.6 * rng.random() ** 3))
    out += [(*rng.uniform(0, SIZE, 2), 1.1 + 4 * rng.random() ** 3) for _ in range(150)]
    return [p for p in out if rng.random() > trod[int(p[1]), int(p[0])] * 0.85]


def pebbles(colour, height, rng, trod):
    grain = noise(SIZE, 2, rng)
    speck = noise(SIZE, 4, rng)
    for x, y, r in pebble_places(rng, trod):
        stone = rgb(STONES[rng.integers(len(STONES))]) * rng.uniform(0.85, 1.08)

        def paint(under, dome, rows, cols):
            shade = 0.68 + 0.42 * np.minimum(dome * 1.4, 1)
            shade = shade + 0.17 * grain[rows, cols] + 0.13 * speck[rows, cols]
            return stone * shade[..., None]

        stamp(colour, height, rng, x, y, r, paint, 1.5 + r * 0.5, 0.52, 1.5, 0.28)


def cracks(colour, height, rng):
    dark = rgb("4a2e1a") * 0.72
    for _ in range(75):
        path = walk(rng, int(rng.integers(18, 58)), 0.3)
        stroke(colour, height, rng, path, rng.uniform(1.0, 1.7), dark, -3.5, 0.8)
        for _ in range(int(rng.integers(1, 4))):
            at = int(rng.integers(len(path)))
            side = walk(rng, int(rng.integers(6, 20)), 0.35, path[at])
            stroke(colour, height, rng, side, 0.9, dark * 1.15, -2)


def roots(colour, height, rng):
    for _ in range(24):
        heading = rng.uniform(0, 6.3)
        path = walk(rng, int(rng.integers(26, 62)), 0.2, heading=heading)
        paint = rgb("b4946a") * rng.uniform(0.82, 1.02)
        stroke(colour, height, rng, path, rng.uniform(1.7, 2.4), paint, 2.5, 0.42)
        for at in rng.integers(5, len(path) - 4, int(rng.integers(1, 4))):
            side = walk(rng, int(rng.integers(8, 20)), 0.28, path[at], heading + rng.choice([-1, 1]))
            stroke(colour, height, rng, side, 1.0, paint * 0.92, 1.8, 0.55)


def dead_leaves(colour, height, rng):
    for _ in range(34):
        cx, cy = rng.uniform(0, SIZE, 2)
        for _ in range(int(rng.integers(1, 5))):
            x, y = (np.array([cx, cy]) + rng.normal(0, 9, 2)) % SIZE
            tint = rgb(LEAVES[rng.integers(len(LEAVES))]) * rng.uniform(0.9, 1.12)
            r = rng.uniform(2.6, 4.2)
            stamp(colour, height, rng, x, y, r,
                  lambda u, dome, rows, cols: tint * (0.85 + 0.25 * dome)[..., None], 1.5, 0.6, 2.2, 0.3)
            stem = walk(rng, int(r * 2), 0.12, (x - r, y))
            stroke(colour, height, rng, stem, 0.7, tint * 0.6, 1.0)


def grass_wisps(colour, height, rng):
    for _ in range(120):
        x, y = rng.uniform(0, SIZE, 2)
        tint = rgb(STRAW[rng.integers(len(STRAW))])
        stamp(colour, height, rng, x, y, rng.uniform(2, 3.5), lambda u, d, r, c: u * 0.7, 0.5)
        lean = rng.uniform(0, 6.3)
        for _ in range(int(rng.integers(5, 11))):
            heading = lean + rng.uniform(-1.7, 1.7)
            blade = walk(rng, int(rng.integers(5, 14)), 0.14, (x, y), heading)
            stroke(colour, height, rng, blade, 1.0, tint * rng.uniform(0.82, 1.12), 2.0, 0.75)


def make(seed=31):
    rng = np.random.default_rng(seed)
    trod = noise(SIZE, 51, rng) * 1.5 + 0.8 * noise(SIZE, 23, rng) + 0.35 * noise(SIZE, 9, rng)
    trod = np.clip((trod - 0.1) * 1.8, 0, 1)

    body = 0.46 + 0.2 * noise(SIZE, 9, rng) + 0.18 * noise(SIZE, 4, rng) + 0.1 * noise(SIZE, 27, rng)
    flat = 0.54 + 0.07 * noise(SIZE, 17, rng) + 0.08 * noise(SIZE, 5, rng)
    colour = ramp(body * (1 - trod) + flat * trod, EARTH).astype(np.float32)
    warm = np.clip(noise(SIZE, 30, rng) * 1.6, -1, 1)[..., None]
    colour *= 1 + warm * np.array([0.06, 0.0, -0.06], np.float32)
    height = (2.0 * noise(SIZE, 16, rng) + 1.2 * noise(SIZE, 5, rng)) * (1 - 0.7 * trod)

    crumbs(colour, height, rng, trod, 2600, (1.4, 4.6), 0.24)
    crumbs(colour, height, rng, trod, 2400, (0.9, 2.0), 0.34)
    cracks(colour, height, rng)
    pebbles(colour, height, rng, trod)
    roots(colour, height, rng)
    dead_leaves(colour, height, rng)
    grass_wisps(colour, height, rng)

    # Grit: fine grain everywhere, gentler where feet have worn it smooth.
    rough = 1 - 0.55 * trod
    grain = noise(SIZE, 2, rng) * rough
    pit = noise(SIZE, 3, rng) * (1 - 0.2 * trod)
    colour *= (1 + 0.2 * grain)[..., None]
    colour[pit > 0.5] *= 0.72
    colour[pit < -0.62] *= 1.27
    cavity = height - blur(height, 4)
    colour *= (1 + np.clip(cavity * 0.08, -0.28, 0.14))[..., None]
    colour = flatten(colour, 20, 0.2)
    return quantise(colour, 32), to_height(height)
