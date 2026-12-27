"""Our own conifer pictures, drawn by script: two needle clumps and the bark.

128 px, hard 1-bit alpha, the guide's conifer colours, no painted sun.
Arrays are (128, 128, 4) uint8 with row 0 at the top; a clump's base is at the bottom.
"""

import numpy as np

SIZE = 128
BOUGH, TUFT, BARK = 0, 1, 2
NAMES = ("conifer_bough", "conifer_tuft", "conifer_bark")

DARK, MID, LIGHT = (0x12, 0x38, 0x28), (0x1F, 0x60, 0x40), (0x4C, 0x9A, 0x58)
WOOD = ((0x3A, 0x20, 0x18), (0x6A, 0x3C, 0x28), (0x96, 0x60, 0x3C))


def _mix(a, b, t):
    return tuple(int(round(x + (y - x) * t)) for x, y in zip(a, b))


# A few steps between the three guide colours, well under the 64 a leaf may use.
RAMP = [_mix(DARK, MID, t) for t in (0, 0.35, 0.7)] + [_mix(MID, LIGHT, t) for t in (0, 0.3, 0.6, 1.0)]


def _line(img, a, b, width, colour):
    """A hard-edged stroke from a to b, thinning toward b."""
    (ax, ay), (bx, by) = a, b
    pad = width + 1
    x0, x1 = int(max(min(ax, bx) - pad, 0)), int(min(max(ax, bx) + pad, SIZE))
    y0, y1 = int(max(min(ay, by) - pad, 0)), int(min(max(ay, by) + pad, SIZE))
    if x0 >= x1 or y0 >= y1:
        return
    yy, xx = np.mgrid[y0:y1, x0:x1] + 0.5
    dx, dy = bx - ax, by - ay
    t = np.clip(((xx - ax) * dx + (yy - ay) * dy) / max(dx * dx + dy * dy, 1e-6), 0, 1)
    d = np.hypot(xx - ax - t * dx, yy - ay - t * dy)
    mask = d <= width * 0.5 * (1 - 0.45 * t)
    part = img[y0:y1, x0:x1]
    part[mask, :3] = colour
    part[mask, 3] = 255


def _twig_needles(img, rng, a, angle, length, needle, level):
    """Needles in two combs along one twig; `level` 0 is the dark back layer."""
    n = max(int(length / 3.0), 2)
    for i in range(n + 1):
        s = i / n
        p = (a[0] + np.cos(angle) * length * s, a[1] + np.sin(angle) * length * s)
        for side in (-1, 1):
            d = angle + side * rng.uniform(0.55, 1.15)
            size = needle * rng.uniform(0.75, 1.25) * (1 - 0.3 * s)
            q = (p[0] + np.cos(d) * size, p[1] + np.sin(d) * size)
            if level == 0:
                colour, width = RAMP[rng.integers(0, 2)], 5.0
            elif level == 1:
                colour, width = RAMP[int(rng.integers(1, 3) + 2 * s)], 3.2
            else:  # dark at the twig's root, light at its ragged tip
                colour, width = RAMP[min(int(1.0 + 5.2 * s + rng.random() * 1.6), 6)], 2.4
            if level < 2 or s > 0.3 or rng.random() < 0.35:
                _line(img, p, q, width, colour)


def _clean(img):
    """No lone texels or one-texel hairs."""
    for _ in range(2):
        a = np.pad(img[..., 3] > 0, 1)
        n = a[:-2, 1:-1].astype(int) + a[2:, 1:-1] + a[1:-1, :-2] + a[1:-1, 2:]
        img[(img[..., 3] > 0) & (n < 2)] = 0
    img[:2] = img[-2:] = 0
    img[:, :2] = img[:, -2:] = 0
    return img


def _bleed(img, rounds=10):
    """Colour into the clear texels, so no dark rim shows in mips."""
    rgb, solid = img[..., :3].astype(np.float32), img[..., 3] > 0
    for _ in range(rounds):
        total, count = np.zeros_like(rgb), np.zeros(solid.shape)
        for axis, step in ((0, 1), (0, -1), (1, 1), (1, -1)):
            s = np.roll(solid, step, axis)
            total += np.roll(rgb, step, axis) * s[..., None]
            count += s
        grow = ~solid & (count > 0)
        rgb[grow] = total[grow] / count[grow][:, None]
        solid |= grow
    out = img.copy()
    out[..., :3] = np.round(rgb).astype(np.uint8)
    out[~solid, :3] = MID
    return out


