"""Stone and deep stone repainted from CC0 photos, beside the drawn ones.

Sources: Poly Haven `rock_face_03` and `rock_06`, 1k diffuse and GL normal, in data/photo-rock/.
The photos only give shape and grain; every colour comes from the drawn stone's ramp.

From the repository's root: uv run --project tools python -I tools/art_textures/photo_stone.py
"""

import sys
from pathlib import Path

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parent))

import sheets
import stone
from common import (LUMA, band, blur, flatten, flatten_hue, grit, quantise, ramp, rgb, sample,
                    stroke, to_height, walk)
from make import OUT, report, save

SOURCES = Path(__file__).resolve().parents[2] / "data" / "photo-rock"
SIZE = 512

STONE = dict(
    photo="rock_face_03",
    ramp=["3b383d", "767372", "b1ada0"],
    floor=None,
    span=640,  # texels one copy of the photo covers
    patches=4,  # a side
    broad=48,  # relief wider than this many texels is taken out
    albedo=0.055,  # tone spread taken from the photo's colour
    light=0.100,  # and from the painted light
    cavity=0.045,
    joints=(0.062, 0.85),  # share of texels in a joint, and how dark it goes
    warm=0.022,
    stains=["9a7c4c", "76825e"],
    stain_share=0.085,
    veins=0,
)
DEEP = dict(
    photo="rock_06",
    ramp=["34344a", "4a4a62", "676576"],
    floor="34344a",
    span=768,
    patches=3,
    broad=40,
    albedo=0.025,  # this photo's black blotches are paint, not shape: keep them faint
    light=0.120,
    cavity=0.060,
    joints=(0.042, 0.90),
    warm=0.0,
    stains=["56566c"],
    stain_share=0.04,
    veins=6,
)


def load(name, span):
    """The photo's colour, slopes and height at `span` texels; all wrap."""
    def read(kind):
        img = Image.open(SOURCES / f"{name}_{kind}_1k.jpg").convert("RGB")
        return np.asarray(img, np.float32) / 255

    colour, normal = read("diff"), read("nor_gl") * 2 - 1
    # Slopes along right and down, and the height that fits them best (Frankot-Chellappa).
    nz = np.maximum(normal[..., 2], 0.3)
    p, q = -normal[..., 0] / nz, normal[..., 1] / nz
    wy = 2j * np.pi * np.fft.fftfreq(p.shape[0])[:, None]
    wx = 2j * np.pi * np.fft.fftfreq(p.shape[1])[None, :]
    norm = np.abs(wx) ** 2 + np.abs(wy) ** 2
    norm[0, 0] = 1
    spectrum = (np.conj(wx) * np.fft.fft2(p) + np.conj(wy) * np.fft.fft2(q)) / norm
    height = np.fft.ifft2(spectrum).real.astype(np.float32)

    def shrink(a):
        # Pad by the wrap, so the filter does not break the seam.
        pad = 16
        wide = np.pad(a.astype(np.float32), pad, mode="wrap")
        box = (pad, pad, pad + a.shape[1], pad + a.shape[0])
        img = Image.fromarray(wide, "F").resize((span, span), Image.Resampling.LANCZOS, box=box)
        return np.asarray(img, np.float32)

    colour = np.stack([shrink(colour[..., k] * 255) for k in range(3)], -1)
    return colour, shrink(p), shrink(q), shrink(height) * span / p.shape[0]


