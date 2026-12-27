"""Pictures for the birch and the broadleaf: two leaf clumps and a bark each, drawn by script.

Same layout as textures.py: 128 px, hard 1-bit alpha, layers 0 and 1 leaves, 2 bark,
a clump's base at the bottom. The colours are the art guide's.
"""

import numpy as np

import textures as tx

SIZE = tx.SIZE


def _rgb(hexa):
    return tuple(int(hexa[i:i + 2], 16) for i in (0, 2, 4))


def _mix(a, b, t):
    return tuple(int(round(x + (y - x) * t)) for x, y in zip(a, b))


def _ramp(dark, mid, light):
    dark, mid, light = _rgb(dark), _rgb(mid), _rgb(light)
    return ([_mix(dark, mid, t) for t in (0, 0.35, 0.7)]
            + [_mix(mid, light, t) for t in (0, 0.3, 0.6, 1.0)])


BIRCH = _ramp("2e5816", "649a26", "aaca48")
BROAD = _ramp("1c4418", "3c7c20", "86bc34")


def _leaf(img, centre, angle, length, width, colour, rib, point=0.35):
    """One leaf: an oval, pointed at the tip, with a darker midrib."""
    yy, xx = np.mgrid[0:SIZE, 0:SIZE] + 0.5
    dx, dy = xx - centre[0], yy - centre[1]
    u = (dx * np.cos(angle) + dy * np.sin(angle)) / (length / 2)
    v = (-dx * np.sin(angle) + dy * np.cos(angle)) / (width / 2)
    mask = (np.abs(u) <= 1) & (np.abs(v) <= np.sqrt(np.clip(1 - u * u, 0, 1)) * (1 - point * np.clip(u, 0, 1)))
    img[mask, :3] = colour
    img[mask, 3] = 255
    if rib is not None:
        img[mask & (np.abs(v) * width / 2 < 0.8) & (u < 0.5), :3] = rib


def _finish(img, ramp):
    img = tx._bleed(tx._clean(img))
    img[(img[..., 3] == 0) & (img[..., :3] == tx.MID).all(axis=2), :3] = ramp[3]
    return img


def _birch_spray(seed, threads, spread, leaf):
    """Small round leaves strung on threads that fan from the base."""
    rng = np.random.default_rng(seed)
    img = np.zeros((SIZE, SIZE, 4), np.uint8)
    strings = []
    for i in range(threads):
        side = (i + 0.5) / threads * 2 - 1
        end = (64 + side * spread + rng.uniform(-6, 6), rng.uniform(10, 34) + 30 * side * side)
        mid = (64 + side * spread * 0.75, 74 + rng.uniform(-8, 8))
        strings.append((mid, end))
    for level in (0, 1, 2):
        for mid, end in strings:
            tx._line(img, (64, 125), mid, 2.6, BIRCH[0])
            tx._line(img, mid, end, 2.0, BIRCH[0])
            n = 9 - level
            for j in range(n):
                t = (j + 0.6 + 0.3 * level) / n
                p = [(1 - t) ** 2 * a + 2 * t * (1 - t) * b + t * t * c for a, b, c in zip((64, 118), mid, end)]
                p = (p[0] + rng.uniform(-8, 8), p[1] + rng.uniform(-5, 5))
                if level == 0:
                    colour = BIRCH[rng.integers(0, 2)]
                else:
                    colour = BIRCH[min(int((1 if level == 1 else 2) + 2.4 * t + rng.random() * 2), 6)]
                size = leaf * rng.uniform(0.8, 1.2)
                _leaf(img, p, rng.uniform(0, 2 * np.pi), size, size * 0.78, colour,
                      None if level == 0 else _mix(colour, BIRCH[0], 0.3))
    return _finish(img, BIRCH)


def _broad_cluster(seed, squash, leaf):
    """A lobed rosette of broad leaves; `squash` below 1 shows them edge on."""
    rng = np.random.default_rng(seed)
    img = np.zeros((SIZE, SIZE, 4), np.uint8)
    tx._line(img, (64, 125), (64, 70), 4.0, BROAD[0])
    for level, (count, reach) in enumerate(((17, 44), (17, 45), (13, 29), (7, 13))):
        for i in range(count):
            a = i * 2 * np.pi / count + level * 0.7 + rng.uniform(-0.2, 0.2)
            r = reach * rng.uniform(0.75, 1.12)
            p = (64 + np.cos(a) * r, 62 + np.sin(a) * r * (0.6 + 0.4 * squash))
            base = (0, 2, 3, 4)[level]
            colour = BROAD[min(base + int(rng.integers(0, 3)), 6)]
            size = leaf * rng.uniform(0.85, 1.15)
            turn = a + rng.uniform(-0.6, 0.6)
            if squash < 1:
                turn = rng.uniform(-0.5, 0.5) + (np.pi if np.cos(a) < 0 else 0)
            if level:  # a dark edge parts the leaf from those under it
                _leaf(img, (p[0], p[1] + 2), turn, size + 3, size * 0.68 * squash + 3, BROAD[1], None)
            _leaf(img, p, turn, size, size * 0.68 * squash, colour, _mix(colour, BROAD[0], 0.35))
    return _finish(img, BROAD)


