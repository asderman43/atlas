"""A weathered rock face: big blocks of very unlike sizes, cracks every way, moss."""

import numpy as np

from common import blob, blur, flatten, noise, quantise, ramp, rgb, stroke, to_height, walk

SIZE = 512
ROCK = ["3b383d", "767372", "b1ada0"]
MOSS = ["3a5420", "58782a", "80a83c"]
# (how many to try for, smallest and largest radius in texels)
BLOCKS = [(9, 46, 62), (22, 24, 36), (60, 12, 20), (70, 6, 10)]


def seeds(rng):
    """Block centres thrown so that big blocks keep their room."""
    out = []
    for count, low, high in BLOCKS:
        placed = 0
        for _ in range(count * 60):
            x, y = rng.uniform(0, SIZE, 2)
            r = rng.uniform(low, high)
            near = any(
                np.hypot((x - a + 256) % SIZE - 256, (y - b + 256) % SIZE - 256) < 0.85 * (r + q)
                for a, b, q in out
            )
            if not near:
                out.append((x, y, r))
                placed += 1
            if placed == count:
                break
    return out


def blocks(u, v, rng):
    """Weighted cells with straight, turned sides: id, joint gap, place in the block."""
    best = np.full(u.shape, 1e9, np.float32)
    second = best.copy()
    ident = np.zeros(u.shape, np.int32)
    local = np.zeros((2,) + u.shape, np.float32)
    points = seeds(rng)
    for i, (x, y, r) in enumerate(points):
        dx = (u - x + 256) % SIZE - 256
        dy = (v - y + 256) % SIZE - 256
        a = rng.uniform(0, 3.15)
        c, s = np.cos(a), np.sin(a)
        stretch = rng.uniform(1.0, 1.45)
        p, q = np.abs(dx * c + dy * s) / stretch, np.abs(dy * c - dx * s) * stretch**0.5
        d = (np.maximum(np.maximum(p, q), (p + q) * 0.71) - r).astype(np.float32)
        closer = d < best
        second = np.where(closer, best, np.minimum(second, d))
        ident = np.where(closer, i, ident)
        local[0] = np.where(closer, dx / r, local[0])
        local[1] = np.where(closer, dy / r, local[1])
        best = np.where(closer, d, best)
    return ident, second - best, local, len(points)


def chips(colour, height, rng, count):
    """Broken facets: small patches a step lighter or darker, standing out or in."""
    for _ in range(count):
        cx, cy = rng.uniform(0, SIZE, 2)
        r = rng.uniform(2.5, 9)
        rows, cols, d = blob(SIZE, cx, cy, r * rng.uniform(1, 2), r, rng.uniform(0, 3.2), rng, 0.6)
        inside = d < 1
        step = rng.uniform(-0.2, 0.2)
        under = colour[rows, cols]
        under[(d >= 1) & (d < 1.3)] *= 0.9
        colour[rows, cols] = np.where(inside[..., None], under * (1 + step), under)
        height[rows, cols] += inside * step * 7


def make(seed=23):
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(np.float32)
    jag = lambda: 7 * noise(SIZE, 37, rng) + 4 * noise(SIZE, 13, rng) + 1.8 * noise(SIZE, 5, rng)
    ident, gap, local, count = blocks(x + jag(), y + jag(), rng)

    rand = rng.random((count, 4)).astype(np.float32)
    tone = rand[ident, 0]
    # Each block's face tips its own way.
    angle = rand[ident, 1] * 6.283
    tip = local[0] * np.cos(angle) + local[1] * np.sin(angle)
    level = 0.58 + 0.2 * (tone - 0.5) + 0.07 * tip
    level += 0.09 * noise(SIZE, 27, rng) + 0.13 * noise(SIZE, 9, rng) + 0.13 * noise(SIZE, 4, rng)
    colour = ramp(level, ROCK).astype(np.float32)

    # Warm ochre against cool grey, partly by block and partly in patches across them.
    warm = (rand[ident, 2] - 0.55) * 1.3 + 0.7 * noise(SIZE, 31, rng) + 0.6 * noise(SIZE, 13, rng)
    warm = np.clip(warm * 1.4, -1, 1)[..., None]
    colour *= 1 + np.where(warm > 0, warm * np.array([0.12, 0.01, -0.15], np.float32),
                           -warm * np.array([-0.07, -0.01, 0.1], np.float32)).astype(np.float32)

    height = 7 * tone + 3 * tip + 2 * noise(SIZE, 9, rng) + 1.2 * noise(SIZE, 3, rng)
    height += np.minimum(gap, 16) * 0.3
    chips(colour, height, rng, 850)

    wide = np.clip(2.8 + 4.0 * noise(SIZE, 39, rng) + 1.5 * noise(SIZE, 9, rng), 1.2, 9)
    joint = np.clip((wide - gap) / 1.6 + 0.35, 0, 1)
    rim = np.clip(1 - np.abs(gap - wide - 4) / 3.5, 0, 1) * np.clip(noise(SIZE, 23, rng) + 0.6, 0, 1)
    foot = np.clip(1 - (gap - wide) / 14, 0, 1)
    colour *= (1 + 0.2 * rim - 0.12 * foot * (1 - rim))[..., None]
    dark = rgb("3b383d") * 0.92
    colour = colour * (1 - joint[..., None] * 0.92) + dark * joint[..., None] * 0.92
    height -= joint * 9

    for _ in range(95):
        path = walk(rng, int(rng.integers(8, 40)), 0.13)
        stroke(colour, height, rng, path, rng.uniform(0.75, 1.2), dark * 1.45, -3, 0.82)

    moss = np.clip((noise(SIZE, 27, rng) + 0.8 * noise(SIZE, 9, rng) - 0.4) * 2.2, 0, 1)
    moss *= np.clip((wide + 11 - gap) / 9, 0, 1)
    moss *= np.clip((noise(SIZE, 3, rng) + 0.7 * noise(SIZE, 7, rng) + 0.55) * 2, 0, 1)
    green = ramp(0.45 + 0.4 * noise(SIZE, 4, rng) + 0.3 * noise(SIZE, 2, rng) - 0.3 * joint, MOSS)
    colour = colour * (1 - moss[..., None] * 0.93) + green * moss[..., None] * 0.93
    height += moss * 2.5

    grain = noise(SIZE, 2, rng)
    pit = noise(SIZE, 3, rng)
    colour *= (1 + 0.15 * grain)[..., None]
    colour[pit > 0.56] *= 0.74
    colour[pit < -0.64] *= 1.2
    cavity = height - blur(height, 5)
    colour *= (1 + np.clip(cavity * 0.04, -0.24, 0.14))[..., None]
    colour = flatten(colour.astype(np.float32), 19, 0.15)
    return quantise(colour, 32), to_height(height)