def _twigs_bough(rng):
    """(start, angle, length) of a drooping bough seen from above."""
    twigs = [((64, 124), -1.571, 100)]
    for i in range(9):
        f = i / 9
        side = 1 if i % 2 else -1
        angle = -1.571 + side * rng.uniform(0.85, 1.15)
        reach = 50 * (1 - f) ** 0.6 + 9
        twigs.append(((64, 108 - 88 * f + rng.uniform(-4, 4)), angle, reach * rng.uniform(0.8, 1.1)))
    return twigs


def _twigs_tuft(rng):
    """A round clump: short twigs all about one middle."""
    twigs = []
    for i in range(11):
        angle = i * 2 * np.pi / 11 + rng.uniform(-0.2, 0.2)
        twigs.append(((64, 66), angle, rng.uniform(30, 49)))
    return twigs


def _clump(seed, twigs_of, needle):
    rng = np.random.default_rng(seed)
    img = np.zeros((SIZE, SIZE, 4), np.uint8)
    twigs = twigs_of(rng)
    for level in (0, 1, 2):
        for a, angle, length in twigs:
            _twig_needles(img, rng, a, angle, length * (0.8 if level == 0 else 1.0), needle, level)
    for a, angle, length in twigs[:1] if twigs_of is _twigs_bough else []:
        end = (a[0] + np.cos(angle) * length * 0.6, a[1] + np.sin(angle) * length * 0.6)
        _line(img, a, end, 3.0, WOOD[1])
    return _bleed(_clean(img))


def _bark(seed):
    """Vertical scaly plates; wraps both ways."""
    rng = np.random.default_rng(seed)
    yy, xx = np.mgrid[0:SIZE, 0:SIZE] + 0.5
    # Voronoi cells, stretched tall, wrapped.
    pts = rng.random((46, 2)) * SIZE
    wobble = np.sin(yy * 2 * np.pi / SIZE * 7 + xx * 2 * np.pi / SIZE * 3) * 2.0
    d = []
    for px, py in pts:
        dx = (xx + wobble - px + SIZE / 2) % SIZE - SIZE / 2
        dy = (yy - py + SIZE / 2) % SIZE - SIZE / 2
        d.append(np.hypot(dx * 1.9, dy * 0.75))
    d = np.array(d)
    order = np.sort(d, axis=0)
    cell = np.argmin(d, axis=0)
    tone = rng.random(len(pts))[cell]
    img = np.zeros((SIZE, SIZE, 4), np.uint8)
    img[..., :3] = WOOD[1]
    img[tone > 0.72, :3] = _mix(WOOD[1], WOOD[2], 0.6)
    img[tone < 0.3, :3] = _mix(WOOD[0], WOOD[1], 0.55)
    grain = np.repeat(np.repeat(rng.random((32, 64)), 4, 0), 2, 1)
    img[(grain > 0.86) & (tone >= 0.3), :3] = WOOD[2]
    img[grain < 0.1, :3] = _mix(WOOD[0], WOOD[1], 0.4)
    img[order[1] - order[0] < 4.5, :3] = WOOD[0]
    img[..., 3] = 255
    return img


def pictures():
    return [_clump(11, _twigs_bough, 14.0), _clump(23, _twigs_tuft, 14.0), _bark(5)]


def trim(img, stations):
    """For each station along the picture (0 base, 1 tip), the span of u to mesh.

    Conservative: each station covers the opaque texels of the bands on both its sides.
    """
    solid = img[::-1, :, 3] > 0  # row 0 is now the base
    rows = np.flatnonzero(solid.any(axis=1))
    lo, hi = rows[0] / SIZE, (rows[-1] + 1) / SIZE
    vs = [lo + (hi - lo) * s for s in stations]
    spans = []
    for i, v in enumerate(vs):
        a = int(vs[max(i - 1, 0)] * SIZE)
        b = int(np.ceil(vs[min(i + 1, len(vs) - 1)] * SIZE))
        mid_a, mid_b = (a + int(v * SIZE)) // 2, (b + int(v * SIZE) + 1) // 2
        cols = np.flatnonzero(solid[mid_a:max(mid_b, mid_a + 1)].any(axis=0))
        wide = np.flatnonzero(solid[a:max(b, a + 1)].any(axis=0))
        u0 = (cols[0] + wide[0]) / 2 / SIZE
        u1 = (cols[-1] + wide[-1] + 2) / 2 / SIZE
        spans.append((v, u0, u1))
    return spans
