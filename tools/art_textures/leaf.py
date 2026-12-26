"""A broadleaf clump: ragged sprigs on showing twigs, three depths, hard alpha."""

import numpy as np
from PIL import Image

from common import noise, quantise, ramp, rgb

SIZE = 128
SUPER = 4
BIG = SIZE * SUPER
# Dark-to-light stops for the inner leaves, the middle ones and the tips.
DEPTHS = [
    ["0c240e", "143416", "1c4418"],
    ["1c4418", "31691e", "4c8c22"],
    ["3c7c20", "68a62c", "a4cc48"],
]
# Where each sprig ends; uneven on purpose, so the outline is ragged.
TIPS = [(17, 66), (28, 25), (62, 15), (101, 23), (110, 58), (102, 96), (30, 100), (76, 47)]
# Where on the stem each branch leaves it: not all from one knot.
ROOTS = [(59, 84), (60, 66), (62, 46), (61, 60), (60, 76), (58, 98), (58, 92), (61, 70)]


def leaf(x, y, base, angle, length, width, bend):
    """(mask, along 0..1, across -1..1) of one pointed, bent leaf."""
    dx, dy = x - base[0], y - base[1]
    c, s = np.cos(angle), np.sin(angle)
    u = (dx * c + dy * s) / length
    v = -dx * s + dy * c
    t = np.clip(u, 0, 1)
    v = v - bend * length * np.sin(np.pi * t)
    half = width * 0.5 * np.sin(np.pi * t**0.75) ** 0.85 * (1 - 0.25 * t**3)
    half *= 1 + 0.16 * (np.abs((t * length / 4.0) % 1 - 0.5) * 2 - 0.5)
    mask = (u > 0) & (u < 1) & (np.abs(v) < half)
    return mask, t, v / np.maximum(half, 0.01)


class Card:
    def __init__(self, rng):
        self.rng = rng
        y, x = np.mgrid[0:BIG, 0:BIG].astype(np.float32)
        self.x, self.y = (x + 0.5) / SUPER, (y + 0.5) / SUPER
        self.colour = np.zeros((BIG, BIG, 3), np.float32)
        self.alpha = np.zeros((BIG, BIG), bool)

    def leaf(self, base, angle, length, depth):
        rng = self.rng
        width = length * rng.uniform(0.5, 0.76)
        bend = rng.uniform(-0.2, 0.2)
        mask, along, across = leaf(self.x, self.y, base, angle, length, width, bend)
        near = leaf(self.x, self.y, base, angle, length * 1.1, width * 1.3, bend)[0]
        self.colour[near & ~mask & self.alpha] *= 0.66
        side = rng.choice([-1, 1])
        # Some leaves are folded: one half much darker than the other.
        fold = rng.choice([0.1, 0.16, 0.34])
        level = rng.uniform(0.2, 0.75) + 0.34 * (along - 0.5) + fold * side * np.sign(across)
        level = level - 0.2 * (np.abs(across) > 0.7)
        colour = ramp(level, DEPTHS[depth])
        vein = (((along * length - np.abs(across) * 4) / 4.4) % 1 < 0.2) & (np.abs(across) < 0.75)
        colour[vein] *= 1.14
        rib = (np.abs(across) * width * 0.5 < 0.55) & (along < 0.82)
        colour[rib] = ramp(np.float32(1), DEPTHS[depth]) * 1.06
        self.colour[mask] = colour[mask]
        self.alpha |= mask

    def twig(self, a, b, width):
        ax, ay = a
        vx, vy = b[0] - ax, b[1] - ay
        t = np.clip(((self.x - ax) * vx + (self.y - ay) * vy) / (vx * vx + vy * vy), 0, 1)
        d = np.hypot(self.x - ax - t * vx, self.y - ay - t * vy)
        mask = d < width * (1 - 0.45 * t)
        self.colour[mask] = rgb("3c2a1c")
        self.colour[mask & (d < width * 0.4)] = rgb("7a5838")
        self.alpha |= mask


def along(a, b, t, off=0.0):
    """A point on the way from a to b, `off` texels to its side."""
    d = np.subtract(b, a).astype(float)
    side = np.array([-d[1], d[0]]) / np.hypot(*d)
    return tuple(np.add(a, d * t) + side * off)


def sprig(card, i, depth, spots):
    """Leaves in pairs up the end of one branch, each at its own slant."""
    rng = card.rng
    tip = TIPS[i]
    knee = along(ROOTS[i], tip, 0.5, rng.uniform(-6, 6))
    heading = np.arctan2(tip[1] - knee[1], tip[0] - knee[0])
    for t, side, length in spots:
        base = along(knee, tip, t)
        angle = heading + side * rng.uniform(0.5, 1.35) + rng.uniform(-0.2, 0.2)
        card.leaf(base, angle, length * rng.uniform(0.85, 1.15), depth)


def branches(card, rng):
    card.twig((57, 114), (59, 84), 2.6)
    card.twig((59, 84), (62, 46), 1.9)
    for root, tip in zip(ROOTS, TIPS):
        knee = along(root, tip, 0.5, rng.uniform(-6, 6))
        card.twig(root, knee, 1.5)
        card.twig(knee, along(knee, tip, 0.9), 1.1)


def clean(alpha):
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


def make(seed=9):
    rng = np.random.default_rng(seed)
    card = Card(rng)
    # Inner leaves: dark, round the middle of each branch.
    for root, tip in zip(ROOTS, TIPS):
        for _ in range(4):
            base = along(root, tip, rng.uniform(0.2, 0.55), rng.uniform(-7, 7))
            card.leaf(base, rng.uniform(0, 6.3), rng.uniform(19, 26), 0)
    branches(card, rng)
    order = rng.permutation(len(TIPS))
    for i in order:
        sprig(card, i, 1, [(0.0, -1, 24), (0.15, 1, 23), (0.35, -1, 23), (0.5, 1, 22), (0.65, -1, 20)])
    for i in rng.permutation(len(TIPS)):
        # Two or three leaves at each end, never the same trefoil.
        ends = [(rng.uniform(0.62, 0.8), -1, 19), (rng.uniform(0.7, 0.9), 1, 18), (0.9, rng.uniform(-0.8, 0.8), 18)]
        sprig(card, i, 2, [ends[k] for k in rng.permutation(3)[: 2 + i % 2]])
    # Loose leaves over the middle, to break up the spokes of the twigs.
    for base in ((44, 64), (72, 78), (52, 50), (50, 88), (84, 68), (38, 48), (80, 38), (68, 60)):
        card.leaf(base, rng.uniform(0, 6.3), rng.uniform(19, 23), 1)

    blocks = lambda a: a.reshape(SIZE, SUPER, SIZE, SUPER, -1).sum((1, 3))
    cover = blocks(card.alpha.astype(np.float32))[..., 0]
    colour = blocks(card.colour * card.alpha[..., None]) / np.maximum(cover, 1)[..., None]
    solid = clean(cover >= SUPER * SUPER / 2)
    colour = bleed(colour, solid & (cover > 0))
    colour *= (1 + 0.1 * noise(SIZE, 2, rng) + 0.08 * noise(SIZE, 6, rng))[..., None]
    final = quantise(colour, 64)
    card = np.dstack([final, np.where(solid, 255, 0).astype(np.uint8)])
    # Centred on the card, so no leaf is cut by its side.
    return Image.fromarray(np.roll(card, (4, 2), (0, 1)), "RGBA")