def _birch_bark(seed):
    """White, with short black level dashes and a few grey bands. Wraps both ways."""
    rng = np.random.default_rng(seed)
    img = np.zeros((SIZE, SIZE, 4), np.uint8)
    white, bright, dark = _rgb("c8c4b4"), _rgb("cac8c0"), _rgb("2c2a2c")
    img[..., :3] = white
    img[..., 3] = 255
    grain = np.repeat(np.repeat(rng.random((32, 16)), 4, 0), 8, 1)
    img[grain > 0.7, :3] = bright
    img[grain < 0.18, :3] = _mix(white, dark, 0.2)
    yy, xx = np.mgrid[0:SIZE, 0:SIZE]

    def dash(n, long, tall, colour):
        for _ in range(n):
            px, py = rng.random(2) * SIZE
            w, h = rng.uniform(*long), rng.uniform(*tall)
            dx = (xx - px + SIZE / 2) % SIZE - SIZE / 2
            dy = (yy - py + SIZE / 2) % SIZE - SIZE / 2
            img[(dx / (w / 2)) ** 2 + (dy / (h / 2)) ** 2 < 1, :3] = colour

    dash(16, (14, 34), (3, 5), _mix(white, dark, 0.45))
    dash(19, (10, 36), (3, 6), dark)
    dash(3, (30, 50), (6, 9), dark)
    return img


def _broad_bark(seed):
    """Deep vertical furrows with a little moss. Wraps both ways."""
    rng = np.random.default_rng(seed)
    dark, mid, light, moss = _rgb("3c2a1c"), _rgb("6c4c30"), _rgb("9c7850"), _rgb("58782a")
    yy, xx = np.mgrid[0:SIZE, 0:SIZE] + 0.5
    wave = (np.sin(yy * 2 * np.pi / SIZE * 2 + np.sin(xx * 2 * np.pi / SIZE * 3) * 2) * 3.5
            + np.sin(yy * 2 * np.pi / SIZE * 5 + xx * 2 * np.pi / SIZE * 2) * 1.5)
    ridge = np.sin((xx + wave) * 2 * np.pi / SIZE * 7)
    img = np.zeros((SIZE, SIZE, 4), np.uint8)
    img[..., :3] = mid
    img[ridge > 0.55, :3] = light
    img[ridge < -0.45, :3] = _mix(dark, mid, 0.4)
    img[ridge < -0.8, :3] = dark
    grain = np.repeat(np.repeat(rng.random((32, 64)), 4, 0), 2, 1)
    img[(grain > 0.85) & (ridge > -0.45), :3] = _mix(mid, light, 0.5)
    img[(grain < 0.12), :3] = _mix(dark, mid, 0.5)
    patch = np.repeat(np.repeat(rng.random((16, 16)), 8, 0), 8, 1)
    img[(patch > 0.93) & (grain > 0.35) & (ridge > -0.45), :3] = moss
    img[..., 3] = 255
    return img


def _deadwood(seed):
    """Bark gone: pale grey wood, long grain and a few dark splits. Wraps both ways."""
    rng = np.random.default_rng(seed)
    dark, mid, light = _rgb("58504a"), _rgb("9c948a"), _rgb("c4bcac")
    yy, xx = np.mgrid[0:SIZE, 0:SIZE] + 0.5
    wave = np.sin(yy * 2 * np.pi / SIZE + np.sin(xx * 2 * np.pi / SIZE * 2)) * 4
    ridge = np.sin((xx + wave) * 2 * np.pi / SIZE * 9)
    img = np.zeros((SIZE, SIZE, 4), np.uint8)
    img[..., :3] = mid
    img[ridge > 0.3, :3] = light
    img[ridge < -0.75, :3] = _mix(dark, mid, 0.45)
    grain = np.repeat(np.repeat(rng.random((16, 64)), 8, 0), 2, 1)
    img[grain > 0.82, :3] = light
    img[grain < 0.06, :3] = dark
    img[..., 3] = 255
    return img


KINDS = {
    "birch": (("birch_spray", "birch_tuft", "birch_bark"),
              lambda: [_birch_spray(7, 7, 46, 15.0), _birch_spray(19, 9, 56, 14.0), _birch_bark(3)]),
    "broadleaf": (("broadleaf_cluster", "broadleaf_edge", "broadleaf_bark", "broadleaf_deadwood"),
                  lambda: [_broad_cluster(31, 1.0, 22.0), _broad_cluster(47, 0.62, 23.0), _broad_bark(9),
                   _deadwood(13)]),
}
