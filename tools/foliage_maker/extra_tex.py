"""128 px opaque pictures for snag, cactus and giant mushroom. Row 0 is the top. No painted sun."""

import numpy as np

SIZE = 128
# Layer numbers carry on after the conifer's 0 to 2.
SNAG_WOOD, SNAG_END, CACTUS_SKIN, CACTUS_BLOOM, STEM, GILL, CAP_RED, CAP_OCHRE, CAP_MAGENTA = range(3, 12)
CACTUS_BLUE, CACTUS_OLIVE, BLOOM_YELLOW, BLOOM_WHITE = range(12, 16)


def rgb(h):
    return np.array([int(h[i:i + 2], 16) for i in (0, 2, 4)], np.float32)


def _paint(ramp, tone, steps=8):
    """`tone` 0..1 through dark, mid, light, in a few hard steps."""
    tone = np.round(np.clip(tone, 0, 1) * (steps - 1)) / (steps - 1)
    stops = np.array([rgb(c) for c in ramp])
    out = np.zeros((SIZE, SIZE, 4), np.uint8)
    for c in range(3):
        out[..., c] = np.round(np.interp(tone, np.linspace(0, 1, len(ramp)), stops[:, c]))
    out[..., 3] = 255
    return out


def _noise(rng, w, h):
    """Wrapping value noise with w by h cells."""
    g = rng.random((h, w))
    y, x = np.arange(SIZE) * h / SIZE, np.arange(SIZE) * w / SIZE
    y0, x0 = y.astype(int), x.astype(int)
    fy, fx = (y - y0)[:, None], (x - x0)[None, :]
    fy, fx = fy * fy * (3 - 2 * fy), fx * fx * (3 - 2 * fx)
    y1, x1 = (y0 + 1) % h, (x0 + 1) % w
    top = g[y0][:, x0] * (1 - fx) + g[y0][:, x1] * fx
    low = g[y1][:, x0] * (1 - fx) + g[y1][:, x1] * fx
    return top * (1 - fy) + low * fy


def _cracks(rng, img, count, colour, shortest, longest):
    yy = np.arange(SIZE)
    for _ in range(count):
        x, y0, n = rng.random() * SIZE, rng.integers(SIZE), rng.integers(shortest, longest)
        for i in range(n):
            x += rng.uniform(-0.5, 0.5)
            wide = 2 if n * 0.2 < i < n * 0.8 else 1
            for d in range(wide):
                img[yy[(y0 + i) % SIZE], int(x + d) % SIZE, :3] = rgb(colour)


def snag_wood():
    rng = np.random.default_rng(41)
    tone = 0.52 + (_noise(rng, 24, 3) - 0.5) * 0.55 + (_noise(rng, 48, 14) - 0.5) * 0.4
    img = _paint(("4c4644", "8c847c", "c4bcac"), tone)
    _cracks(rng, img, 15, "4c4644", 25, 90)
    _cracks(rng, img, 5, "332c2a", 20, 60)
    return img


def snag_end():
    """Splintered end grain and the inside of hollows: warm, dark, streaked."""
    rng = np.random.default_rng(42)
    tone = 0.45 + (_noise(rng, 40, 4) - 0.5) * 1.3
    return _paint(("34261e", "6a5444", "b09c80"), tone)


def cactus_skin(ramp=("285030", "4f8a40", "90bc60"), spine="cac8a8", pad="8a7048"):
    """One rib a repeat: furrow at u = 0, crest at u = 0.5, pale spine clusters on the crest."""
    rng = np.random.default_rng(43)
    xx = (np.arange(SIZE) + 0.5)[None, :] / SIZE
    crest = 1 - np.abs(xx * 2 - 1)
    tone = 0.08 + 0.72 * crest ** 0.8 + (_noise(rng, 24, 24) - 0.5) * 0.28
    img = _paint(ramp, tone)
    for y in range(10, SIZE, 32):
        for dx, dy in ((0, 0), (-7, -4), (7, -4), (-6, 5), (6, 5), (0, -8)):
            x = 64 + dx
            img[y + dy - 1:y + dy + 2, x - 2:x + 2, :3] = rgb(spine)
        img[y - 2:y + 3, 61:67, :3] = rgb(pad)
    return img


