"""A broadleaf clump: pointed leaves in three depths on a few twigs, hard alpha."""

import numpy as np
from PIL import Image

from common import noise, quantise, ramp, rgb

SIZE = 128
SUPER = 4
BIG = SIZE * SUPER
# Dark-to-light stops for the inner, middle and outer leaves.
DEPTHS = [
    ["123014", "1c4418", "2c5c1c"],
    ["1c4418", "3c7c20", "569a28"],
    ["2e6420", "579a28", "86bc34"],
]


def grid():
    y, x = np.mgrid[0:BIG, 0:BIG].astype(np.float32)
    return (x + 0.5) / SUPER, (y + 0.5) / SUPER


def leaf(x, y, base, angle, length, width, rng):
    """(mask, along 0..1, across -1..1) of one pointed, slightly bent leaf."""
    dx, dy = x - base[0], y - base[1]
    c, s = np.cos(angle), np.sin(angle)
    u = (dx * c + dy * s) / length
    v = -dx * s + dy * c
    t = np.clip(u, 0, 1)
    v = v - rng.uniform(-0.14, 0.14) * length * np.sin(np.pi * t)
    half = width * 0.5 * np.sin(np.pi * t**0.8) ** 0.8 * (1 - 0.25 * t**3)
    half *= 1 + 0.09 * (np.abs((t * length / 4.5) % 1 - 0.5) * 2 - 0.5)
    mask = (u > 0) & (u < 1) & (np.abs(v) < half)
    return mask, t, v / np.maximum(half, 0.01)


def paint_leaf(canvas, alpha, x, y, base, angle, length, rng, depth):
    mask, along, across = leaf(x, y, base, angle, length, length * rng.uniform(0.63, 0.77), rng)
    near, _, _ = leaf(x, y, (base[0], base[1]), angle, length * 1.1, length * 0.84, rng)
    canvas[near & ~mask & alpha] *= 0.74
    side = rng.choice([-1, 1])
    level = rng.uniform(0.36, 0.7) + 0.2 * (along - 0.5) + 0.15 * side * np.sign(across)
    level = level - 0.16 * (np.abs(across) > 0.72)
    colour = ramp(level, DEPTHS[depth])
    rib = (np.abs(across) * length * 0.29 < 0.55) & (along < 0.8)
    vein = (((along * length - np.abs(across) * 4.2) / 4.6) % 1 < 0.2) & (np.abs(across) < 0.75)
    colour[vein] *= 1.13
    colour[rib] = ramp(np.float32(min(1, 0.95)), DEPTHS[depth]) * (1.04 if depth == 2 else 1.1)
    canvas[mask] = colour[mask]
    alpha |= mask


def twig(canvas, alpha, x, y, a, b, width):
    ax, ay = a
    bx, by = b
    vx, vy = bx - ax, by - ay
    t = np.clip(((x - ax) * vx + (y - ay) * vy) / (vx * vx + vy * vy), 0, 1)
    d = np.hypot(x - ax - t * vx, y - ay - t * vy)
    mask = d < width * (1 - 0.5 * t)
    canvas[mask] = rgb("3c2a1c") * 1.05
    canvas[mask & (d < width * 0.35)] = rgb("6c4c30")
    alpha |= mask


def ring(rng, count, radius, centre=(64, 62)):
    """Points spread round the middle, with a lumpy outline."""
    start = rng.uniform(0, 6.3)
    for i in range(count):
        a = start + i * 6.283 / count + rng.uniform(-0.25, 0.25)
        r = radius * rng.uniform(0.75, 1.1) * (1 + 0.13 * np.sin(3 * a + 1.3))
        yield (centre[0] + np.cos(a) * r, centre[1] + np.sin(a) * r * 0.9), a


def clean(alpha, colour):
    """No one-texel holes and no lone texels."""
    for _ in range(3):
        p = np.pad(alpha.astype(int), 1)
        four = p[:-2, 1:-1] + p[2:, 1:-1] + p[1:-1, :-2] + p[1:-1, 2:]
        alpha = np.where(alpha, four >= 2, four >= 3)
    return alpha


def bleed(colour, known):
    """Clear texels take the nearby leaf colour, so mips give no fringe."""
    colour = colour.copy()
    known = known.copy()
    while not known.all():
        total = np.zeros_like(colour)
        count = np.zeros(known.shape, np.float32)
        for shift, axis in ((1, 0), (-1, 0), (1, 1), (-1, 1)):
            k = np.roll(known, shift, axis)
            total += np.roll(colour, shift, axis) * k[..., None]
            count += k
        new = ~known & (count > 0)
        colour[new] = total[new] / count[new][:, None]
        known |= new
    return colour


def make(seed=5):
    rng = np.random.default_rng(seed)
    x, y = grid()
    canvas = np.zeros((BIG, BIG, 3), np.float32)
    alpha = np.zeros((BIG, BIG), bool)

    for p, a in ring(rng, 13, 28):
        paint_leaf(canvas, alpha, x, y, p, a + rng.uniform(-0.7, 0.7), rng.uniform(28, 34), rng, 0)
    for p, a in ring(rng, 11, 12):
        paint_leaf(canvas, alpha, x, y, p, a + rng.uniform(-1, 1), rng.uniform(26, 32), rng, 0)

    hub = (62, 82)
    twig(canvas, alpha, x, y, (66, 122), hub, 2.6)
    for tip in ((24, 44), (60, 18), (104, 38), (112, 82), (16, 80)):
        twig(canvas, alpha, x, y, hub, tip, 1.5)

    for p, a in ring(rng, 16, 38):
        paint_leaf(canvas, alpha, x, y, p, a + rng.uniform(-0.6, 0.6), rng.uniform(25, 31), rng, 1)
    for p, a in ring(rng, 9, 17):
        paint_leaf(canvas, alpha, x, y, p, a + rng.uniform(-0.9, 0.9), rng.uniform(23, 29), rng, 1)
    for p, a in ring(rng, 4, 7, (62, 62)):
        paint_leaf(canvas, alpha, x, y, p, a + rng.uniform(-0.9, 0.9), rng.uniform(24, 28), rng, 1)
    # Across the middle, so the sky does not show through the heart of the clump.
    for base, a in (((50, 68), -0.9), ((76, 56), 2.5), ((64, 76), -1.9)):
        paint_leaf(canvas, alpha, x, y, base, a + rng.uniform(-0.2, 0.2), 28, rng, 1)
    for p, a in ring(rng, 12, 33, (64, 57)):
        paint_leaf(canvas, alpha, x, y, p, a + rng.uniform(-0.8, 0.8), rng.uniform(20, 26), rng, 2)
    for p, a in ring(rng, 5, 11, (60, 50)):
        paint_leaf(canvas, alpha, x, y, p, a + rng.uniform(-0.8, 0.8), rng.uniform(19, 23), rng, 2)

    blocks = lambda a: a.reshape(SIZE, SUPER, SIZE, SUPER, -1).sum((1, 3))
    cover = blocks(alpha.astype(np.float32))[..., 0]
    colour = blocks(canvas * alpha[..., None]) / np.maximum(cover, 1)[..., None]
    solid = clean(cover >= SUPER * SUPER / 2, colour)
    colour = bleed(colour, solid & (cover > 0))
    colour *= (1 + 0.09 * noise(SIZE, 2, rng) + 0.07 * noise(SIZE, 6, rng))[..., None]
    final = quantise(colour, 64)
    card = np.dstack([final, np.where(solid, 255, 0).astype(np.uint8)])
    # Centred on the card, so no leaf is cut by its side.
    return Image.fromarray(np.roll(card, -4, 1), "RGBA")
