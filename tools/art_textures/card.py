"""A cut-out card: leaves, twigs and berries painted large, then brought down with hard alpha."""

import numpy as np
from PIL import Image

from common import noise, quantise, ramp, rgb

SIZE = 128
SUPER = 4
BIG = SIZE * SUPER

# Half width, 0..1, along a leaf from stalk to tip.
SHAPES = {
    "ovate": lambda t: np.sin(np.pi * t**0.75) ** 0.85 * (1 - 0.25 * t**3),
    "round": lambda t: np.clip(1 - (2 * t - 1) ** 2, 0, 1) ** 0.5 * (1 - 0.3 * t**8),
    "lance": lambda t: np.sin(np.pi * t**0.8) ** 1.2,
    "heart": lambda t: np.sin(np.pi * t**0.55) ** 0.8 * (1 - 0.45 * t**2),
    "lobed": lambda t: np.sin(np.pi * t**0.8) ** 0.7 * (0.82 + 0.18 * np.cos(t * 19)),
}


class Card:
    def __init__(self, seed):
        self.rng = np.random.default_rng(seed)
        self.colour = np.zeros((BIG, BIG, 3), np.float32)
        self.alpha = np.zeros((BIG, BIG), bool)

    def window(self, x0, y0, x1, y1):
        """The part of the big picture round a box given in card texels, and its places."""
        def span(low, high):
            start = min(max(int(low * SUPER), 0), BIG)
            return slice(start, max(min(int(high * SUPER) + 2, BIG), start))

        cols, rows = span(x0, x1), span(y0, y1)
        y, x = np.mgrid[rows, cols].astype(np.float32)
        return (rows, cols), (x + 0.5) / SUPER, (y + 0.5) / SUPER

    def leaf(self, base, angle, length, stops, width=0.62, shape="ovate", level=None, shadow=0.68,
             veins=False, midrib=True):
        rng = self.rng
        reach = length * 1.2
        where, x, y = self.window(base[0] - reach, base[1] - reach, base[0] + reach, base[1] + reach)
        if x.size == 0:
            return
        wide = length * width
        bend = rng.uniform(-0.2, 0.2)
        dx, dy = x - base[0], y - base[1]
        c, s = np.cos(angle), np.sin(angle)
        u = (dx * c + dy * s) / length
        t = np.clip(u, 0, 1)
        v = -dx * s + dy * c - bend * length * np.sin(np.pi * t)
        half = np.nan_to_num(wide * 0.5 * SHAPES[shape](t))
        mask = (u > 0) & (u < 1) & (np.abs(v) < half)
        near = (u > -0.05) & (u < 1.08) & (np.abs(v) < half * 1.25 + 0.6)
        colour, alpha = self.colour[where], self.alpha[where]
        colour[near & ~mask & alpha] *= shadow
        across = v / np.maximum(half, 0.01)
        level = rng.uniform(0.2, 0.75) if level is None else level + rng.uniform(-0.14, 0.14)
        fold = rng.choice([0.08, 0.15, 0.3]) * rng.choice([-1, 1])
        lit = level + 0.34 * (t - 0.5) + fold * np.sign(across) - 0.18 * (np.abs(across) > 0.7)
        paint = ramp(lit, stops).astype(np.float32)
        if veins:
            vein = (((t * length - np.abs(v) * 0.9) / 6.5) % 1 < 0.16) & (np.abs(across) < 0.8)
            paint[vein] *= 1.22
        if midrib:
            rib = (np.abs(v) < max(0.55, length * 0.018)) & (t < 0.85)
            paint[rib] = ramp(np.float32(min(level + 0.45, 1)), stops)
        colour[mask] = paint[mask]
        alpha |= mask

    def line(self, a, b, width, dark, light=None, taper=0.45):
        """A straight stroke with round ends, width in card texels."""
        pad = width + 1
        where, x, y = self.window(min(a[0], b[0]) - pad, min(a[1], b[1]) - pad,
                                  max(a[0], b[0]) + pad, max(a[1], b[1]) + pad)
        if x.size == 0:
            return
        vx, vy = b[0] - a[0], b[1] - a[1]
        t = np.clip(((x - a[0]) * vx + (y - a[1]) * vy) / max(vx * vx + vy * vy, 1e-6), 0, 1)
        d = np.hypot(x - a[0] - t * vx, y - a[1] - t * vy)
        mask = d < width * (1 - taper * t)
        colour = self.colour[where]
        colour[mask] = rgb(dark)
        if light:
            colour[mask & (d < width * 0.45)] = rgb(light)
        self.alpha[where] |= mask

    def twig(self, a, b, sag, width, dark="3c2a1c", light="6c4c30", steps=8):
        """A curved twig; returns its points. `sag` is texels sideways at the middle."""
        a, b = np.array(a, float), np.array(b, float)
        d = b - a
        side = np.array([-d[1], d[0]]) / max(np.hypot(*d), 1e-6)
        points = [a + d * t + side * sag * 4 * t * (1 - t) for t in np.linspace(0, 1, steps + 1)]
        for i in range(steps):
            self.line(points[i], points[i + 1], width * (1 - 0.55 * i / steps), dark, light, 0.1)
        return points

    def disc(self, x, y, r, colour, spot=None):
        where, px, py = self.window(x - r - 1, y - r - 1, x + r + 1, y + r + 1)
        d = np.hypot(px - x, py - y)
        self.colour[where][d < r + 0.7] *= 0.6
        self.colour[where][d < r] = rgb(colour)
        if spot:
            self.colour[where][np.hypot(px - x + r * 0.3, py - y + r * 0.3) < r * 0.4] = rgb(spot)
        self.alpha[where] |= d < r

    def image(self):
        blocks = lambda a: a.reshape(SIZE, SUPER, SIZE, SUPER, -1).sum((1, 3))
        cover = blocks(self.alpha.astype(np.float32))[..., 0]
        colour = blocks(self.colour * self.alpha[..., None]) / np.maximum(cover, 1)[..., None]
        solid = clean(cover >= SUPER * SUPER / 2)
        for edge in (solid[:1], solid[-1:], solid[:, :1], solid[:, -1:]):
            edge[...] = False
        colour = bleed(colour, solid & (cover > 0))
        colour *= (1 + 0.1 * noise(SIZE, 2, self.rng) + 0.08 * noise(SIZE, 6, self.rng))[..., None]
        final = quantise(colour, 64)
        return Image.fromarray(np.dstack([final, np.where(solid, 255, 0).astype(np.uint8)]), "RGBA")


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