def cactus_bloom(ramp=("8c2064", "ca408c", "ca80b4"), eye="cab030"):
    yy, xx = np.mgrid[0:SIZE, 0:SIZE] + 0.5
    r = np.hypot(xx - 64, yy - 64) / 64
    streak = np.sin(np.arctan2(yy - 64, xx - 64) * 25) * 0.12
    img = _paint(ramp, r * 0.9 + streak)
    img[r < 0.3, :3] = rgb(eye)
    return img


def stem():
    rng = np.random.default_rng(44)
    tone = 0.62 + (_noise(rng, 40, 4) - 0.5) * 0.8 + (_noise(rng, 16, 16) - 0.5) * 0.35
    img = _paint(("806c50", "c8b890", "cac0a4"), tone)
    _cracks(rng, img, 10, "9c8a68", 14, 40)
    return img


def gill():
    rng = np.random.default_rng(45)
    xx = np.arange(SIZE)[None, :] + _noise(rng, 8, 8) * 3
    blades = np.abs(((xx / 8) % 1) * 2 - 1)
    tone = 0.1 + blades * 0.75 + (_noise(rng, 32, 8) - 0.5) * 0.2
    return _paint(("6c5640", "c8b890", "cac0a4"), tone, 6)


def cap(colours, seed):
    """Seen from above, centre in the middle: radial grain, freckles, a darker crown."""
    rng = np.random.default_rng(seed)
    yy, xx = np.mgrid[0:SIZE, 0:SIZE] + 0.5
    r = np.hypot(xx - 64, yy - 64) / 64
    a = (np.arctan2(yy - 64, xx - 64) / (2 * np.pi)) % 1
    grain = _noise(rng, 96, 3)[(r * 60).astype(int) % SIZE, (a * SIZE).astype(int) % SIZE]
    tone = 0.34 + 0.34 * np.clip(r * 1.1, 0, 1) + (grain - 0.5) * 0.55 + (_noise(rng, 24, 24) - 0.5) * 0.35
    img = _paint(colours, tone)
    speck = _noise(rng, 48, 48)
    img[speck > 0.78, :3] = rgb(colours[2])
    img[speck < 0.17, :3] = rgb(colours[0])
    return img


def pictures():
    """{layer: (name, picture)}"""
    return {
        SNAG_WOOD: ("snag_wood", snag_wood()), SNAG_END: ("snag_end", snag_end()),
        CACTUS_SKIN: ("cactus_skin", cactus_skin()), CACTUS_BLOOM: ("cactus_bloom", cactus_bloom()),
        CACTUS_BLUE: ("cactus_skin_blue", cactus_skin(("24485a", "4a8478", "8cbca4"), "c8ccc0", "7c4c3c")),
        CACTUS_OLIVE: ("cactus_skin_olive", cactus_skin(("4a5420", "80902c", "bcc054"), "ece0a0", "a06828")),
        BLOOM_YELLOW: ("cactus_bloom_yellow", cactus_bloom(("c85c10", "ecac1c", "f4dc50"), "c43c24")),
        BLOOM_WHITE: ("cactus_bloom_white", cactus_bloom(("b8a0b0", "ece0d4", "f8f4ec"), "ecb828")),
        STEM: ("mushroom_stem", stem()), GILL: ("mushroom_gill", gill()),
        CAP_RED: ("mushroom_cap_red", cap(("7c1810", "bc3020", "ca6028"), 46)),
        CAP_OCHRE: ("mushroom_cap_ochre", cap(("6c4c10", "c09420", "cab44c"), 47)),
        CAP_MAGENTA: ("mushroom_cap_magenta", cap(("681048", "b82878", "ca5c94"), 48)),
    }