def quilt(rng, layers, patches):
    """Shifted copies of the photo, one round each cell; the higher rock wins an overlap."""
    colour, p, q, height = layers
    span = height.shape[0]
    relief = height - blur(height, 20)
    relief = relief / relief.std()
    step = SIZE / patches
    # Where the photo has something that would be known again: a long ridge, a deep pit.
    odd = np.sqrt(blur((height - blur(height, 24)) ** 2, 12))
    odd /= odd.mean()
    reach = np.arange(-int(step * 0.6), int(step * 0.6) + 1, 6)
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(np.float32)
    bend_x = x + 14 * band(SIZE, 16, 90, rng)
    bend_y = y + 14 * band(SIZE, 16, 90, rng)
    scores, picks = [], []
    for j in range(patches):
        for i in range(patches):
            cx, cy = (np.array([i, j]) + 0.5 + rng.uniform(-0.25, 0.25, 2)) * step
            dx = (bend_x - cx + SIZE / 2) % SIZE - SIZE / 2
            dy = (bend_y - cy + SIZE / 2) % SIZE - SIZE / 2
            tries = rng.integers(0, span, (24, 2))
            worst = [np.quantile(odd[np.ix_((reach + b) % span, (reach + a) % span)], 0.95)
                     for a, b in tries]
            # One of the calmer few, not always the calmest, which would be one place.
            ox, oy = tries[np.argsort(worst)[rng.integers(3)]]
            col = (np.round((x - cx + SIZE / 2) % SIZE - SIZE / 2).astype(int) + ox) % span
            row = (np.round((y - cy + SIZE / 2) % SIZE - SIZE / 2).astype(int) + oy) % span
            scores.append(1.25 - np.hypot(dx, dy) / step + 0.07 * relief[row, col])
            picks.append((row, col))
    scores = np.stack(scores)
    weight = np.exp((scores - scores.max(0)) * 22)
    weight /= weight.sum(0)
    out = [np.zeros((SIZE, SIZE, 3), np.float32)] + [np.zeros((SIZE, SIZE), np.float32)
                                                      for _ in range(3)]
    for w, (row, col) in zip(weight, picks):
        out[0] += w[..., None] * colour[row, col]
        out[1] += w * p[row, col]
        out[2] += w * q[row, col]
        out[3] += w * (height - blur(height, 40))[row, col]
    return out


def unit(a, limit=2.2):
    """Unit spread about zero, with the far tails pressed in."""
    a = (a - a.mean()) / a.std()
    return limit * np.tanh(a / limit)


def painted_light(p, q):
    """A soft wrapped light from the upper left, mostly from above; flat ground is zero."""
    sun = np.array([-0.35, -0.65, 0.68])  # right, down, out
    sun /= np.linalg.norm(sun)
    p, q = blur(p, 0.8) * 1.3, blur(q, 0.8) * 1.3
    lit = (-p * sun[0] - q * sun[1] + sun[2]) / np.sqrt(p * p + q * q + 1)
    return lit - sun[2]


def paint(a, reach):
    """A Kuwahara brush: each texel takes the mean of its calmest corner; wraps.

    Flat painted planes with hard edges between them, in place of photo noise.
    """
    def box(m):
        for axis in (0, 1):
            m = sum(np.roll(m, -k, axis) for k in range(reach + 1)) / (reach + 1)
        return m

    mean, square = box(a), box(a * a)
    corners = [(0, 0), (reach, 0), (0, reach), (reach, reach)]
    means = np.stack([np.roll(mean, c, (0, 1)) for c in corners])
    spread = np.stack([np.roll(square - mean * mean, c, (0, 1)) for c in corners])
    return np.take_along_axis(means, spread.argmin(0)[None], 0)[0].astype(np.float32)


def joints(rng, p, q, luma, share):
    """The photo's cracks as lines: the bottoms of the relief's folds, joined, scraps dropped."""
    a, b = blur(p, 2.0), blur(q, 2.0)

    def diff(m, axis):
        return (np.roll(m, -1, axis) - np.roll(m, 1, axis)) / 2

    hxx, hyy, hxy = diff(a, 1), diff(b, 0), (diff(a, 0) + diff(b, 1)) / 2
    # How sharply the ground folds, and across which direction.
    fold = (hxx + hyy) / 2 + np.sqrt(((hxx - hyy) / 2) ** 2 + hxy**2)
    turn = 0.5 * np.arctan2(2 * hxy, hxx - hyy)
    strength = unit(fold, 5) + 0.5 * unit(blur(luma, 3) - blur(luma, 0.8), 4)
    strength += 0.6 * np.clip(band(SIZE, 30, 110, rng), -1.5, 1.5)
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(np.float32)
    ux, uy = np.cos(turn), np.sin(turn)
    ridge = ((fold >= sample(fold, x + ux, y + uy)) & (fold >= sample(fold, x - ux, y - uy)))
    low = ridge & (strength > np.quantile(strength[ridge], 1 - min(share * 6, 0.9)))
    strong = strength > np.quantile(strength[ridge], 1 - share * 2)
    lines = long_lines(low, strong, 16)
    # Two texels wide.
    wide = lines | np.roll(lines, 1, 0) | np.roll(lines, 1, 1)
    return blur(wide.astype(np.float32), 0.45)


