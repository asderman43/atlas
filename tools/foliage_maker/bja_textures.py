"""Pictures for the bush, jungle tree and acacia: leaves and barks, drawn by script.

128 px, hard 1-bit alpha, the guide's colours, no painted sun. Row 0 is the top.
"""

import numpy as np

import textures as tx

S = tx.SIZE


def _hex(h):
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))


def _ramp(dark, mid, light):
    d, m, l = _hex(dark), _hex(mid), _hex(light)
    return [tx._mix(d, m, t) for t in (0, 0.35, 0.7)] + [tx._mix(m, l, t) for t in (0, 0.35, 0.65, 1.0)]


BUSH = _ramp("24481c", "4a8428", "90c040")
JUNGLE = _ramp("083c28", "10743c", "48bc48")
ACACIA = _ramp("44541c", "7c9028", "c0c450")


def _leaf(img, base, angle, length, half, ramp, tone, point=1.0):
    """One leaf from `base`: two halves of different tone, a lighter midrib, a darker edge."""
    yy, xx = np.mgrid[0:S, 0:S] + 0.5
    c, s = np.cos(angle), np.sin(angle)
    u = ((xx - base[0]) * c + (yy - base[1]) * s) / length
    v = -(xx - base[0]) * s + (yy - base[1]) * c
    w = half * np.sin(np.pi * np.clip(u, 0, 1) ** 0.8) ** point
    mask = (u > 0) & (u < 1) & (np.abs(v) <= w)
    top = len(ramp) - 1
    img[mask, :3] = ramp[min(tone, top)]
    img[mask & (v > 0), :3] = ramp[max(tone - 1, 0)]
    img[mask & (np.abs(v) > w - 1.1), :3] = ramp[max(tone - 2, 0)]
    img[mask & (np.abs(v) < 0.7) & (u < 0.8), :3] = ramp[min(tone + 1, top)]
    img[mask, 3] = 255


def _blank():
    return np.zeros((S, S, 4), np.uint8)


def _spot(rng, reach):
    a, r = rng.uniform(0, 2 * np.pi), reach * np.sqrt(rng.random())
    return 64 + np.cos(a) * r, 64 + np.sin(a) * r, a


def _cluster(seed, length, half, counts, reach, point):
    """A jagged round bunch of leaves, dark behind, light in front."""
    rng = np.random.default_rng(seed)
    img = _blank()
    for level, count in enumerate(counts):
        for i in range(count):
            x, y, out = _spot(rng, reach * (1.0, 0.92, 0.82)[level])
            a = out + rng.uniform(-1.0, 1.0)
            n = length * rng.uniform(0.8, 1.2)
            tone = (1, 3, 5)[level] + int(rng.integers(0, 2))
            _leaf(img, (x - np.cos(a) * n * 0.4, y - np.sin(a) * n * 0.4), a, n, half, BUSH, tone, point)
    return img


def round_leaves():
    return tx._bleed(tx._clean(_cluster(31, 25, 9.5, (26, 24, 16), 47, 0.6)))


def spiky_leaves():
    return tx._bleed(tx._clean(_cluster(37, 27, 4.8, (52, 46, 34), 47, 1.1)))


def berry_leaves():
    img = _cluster(41, 24, 9.0, (26, 22, 14), 47, 0.6)
    rng = np.random.default_rng(43)
    yy, xx = np.mgrid[0:S, 0:S] + 0.5
    for _ in range(9):
        x, y, _a = _spot(rng, 40)
        for dx, dy in ((0, 0), (9, 3), (3, 9)):
            d = np.hypot(xx - x - dx, yy - y - dy)
            img[d < 5.6] = (*_hex("6c1810"), 255)
            img[d < 4.4] = (*_hex("c83424"), 255)
            img[np.hypot(xx - x - dx + 1.5, yy - y - dy + 1.5) < 1.4] = (*_hex("ca7048"), 255)
    return tx._bleed(tx._clean(img))


def rosette():
    """Big glossy pointed leaves round a middle."""
    rng = np.random.default_rng(53)
    img = _blank()
    for level, (count, reach, tone) in enumerate(((7, 60, 1), (7, 58, 3), (5, 44, 5))):
        turn = level * 0.47
        for i in range(count):
            a = turn + i * 2 * np.pi / count + rng.uniform(-0.2, 0.2)
            _leaf(img, (64 + np.cos(a) * 3, 64 + np.sin(a) * 3), a, reach * rng.uniform(0.86, 1.02),
                  (15, 13.5, 11)[level], JUNGLE, tone + int(rng.integers(0, 2)), 0.85)
    return tx._bleed(tx._clean(img))


