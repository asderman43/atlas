"""Bark and plant skins, 128 texels square, wrapping both ways, the grain upright."""

import numpy as np

from common import blob, blur, noise, noise2, quantise, ramp, rgb, to_height

SIZE = 128


def finish(rng, colour, height, grain=0.1):
    colour *= (1 + grain * noise(SIZE, 2, rng))[..., None]
    colour *= (1 + np.clip((height - blur(height, 3)) * 0.035, -0.22, 0.14))[..., None]
    return quantise(colour.astype(np.float32), 32), to_height(height)


def patch(colour, height, rng, x, y, rx, ry, angle, paint, lift=0.0, rough=0.3):
    rows, cols, d = blob(SIZE, x, y, rx, ry, angle, rng, rough)
    inside = d < 1
    colour[rows, cols] = np.where(inside[..., None], paint, colour[rows, cols])
    height[rows, cols] += inside * lift


def grid():
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(np.float32)
    return x, y


def conifer():
    """Flaky red-brown plates between deep upright fissures."""
    rng = np.random.default_rng(101)
    x, y = grid()
    u = x + 4 * noise(SIZE, 21, rng) + 2 * noise(SIZE, 7, rng)
    v = y + 5 * noise(SIZE, 18, rng) + 2 * noise(SIZE, 6, rng)
    best, second = np.full(x.shape, 1e9, np.float32), np.full(x.shape, 1e9, np.float32)
    ident = np.zeros(x.shape, int)
    points = [((i + rng.uniform(0.15, 0.85)) * SIZE / 6, (j + rng.uniform(0, 1)) * SIZE / 4 + i * 13)
              for i in range(6) for j in range(4)]
    for n, (px, py) in enumerate(points):
        dx = (u - px + 64) % SIZE - 64
        dy = (v - py + 64) % SIZE - 64
        d = np.hypot(dx * 1.9, dy * 0.75).astype(np.float32)
        closer = d < best
        second = np.where(closer, best, np.minimum(second, d))
        ident = np.where(closer, n, ident)
        best = np.minimum(best, d)
    gap = second - best
    tone = rng.random(len(points)).astype(np.float32)[ident]
    level = 0.52 + 0.3 * (tone - 0.5) + 0.2 * noise(SIZE, 7, rng) + 0.22 * noise2(SIZE, 8, 3, rng)
    colour = ramp(level, ["3a2018", "6a3c28", "96603c"]).astype(np.float32)
    height = 4 * tone + np.minimum(gap, 10) * 0.8 + 2 * noise2(SIZE, 9, 4, rng)
    # Flakes: each lower edge lifts, pale above its own dark line.
    flake = (v + 9 * tone + 3 * noise(SIZE, 9, rng)) % 16
    colour[(flake < 2) & (gap > 6)] *= 0.72
    colour[(flake >= 14) & (gap > 6)] *= 1.16
    fissure = np.clip((7 - gap) / 4, 0, 1)[..., None]
    colour = colour * (1 - fissure) + rgb("2a1610") * fissure
    return finish(rng, colour, height)


def broadleaf():
    """Grey-brown upright ridges that fork, moss in some furrows."""
    rng = np.random.default_rng(102)
    x, _ = grid()
    wave = x / SIZE * 9 + 0.75 * noise2(SIZE, 18, 40, rng) + 0.3 * noise2(SIZE, 8, 14, rng)
    wave += 0.1 * noise(SIZE, 5, rng)
    ridge = np.abs((wave % 1) * 2 - 1).astype(np.float32)  # 1 at the furrow
    broken = np.clip((noise2(SIZE, 7, 4, rng) - 0.5) * 3, 0, 1)
    furrow = np.clip((ridge - 0.55) * 3 + broken * 0.8, 0, 1)
    level = 0.68 - 0.3 * ridge + 0.2 * noise2(SIZE, 5, 13, rng) + 0.16 * noise(SIZE, 4, rng)
    colour = ramp(level, ["3c2a1c", "6c4c30", "9c7850"]).astype(np.float32)
    colour = colour * (1 - furrow[..., None] * 0.85) + rgb("2c1e16") * furrow[..., None] * 0.85
    height = 7 * (1 - furrow) + 2 * noise(SIZE, 6, rng) - 2 * ridge
    moss = np.clip((noise(SIZE, 23, rng) + 0.6 * noise(SIZE, 7, rng) - 0.3) * 2.5, 0, 1)
    moss *= np.clip(furrow * 1.5 + (noise(SIZE, 3, rng) - 0.2), 0, 1)
    green = ramp(0.5 + 0.5 * noise(SIZE, 3, rng), ["3a5420", "58782a", "80a83c"])
    colour = colour * (1 - moss[..., None]) + green * moss[..., None]
    return finish(rng, colour, height)


