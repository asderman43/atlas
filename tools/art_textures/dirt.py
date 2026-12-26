"""Trodden dry earth: crumbs, half-buried stones, roots and fine cracks."""

import numpy as np

from common import blob, blur, flatten, noise, quantise, ramp, rgb, to_height

SIZE = 512
EARTH = ["4a2e1a", "7a5030", "a87848"]
STONES = ["8c6844", "7a604a", "9a7650", "80583a", "857058", "664e3c"]


def scatter(count, rng):
    """Jittered grid positions: even spread, no clumps and no bald places."""
    n = int(np.ceil(np.sqrt(count)))
    cells = np.stack(np.meshgrid(np.arange(n), np.arange(n)), -1).reshape(-1, 2)
    points = (cells + rng.random(cells.shape)) * SIZE / n
    return rng.permutation(points)[:count]


def crumbs(colour, height, rng, count, radius, lift, spread):
    for cx, cy in scatter(count, rng):
        r = rng.uniform(*radius)
        rows, cols, d = blob(SIZE, cx, cy, r * rng.uniform(1, 1.5), r, rng.uniform(0, 3.2), rng, 0.4)
        inside = d < 1
        dome = np.sqrt(np.clip(1 - d * d, 0, 1))
        base = height[rows, cols]
        under = colour[rows, cols]
        foot = (d >= 1) & (d < 1.45)
        under[foot] *= 0.9
        tone = 1 + rng.uniform(-spread, spread)
        paint = under * (tone * (0.93 + 0.2 * dome))[..., None]
        colour[rows, cols] = np.where(inside[..., None], paint, under)
        height[rows, cols] = np.where(inside, base + lift * dome, base)


def pebbles(colour, height, rng, count, radius):
    grain = noise(SIZE, 2, rng)
    speck = noise(SIZE, 4, rng)
    for cx, cy in scatter(count, rng):
        r = radius[0] + (radius[1] - radius[0]) * rng.random() ** 2.2
        rx, ry, angle = r * rng.uniform(1, 1.45), r * rng.uniform(0.75, 1), rng.uniform(0, 3.2)
        rows, cols, d = blob(SIZE, cx, cy, rx, ry, angle, rng, 0.2)
        under = colour[rows, cols]
        # The foot is dark on every side: the stone sits in the earth.
        ring = np.clip((1.55 - d) / 0.55, 0, 1) * (d >= 1)
        under *= (1 - 0.42 * ring)[..., None]
        dome = np.sqrt(np.clip(1 - d * d, 0, 1))
        stone = rgb(STONES[rng.integers(len(STONES))]) * rng.uniform(0.88, 1.08)
        shade = 0.76 + 0.34 * np.minimum(dome * 1.4, 1)
        shade = shade + 0.13 * grain[rows, cols] + 0.09 * speck[rows, cols]
        paint = stone * shade[..., None]
        # Earth creeps over the low edge of some of it.
        buried = (d > 0.62) & (speck[rows, cols] < rng.uniform(-0.6, -0.05))
        inside = (d < 1) & ~buried
        colour[rows, cols] = np.where(inside[..., None], paint, under)
        height[rows, cols] = np.where(inside, height[rows, cols] + 1.2 + r * 0.45 * dome, height[rows, cols])


def stroke(colour, height, rng, points, width, paint, lift, halo):
    for i, (x, y) in enumerate(points):
        taper = 1 - 0.6 * i / len(points)
        w = max(width * taper, 0.75)
        rows, cols, d = blob(SIZE, x, y, w, w, 0, rng, 0)
        under = colour[rows, cols]
        if halo < 1:
            under[(d >= 1) & (d < 2)] *= halo ** 0.35
        inside = d < 1
        colour[rows, cols] = np.where(inside[..., None], paint, under)
        height[rows, cols] = np.where(inside, height[rows, cols] * 0.7 + lift, height[rows, cols])


def walk(rng, length, turn):
    x, y = rng.uniform(0, SIZE, 2)
    a = rng.uniform(0, 6.3)
    out = []
    for _ in range(length):
        a += rng.normal(0, turn)
        x, y = x + np.cos(a), y + np.sin(a)
        out.append((x, y))
    return out


def make(seed=7):
    rng = np.random.default_rng(seed)
    body = 0.5 + 0.16 * noise(SIZE, 9, rng) + 0.14 * noise(SIZE, 4, rng) + 0.07 * noise(SIZE, 23, rng)
    colour = ramp(body, EARTH).astype(np.float32)
    # Warmer and redder patches, small ones only, so no one spot is a landmark.
    warm = np.clip(noise(SIZE, 30, rng) * 1.6, -1, 1)[..., None]
    colour *= 1 + warm * np.array([0.05, 0.0, -0.05], dtype=np.float32)
    height = 2.0 * noise(SIZE, 16, rng) + 1.0 * noise(SIZE, 5, rng)

    crumbs(colour, height, rng, 3800, (1.3, 3.8), 1.3, 0.14)
    for _ in range(260):
        stroke(colour, height, rng, walk(rng, int(rng.integers(5, 24)), 0.45), 0.9,
               rgb("4a2e1a") * rng.uniform(0.85, 1.05), -1.8, 1)
    crumbs(colour, height, rng, 1500, (1.0, 2.4), 1.0, 0.22)
    # Trodden places: the crumbs are pressed flat there.
    trod = np.clip(noise(SIZE, 37, rng) * 2 + 0.1 + 0.5 * noise(SIZE, 9, rng), 0, 0.75)
    smooth = ramp(0.53 + 0.1 * noise(SIZE, 6, rng) + 0.08 * noise(SIZE, 3, rng), EARTH)
    colour[:] = colour * (1 - trod[..., None]) + smooth * trod[..., None]
    height *= 1 - 0.6 * trod
    pebbles(colour, height, rng, 720, (1.6, 6.4))
    for _ in range(58):
        path = walk(rng, int(rng.integers(10, 21)), 0.36)
        paint = rgb("946a42") * rng.uniform(0.86, 1.08)
        stroke(colour, height, rng, path, 1.15, paint, 2.0, 0.55)
        side = walk(rng, 7, 0.4)
        dx, dy = np.subtract(path[len(path) // 3], side[0])
        stroke(colour, height, rng, [(x + dx, y + dy) for x, y in side], 0.8, paint, 1.6, 0.7)

    grain = noise(SIZE, 2, rng)
    pit = noise(SIZE, 3, rng)
    colour *= (1 + 0.14 * grain)[..., None]
    colour[pit > 0.55] *= 0.8
    colour[pit < -0.66] *= 1.17
    cavity = height - blur(height, 4)
    colour *= (1 + np.clip(cavity * 0.075, -0.24, 0.1))[..., None]
    colour = flatten(colour, 20, 0.3)
    return quantise(colour, 32), to_height(height)
