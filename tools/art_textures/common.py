"""Wrapping noise, stamps and palettes. Everything here tiles and is seeded."""

import numpy as np
from PIL import Image

CEILING = np.array([0xCA, 0xD1, 0xDF], dtype=np.float32)


def rgb(text):
    return np.array([int(text[i : i + 2], 16) for i in (0, 2, 4)], dtype=np.float32)


def ramp(t, stops):
    """Colour along dark-to-light stops, t in 0..1."""
    t = np.clip(t, 0, 1) * (len(stops) - 1)
    i = np.minimum(t.astype(int), len(stops) - 2)
    f = (t - i)[..., None]
    s = np.stack([rgb(c) for c in stops])
    return s[i] * (1 - f) + s[i + 1] * f


def noise(size, cell, rng):
    """Smooth value noise in -1..1 with features about `cell` texels wide; wraps."""
    n = max(1, round(size / cell))
    grid = rng.random((n, n), dtype=np.float32) * 2 - 1
    pos = (np.arange(size) + 0.5) * n / size
    i = pos.astype(int)
    f = pos - i
    f = f * f * (3 - 2 * f)
    a, b = i % n, (i + 1) % n
    top = grid[a][:, a] * (1 - f) + grid[a][:, b] * f
    low = grid[b][:, a] * (1 - f) + grid[b][:, b] * f
    return (top * (1 - f)[:, None] + low * f[:, None]).astype(np.float32)


def blur(a, sigma):
    """Gaussian blur that wraps."""
    fy = np.fft.fftfreq(a.shape[0])[:, None]
    fx = np.fft.rfftfreq(a.shape[1])[None, :]
    g = np.exp(-2 * (np.pi * sigma) ** 2 * (fx**2 + fy**2))
    return np.fft.irfft2(np.fft.rfft2(a) * g, s=a.shape).astype(np.float32)


def blob(size, cx, cy, rx, ry, angle, rng, rough=0.25):
    """An irregular ellipse on the wrapping square: (rows, cols, d), d < 1 inside."""
    reach = int(max(rx, ry) * (1 + rough)) + 2
    xs = np.arange(int(cx) - reach, int(cx) + reach + 1)
    ys = np.arange(int(cy) - reach, int(cy) + reach + 1)
    dx, dy = xs[None, :] - cx, ys[:, None] - cy
    c, s = np.cos(angle), np.sin(angle)
    u, v = dx * c + dy * s, -dx * s + dy * c
    theta = np.arctan2(v / ry, u / rx)
    edge = 1.0
    for k in (2, 3, 5):
        edge = edge + rough * rng.uniform(-0.6, 0.6) * np.cos(k * theta + rng.uniform(0, 6.3))
    d = np.hypot(u / rx, v / ry) / edge
    return (ys % size)[:, None], (xs % size)[None, :], d.astype(np.float32)


def quantise(colour, count):
    """At most `count` colours, none above the ceiling, no dithering."""
    img = Image.fromarray(np.clip(colour, 1, CEILING).round().astype(np.uint8), "RGB")
    out = img.quantize(count, method=Image.Quantize.MEDIANCUT, kmeans=4, dither=Image.Dither.NONE)
    out = np.asarray(out.convert("RGB"), dtype=np.float32)
    return np.minimum(out, CEILING).astype(np.uint8)


def flatten(colour, sigma, keep):
    """Takes out brightness changes larger than `sigma` texels, keeping `keep` of them."""
    luma = colour @ np.array([0.3, 0.59, 0.11], dtype=np.float32)
    broad = blur(luma, sigma)
    target = luma.mean() + (broad - luma.mean()) * keep
    return colour * (target / np.maximum(broad, 1))[..., None]


def to_height(h):
    low, high = np.percentile(h, (0.5, 99.5))
    return (np.clip((h - low) / (high - low), 0, 1) * 255).astype(np.uint8)


def walk(rng, length, turn, start=None, heading=None):
    """A wandering line of points, one texel apart."""
    size = 512
    x, y = rng.uniform(0, size, 2) if start is None else start
    a = rng.uniform(0, 6.3) if heading is None else heading
    out = []
    for _ in range(length):
        a += rng.normal(0, turn)
        x, y = x + np.cos(a), y + np.sin(a)
        out.append((x, y))
    return out


def stroke(colour, height, rng, points, width, paint, lift, halo=1.0):
    """Paints a tapering line; `halo` under 1 darkens what is beside it."""
    for i, (x, y) in enumerate(points):
        w = max(width * (1 - 0.6 * i / len(points)), 0.72)
        rows, cols, d = blob(colour.shape[0], x, y, w, w, 0, rng, 0)
        under = colour[rows, cols]
        if halo < 1:
            under[(d >= 1) & (d < 2)] *= halo**0.35
        inside = d < 1
        colour[rows, cols] = np.where(inside[..., None], paint, under)
        height[rows, cols] = np.where(inside, height[rows, cols] * 0.7 + lift, height[rows, cols])