def birch():
    """Chalk white with level black dashes, a few dark scars and violet-grey shade."""
    rng = np.random.default_rng(103)
    level = 0.72 + 0.2 * noise2(SIZE, 30, 12, rng) + 0.14 * noise2(SIZE, 14, 3, rng)
    colour = ramp(level, ["8e8a98", "c8c4b4", "cac8c0"]).astype(np.float32)
    height = 1.5 * noise2(SIZE, 14, 3, rng) + 4
    for i in range(46):
        x, y = rng.uniform(0, SIZE), (i + rng.uniform(0, 1)) * SIZE / 46
        long = rng.uniform(2.5, 10) * (1.6 if rng.random() < 0.15 else 1)
        patch(colour, height, rng, x, y - 1.6, long, 0.9, 0, rgb("cac8c0"), 0.8, 0.2)
        paint = rgb("2c2a2c") if rng.random() < 0.7 else rgb("6a6468")
        patch(colour, height, rng, x, y, long, rng.uniform(0.8, 1.5), 0, paint, -1.5, 0.35)
    for x, y in ((24, 30), (86, 88), (112, 14)):
        x, y = x + rng.uniform(-6, 6), y + rng.uniform(-6, 6)
        patch(colour, height, rng, x, y, 11, 3.2, 0, rgb("5c585c"), -1, 0.7)
        patch(colour, height, rng, x, y, 6, 3.6, 0, rgb("2c2a2c"), -2, 0.6)
    return finish(rng, colour, height, 0.07)


def snag():
    """Stripped silver wood: fine grain, long cracks, a broken stub or two."""
    rng = np.random.default_rng(104)
    x, y = grid()
    u = x + 5 * noise2(SIZE, 30, 48, rng)
    level = 0.58 + 0.24 * noise2(SIZE, 3, 30, rng) + 0.16 * noise2(SIZE, 9, 40, rng)
    level += 0.1 * noise(SIZE, 5, rng)
    level = level[y.astype(int), u.astype(int) % SIZE]
    colour = ramp(level, ["4c4644", "8c847c", "c4bcac"]).astype(np.float32)
    height = 5 * level
    for i in range(12):
        cx, cy = (i + rng.uniform(0, 1)) * SIZE / 12, rng.uniform(0, SIZE)
        long = int(rng.integers(18, 56))
        for k in range(long):
            cx += rng.normal(0, 0.45)
            wide = 0.75 + 1.0 * np.sin(np.pi * (k + 0.5) / long)
            patch(colour, height, rng, cx + 1.6, cy + k, 0.8, 1.2, 0, rgb("aca498"), 0.3, 0)
            patch(colour, height, rng, cx, cy + k, wide, 1.2, 0, rgb("453e3c"), -1.5, 0)
    for cx, cy in ((34, 40), (96, 100)):
        patch(colour, height, rng, cx, cy, 6, 8, 0.2, rgb("5c5450"), 2)
        patch(colour, height, rng, cx, cy + 1, 3, 4.5, 0.2, rgb("332e2e"), -3)
    return finish(rng, colour, height)


