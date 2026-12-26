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


LUMA = np.array([0.3, 0.59, 0.11], dtype=np.float32)


def noise2(size, cell_x, cell_y, rng):
    """`noise` with features longer one way than the other; wraps."""
    out = None
    axes = []
    for cell in (cell_y, cell_x):
        n = max(1, round(size / cell))
        pos = (np.arange(size) + 0.5) * n / size
        i = pos.astype(int)
        f = pos - i
        axes.append((n, i % n, (i + 1) % n, f * f * (3 - 2 * f)))
    (ny, a, b, fy), (nx, c, d, fx) = axes
    grid = rng.random((ny, nx), dtype=np.float32) * 2 - 1
    top = grid[a][:, c] * (1 - fx) + grid[a][:, d] * fx
    low = grid[b][:, c] * (1 - fx) + grid[b][:, d] * fx
    out = top * (1 - fy)[:, None] + low * fy[:, None]
    return out.astype(np.float32)


def flatten_hue(colour, sigma, keep):
    """Takes out changes of hue larger than `sigma` texels: a warm patch is a landmark too."""
    tint = colour - (colour @ LUMA)[..., None]
    for k in range(3):
        broad = blur(tint[..., k], sigma)
        colour[..., k] -= (broad - broad.mean()) * (1 - keep)
    return colour


def stamp(colour, height, rng, x, y, r, paint_of, lift, foot=0.9, long=1.5, rough=0.4, angle=None):
    """One lump: darker on the ground all round it, domed, coloured by `paint_of`."""
    angle = rng.uniform(0, 3.2) if angle is None else angle
    rows, cols, d = blob(colour.shape[0], x, y, r * rng.uniform(1, long), r, angle, rng, rough)
    under = colour[rows, cols]
    ring = np.clip((1.6 - d) / 0.6, 0, 1) * (d >= 1)
    under *= (1 - (1 - foot) * ring)[..., None]
    dome = np.sqrt(np.clip(1 - d * d, 0, 1))
    inside = d < 1
    colour[rows, cols] = np.where(inside[..., None], paint_of(under, dome, rows, cols), under)
    height[rows, cols] = np.where(inside, height[rows, cols] + lift * dome, height[rows, cols])


def grit(colour, rng, grain=0.15, dark=0.52, light=-0.62):
    """Fine grain, with pits and pale specks two or three texels wide."""
    size = colour.shape[0]
    colour *= (1 + grain * noise(size, 2, rng))[..., None]
    pit = noise(size, 3, rng)
    colour[pit > dark] *= 1 - grain * 1.6
    colour[pit < light] *= 1 + grain * 1.2


def cavity(colour, height, sigma, gain, low=-0.25, high=0.14):
    """Darkens what lies below its surroundings, from all sides alike."""
    colour *= (1 + np.clip((height - blur(height, sigma)) * gain, low, high))[..., None]


def band(size, short, long, rng):
    """Cloudy noise holding only features between `short` and `long` texels, unit spread; wraps."""
    freq = np.hypot(np.fft.fftfreq(size)[:, None], np.fft.rfftfreq(size)[None, :])
    freq[0, 0] = 1 / size
    keep = np.exp(-((freq * short) ** 4)) * (1 - np.exp(-((freq * long) ** 4))) / freq
    out = np.fft.irfft2(np.fft.rfft2(rng.standard_normal((size, size))) * keep, s=(size, size))
    return (out / out.std()).astype(np.float32)


def sample(a, x, y):
    """`a` read at other places, between texels; wraps."""
    size = a.shape[0]
    i, j = np.floor(x).astype(int), np.floor(y).astype(int)
    fx, fy = x - i, y - j
    i, j = i % size, j % size
    k, m = (i + 1) % size, (j + 1) % size
    return ((a[j, i] * (1 - fx) + a[j, k] * fx) * (1 - fy)
            + (a[m, i] * (1 - fx) + a[m, k] * fx) * fy).astype(np.float32)


def facets(size, cells, x, y, rng):
    """Broken-face cells on a jittered grid, read at (x, y); wraps.

    Gives the cell of each texel, its distance to the border with the next one, and the
    texel's offset from the cell's middle in cells.
    """
    step = size / cells
    sites = rng.random((cells, cells, 2)) * 0.9 + 0.05
    gx, gy = x / step, y / step
    bx, by = np.floor(gx).astype(int), np.floor(gy).astype(int)
    best = np.full(x.shape, 1e9, np.float32)
    second = best.copy()
    ident = np.zeros(x.shape, np.int32)
    off = np.zeros(x.shape + (2,), np.float32)
    for dj in range(-2, 3):
        for di in range(-2, 3):
            i, j = (bx + di) % cells, (by + dj) % cells
            ox = gx - (bx + di + sites[j, i, 0])
            oy = gy - (by + dj + sites[j, i, 1])
            d = np.hypot(ox, oy).astype(np.float32)
            near = d < best
            second = np.where(near, best, np.minimum(second, d))
            ident = np.where(near, j * cells + i, ident)
            off[near] = np.stack([ox[near], oy[near]], -1)
            best = np.where(near, d, best)
    return ident, (second - best) * step / 2, off