def long_lines(low, strong, reach):
    """The connected pieces of `low` that hold a strong texel and are `reach` long; wraps."""
    out = np.zeros_like(low)
    seen = np.zeros_like(low)
    for start in zip(*np.nonzero(strong & low)):
        if seen[start]:
            continue
        seen[start] = True
        # Places are kept unwrapped, to measure the piece.
        piece = [(int(start[0]), int(start[1]))]
        for j, i in piece:
            for dj in (-1, 0, 1):
                for di in (-1, 0, 1):
                    at = ((j + dj) % SIZE, (i + di) % SIZE)
                    if low[at] and not seen[at]:
                        seen[at] = True
                        piece.append((j + dj, i + di))
        rows, cols = np.array(piece).T
        if max(np.ptp(rows), np.ptp(cols)) >= reach:
            out[rows % SIZE, cols % SIZE] = True
    return out


def make(seed, style):
    rng = np.random.default_rng(seed)
    colour, p, q, height = quilt(rng, load(style["photo"], style["span"]), style["patches"])

    luma = colour @ LUMA
    # The photo's own tone, without anything broader than a metre or so.
    fine = luma - blur(luma, 18)
    albedo = unit(fine / np.maximum(np.sqrt(blur(fine**2, 40)), 1))
    p = p - blur(p, style["broad"])
    q = q - blur(q, style["broad"])
    light = unit(painted_light(p, q))
    # Whole faces of rock a metre or two across, lit as one.
    faces = unit(painted_light(blur(p, 5), blur(q, 5)))
    hollow = unit(height - blur(height, 5))

    tone = (0.5 + style["albedo"] * albedo + style["light"] * (0.6 * light + 0.65 * faces)
            + style["cavity"] * np.clip(hollow, -0.8, 1.2))
    # Dabs rather than photo noise, then crisper edges between them.
    tone = 0.62 * paint(tone, 3) + 0.38 * blur(tone, 0.7)
    tone += 0.45 * (tone - blur(tone, 1.6))
    colour = ramp(tone, style["ramp"]).astype(np.float32)

    share, depth = style["joints"]
    seam = joints(rng, p, q, luma, share)
    dark = rgb(style["ramp"][0])
    colour = colour * (1 - depth * seam[..., None]) + dark * depth * seam[..., None]
    # A pale lip under each joint, where the next stone's edge takes the light.
    lip = np.clip(np.roll(seam, (2, 1), (0, 1)) - seam, 0, 1) * (1 - seam)
    colour += (rgb(style["ramp"][2]) - colour) * (0.45 * lip)[..., None]
    height = height - 3 * seam * height.std()

    # Warm where the light falls, cool in the hollows.
    lean = np.clip(light * 0.7, -1, 1)[..., None]
    colour *= 1 + style["warm"] * lean * np.array([1.0, 0.1, -1.1], np.float32)

    # Lichen: small ragged patches, never a shape to remember.
    for k, tint in enumerate(style["stains"]):
        field = band(SIZE, 5, 22, rng) + 0.7 * band(SIZE, 2, 6, rng)
        cut = np.quantile(field, 1 - style["stain_share"] / len(style["stains"]))
        mix = np.clip((field - cut) * 2.0, 0, 0.7)[..., None]
        shade = (colour @ LUMA / rgb(tint).dot(LUMA))[..., None]
        colour = colour * (1 - mix) + rgb(tint) * (0.4 + 0.6 * shade) * mix

    for _ in range(style["veins"] ** 2):
        path = walk(rng, int(rng.integers(10, 30)), 0.22)
        stroke(colour, height, rng, path, 0.8, rgb("676576"), 0)

    grit(colour, rng, 0.055, 0.55, -0.62)
    colour = flatten(colour.astype(np.float32), 24, 0.1)
    colour = flatten_hue(colour, 20, 0.15)
    if style["floor"]:
        colour = np.maximum(colour, rgb(style["floor"]))
    colour = quantise(colour, 32)
    if style["floor"]:
        colour = np.maximum(colour, rgb(style["floor"]).astype(np.uint8))
    return colour, to_height(height)


def main():
    rows = [
        ("stone", "drawn stone", stone.make(), False),
        ("photo_stone", "photo stone", make(5, STONE), True),
        ("deep_stone", "drawn deep stone", stone.make(37, stone.DEEP), False),
        ("photo_deep_stone", "photo deep stone", make(11, DEEP), True),
    ]
    cells = []
    for folder, title, (colour, height), new in rows:
        if new:
            save(folder, colour, height)
        report(folder, colour)
        mean = colour.reshape(-1, 3).mean(0).round().astype(int)
        low = colour.reshape(-1, 3).min(0)
        print("  mean #%02x%02x%02x" % tuple(mean), " darkest channels #%02x%02x%02x" % tuple(low))
        cells += sheets.ground_cells(title, colour, 768)
    sheets.grid(cells, 2).save(OUT / "stone-compare.png")


if __name__ == "__main__":
    main()