def jungle():
    """Smooth grey-brown with pale lichen blotches and a climbing vine."""
    rng = np.random.default_rng(105)
    level = 0.45 + 0.16 * noise2(SIZE, 16, 40, rng) + 0.16 * noise(SIZE, 9, rng)
    level += 0.1 * noise2(SIZE, 12, 3, rng)
    colour = ramp(level, ["384030", "707860", "a8ac88"]).astype(np.float32)
    height = 2 * level
    for _ in range(16):
        cx, cy = rng.uniform(0, SIZE, 2)
        paint = rgb(["9ca484", "a8ac88", "8c9c80"][rng.integers(3)])
        for _ in range(int(rng.integers(4, 12))):
            px, py = np.array([cx, cy]) + rng.normal(0, 4.5, 2)
            patch(colour, height, rng, px, py, rng.uniform(1.5, 4.5), rng.uniform(1.5, 3.5), 0, paint, 0.5, 0.6)
    # The vine winds once across over one height, so it wraps.
    for y in range(SIZE):
        cx = 46 + 22 * np.sin(y / SIZE * 2 * np.pi) + 7 * np.sin(y / SIZE * 6 * np.pi)
        patch(colour, height, rng, cx + 2.5, y, 3.6, 1.6, 0, rgb("2c3020"), 0, 0.1)
        patch(colour, height, rng, cx, y, 2.6, 1.6, 0, rgb("5c4c2c"), 3, 0.15)
        patch(colour, height, rng, cx - 1.2, y, 0.9, 1.2, 0, rgb("8c7844"), 0, 0)
        if y % 8 == 3:
            side = 1 if y % 16 < 8 else -1
            at = cx + side * 7
            patch(colour, height, rng, at, y, 6, 3.4, side * 0.5, rgb("0c4c30"), 4, 0.15)
            patch(colour, height, rng, at, y - 1, 4.5, 2, side * 0.5, rgb("1c8844"), 1, 0.15)
    return finish(rng, colour, height, 0.07)


def cactus():
    """Seven ribs with pale spine dots."""
    rng = np.random.default_rng(106)
    x, _ = grid()
    wave = (x / SIZE * 7 + 0.05 * noise2(SIZE, 20, 30, rng)) % 1
    round_ = np.sin(np.pi * wave).astype(np.float32)
    level = 0.12 + 0.62 * round_ + 0.14 * noise(SIZE, 6, rng) + 0.1 * noise2(SIZE, 3, 14, rng)
    colour = ramp(level, ["285030", "4f8a40", "90bc60"]).astype(np.float32)
    height = 8 * round_
    for rib in range(7):
        cx = (rib + 0.5) * SIZE / 7
        for k in range(9):
            cy = (k + 0.5 * (rib % 2)) * SIZE / 9 + rng.uniform(-2, 2)
            patch(colour, height, rng, cx, cy, 2.6, 2.6, 0, rgb("285030"), 0, 0.2)
            for a in (-2.5, -0.6, 1.6):
                patch(colour, height, rng, cx + 3 * np.cos(a), cy + 3 * np.sin(a), 2.6, 0.75, a, rgb("cac8a0"), 1, 0)
    return finish(rng, colour, height, 0.08)


def mushroom_stem():
    """Fibrous upright streaks."""
    rng = np.random.default_rng(107)
    level = 0.58 + 0.3 * noise2(SIZE, 3, 24, rng) + 0.2 * noise2(SIZE, 9, 48, rng)
    level += 0.12 * noise(SIZE, 11, rng)
    colour = ramp(level, ["806c50", "c8b890", "cac0a4"]).astype(np.float32)
    return finish(rng, colour, 5 * level, 0.07)


def mushroom_cap():
    """Red skin with fine grain, freckles and pale warts."""
    rng = np.random.default_rng(108)
    level = 0.5 + 0.2 * noise(SIZE, 27, rng) + 0.22 * noise(SIZE, 9, rng) + 0.2 * noise(SIZE, 3, rng)
    colour = ramp(level, ["7c1810", "bc3020", "ca6028"]).astype(np.float32)
    height = 2 * noise(SIZE, 6, rng)
    for _ in range(150):
        x, y = rng.uniform(0, SIZE, 2)
        patch(colour, height, rng, x, y, 1.1, 1.1, 0, rgb("7c1810"), 0, 0.2)
    for i in range(16):
        x = (i % 4 + rng.uniform(0.1, 0.9)) * 32 + 16 * (i // 4 % 2)
        y = (i // 4 + rng.uniform(0.1, 0.9)) * 32
        r = rng.uniform(2.5, 7)
        patch(colour, height, rng, x, y, r * 1.3, r * 1.2, 0, rgb("8c2014"), 0)
        patch(colour, height, rng, x, y - 1, r, r * 0.85, 0, rgb("cac4a8"), 4, 0.4)
    return finish(rng, colour, height, 0.08)


ALL = {
    "bark_conifer": conifer,
    "bark_birch": birch,
    "bark_broadleaf": broadleaf,
    "bark_snag": snag,
    "bark_jungle": jungle,
    "skin_cactus": cactus,
    "skin_mushroom_stem": mushroom_stem,
    "skin_mushroom_cap": mushroom_cap,
}