def vine():
    """A hanging strip: a thin winding stem, leaves in loose bunches. Root at the bottom row."""
    rng = np.random.default_rng(59)
    img = _blank()
    path = [(64 + 15 * np.sin(y / 14) + 6 * np.sin(y / 6), y) for y in range(124, 3, -5)]
    for a, b in zip(path, path[1:]):
        tx._line(img, a, b, 4.5, _hex("4c6428"))
    for p in path[1::2]:
        for _ in range(int(rng.integers(1, 4))):
            a = np.pi / 2 + rng.choice((-1, 1)) * rng.uniform(0.5, 1.9)
            _leaf(img, p, a, rng.uniform(13, 27), rng.uniform(5.5, 8.5), JUNGLE,
                  2 + int(rng.integers(0, 4)), 0.9)
    return tx._bleed(tx._clean(img))


def acacia_spray():
    """Many small fronds of paired leaflets, pointing every way, over one round patch."""
    rng = np.random.default_rng(61)
    img = _blank()
    for level, (tone, count, reach) in enumerate(((1, 16, 40), (3, 17, 42), (5, 12, 38))):
        for _ in range(count):
            x, y, out = _spot(rng, reach)
            a = out + rng.uniform(-1.2, 1.2)
            length = rng.uniform(22, 30)
            x, y = x - np.cos(a) * length * 0.45, y - np.sin(a) * length * 0.45
            for k in range(5):
                p = (x + np.cos(a) * length * k / 5, y + np.sin(a) * length * k / 5)
                for side in (-1, 1):
                    _leaf(img, p, a + side * 1.05, rng.uniform(8, 11), 2.9, ACACIA,
                          tone + int(rng.integers(0, 2)), 0.7)
            tx._line(img, (x, y), (x + np.cos(a) * length, y + np.sin(a) * length), 1.8, ACACIA[tone])
    return tx._bleed(tx._clean(img))


def furrowed_bark(dark, mid, light, seed=67):
    """Deep vertical furrows; wraps both ways."""
    rng = np.random.default_rng(seed)
    yy, xx = (np.mgrid[0:S, 0:S] + 0.5) * 2 * np.pi / S
    wob = 0.35 * np.sin(yy * 2 + np.sin(xx * 3)) + 0.2 * np.sin(yy * 5 + xx)
    ridge = np.sin(xx * 7 + wob * 2 + 1.3 * np.sin(yy * 3 + xx * 2))
    grain = np.repeat(np.repeat(rng.random((32, 64)), 4, 0), 2, 1)
    d, m, l = _hex(dark), _hex(mid), _hex(light)
    img = _blank()
    img[..., :3] = m
    img[ridge > 0.45, :3] = tx._mix(m, l, 0.35)
    img[(ridge > 0.2) & (grain > 0.85), :3] = tx._mix(m, l, 0.7)
    img[ridge < -0.35, :3] = tx._mix(d, m, 0.45)
    img[ridge < -0.85, :3] = d
    img[grain < 0.1, :3] = tx._mix(d, m, 0.4)
    img[..., 3] = 255
    return img


def mottled_bark():
    """Smooth jungle skin: round patches and pale lichen, a few rings."""
    rng = np.random.default_rng(71)
    yy, xx = np.mgrid[0:S, 0:S] + 0.5
    d, m, l = _hex("384030"), _hex("707860"), _hex("a8ac88")
    img = _blank()
    img[..., :3] = m
    for count, rad, col in ((26, 15, tx._mix(d, m, 0.55)), (20, 11, tx._mix(m, l, 0.45)),
                            (14, 7, l), (16, 4, d)):
        for _ in range(count):
            px, py = rng.random(2) * S
            dx = (xx - px + S / 2) % S - S / 2
            dy = (yy - py + S / 2) % S - S / 2
            rough = 1 + 0.3 * np.sin(np.arctan2(dy, dx) * 5 + px)
            img[np.hypot(dx, dy * 1.3) < rad * rough * rng.uniform(0.6, 1.1), :3] = col
    img[((yy + 3 * np.sin(xx * 2 * np.pi / S * 3)) % 32) < 2, :3] = tx._mix(d, m, 0.35)
    grain = np.repeat(np.repeat(rng.random((64, 64)), 2, 0), 2, 1)
    img[grain < 0.08, :3] = tx._mix(d, m, 0.4)
    img[..., 3] = 255
    return img


PICTURES = {
    "bush_round": round_leaves,
    "bush_spiky": spiky_leaves,
    "bush_berry": berry_leaves,
    "bush_bark": lambda: furrowed_bark("3c2a1c", "6c4c30", "9c7850"),
    "jungle_rosette": rosette,
    "jungle_vine": vine,
    "jungle_bark": mottled_bark,
    "acacia_spray": acacia_spray,
    "acacia_bark": lambda: furrowed_bark("4c2c1c", "885030", "b87c4c", 73),
}
