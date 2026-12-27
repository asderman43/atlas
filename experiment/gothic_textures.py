"""Draws our own gritty ground textures (Gothic 2 feel) into
assets/textures/terrain-gothic/: 512² over 32 units (16 texels a unit),
written as 1024² blocks of 2x2. No source pictures.

uv run --with numpy --with pillow python experiment/gothic_textures.py
"""
import pathlib
import numpy as np
from PIL import Image

N = 512
OUT = pathlib.Path(__file__).resolve().parents[1] / "assets/textures/terrain-gothic"
rng = np.random.default_rng(7)
Y, X = np.mgrid[0:N, 0:N]


def noise(cells):
    """Tiling value noise, 0..1."""
    g = rng.random((cells, cells))
    fx, fy = X * cells / N, Y * cells / N
    ix, iy = fx.astype(int), fy.astype(int)
    tx, ty = fx - ix, fy - iy
    tx, ty = tx * tx * (3 - 2 * tx), ty * ty * (3 - 2 * ty)
    a, b = g[iy % cells, ix % cells], g[iy % cells, (ix + 1) % cells]
    c, d = g[(iy + 1) % cells, ix % cells], g[(iy + 1) % cells, (ix + 1) % cells]
    return (a * (1 - tx) + b * tx) * (1 - ty) + (c * (1 - tx) + d * tx) * ty


def fbm(cells, octaves=5, gain=0.6):
    s, total, a = 0, 0, 1.0
    for o in range(octaves):
        s = s + a * noise(min(cells << o, N))
        total += a
        a *= gain
    s = s / total
    return (s - s.min()) / (s.max() - s.min())


def col(hexa):
    return np.array([int(hexa[i:i + 2], 16) for i in (0, 2, 4)], float)


def ramp(t, *stops):
    xs = np.linspace(0, 1, len(stops))
    cs = np.array([col(s) for s in stops])
    return np.stack([np.interp(t, xs, cs[:, i]) for i in range(3)], -1)


def over(img, mask, colour):
    return img + (colour - img) * mask[..., None]


def stones(img, h, count, rmin, rmax, tones, lift=0.3):
    """Pebbles: lit from the upper left, a dark shadow under each."""
    for _ in range(count):
        cx, cy = rng.random(2) * N
        r = rng.uniform(rmin, rmax)
        k = int(r * 2) + 3
        yy, xx = np.mgrid[-k:k + 1, -k:k + 1]
        ax, ay = rng.uniform(0.75, 1.3, 2)
        d = np.sqrt((xx / ax) ** 2 + (yy / ay) ** 2) / r + rng.random(xx.shape) * 0.25
        ix, iy = (int(cx) + xx) % N, (int(cy) + yy) % N
        sh = np.sqrt(((xx - r * 0.4) / ax) ** 2 + ((yy - r * 0.45) / ay) ** 2) / r < 1.0
        img[iy[sh], ix[sh]] *= 0.62
        inside = d < 1.0
        shade = 1.0 - 0.35 * (xx + yy) / (r * 1.6) + (rng.random(xx.shape) - 0.5) * 0.25
        tone = col(tones[rng.integers(len(tones))])
        img[iy[inside], ix[inside]] = tone * shade[inside][:, None]
        h[iy[inside], ix[inside]] = 0.55 + lift * (1 - d[inside])


def strokes(img, h, count, length, tones, upright=False, width=1):
    """Blades, straws and twigs: short lines, each with its shadow."""
    xy = rng.random((count, 2)) * N
    ang = rng.random(count) * 2 * np.pi
    if upright:
        ang = -np.pi / 2 + rng.normal(0, 0.7, count)
    ln = rng.uniform(length * 0.5, length * 1.5, count)
    pick = rng.integers(len(tones), size=count)
    for i in range(count):
        t = np.arange(ln[i])
        px = (xy[i, 0] + np.cos(ang[i]) * t).astype(int)
        py = (xy[i, 1] + np.sin(ang[i]) * t).astype(int)
        for w in range(width):
            img[(py + 1) % N, (px + 1 + w) % N] *= 0.7
            img[py % N, (px + w) % N] = col(tones[pick[i]]) * (0.8 + 0.4 * (t / ln[i]))[:, None]
            h[py % N, (px + w) % N] = 0.5 + 0.45 * t / ln[i]


def grit(img, amount):
    return img * (1 + (rng.random((N, N)) - 0.5)[..., None] * amount)


def cracks(cells, width):
    """1 on the borders of a tiling Voronoi, wavering."""
    step = N / cells
    pts = (np.mgrid[0:cells, 0:cells].reshape(2, -1).T + rng.random((cells * cells, 2))) * step
    wx, wy = X + (fbm(16) - 0.5) * step * 0.9, Y + (fbm(16) - 0.5) * step * 0.9
    d1 = np.full((N, N), 1e9)
    d2 = d1.copy()
    for p in pts:
        dx = (wx - p[0] + N / 2) % N - N / 2
        dy = (wy - p[1] + N / 2) % N - N / 2
        d = np.hypot(dx, dy)
        d2 = np.where(d < d1, d1, np.minimum(d2, d))
        d1 = np.minimum(d1, d)
    return np.clip(1 - (d2 - d1) / width, 0, 1)


def save(name, img, h, colours=48):
    img = Image.fromarray(np.clip(img, 0, 255).astype(np.uint8))
    img = img.quantize(colours, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE).convert("RGB")
    d = OUT / name
    d.mkdir(parents=True, exist_ok=True)
    img.resize((N * 2, N * 2), Image.NEAREST).save(d / "colour.png", optimize=True)
    h = Image.fromarray(np.clip(h * 255, 0, 255).astype(np.uint8))
    h.resize((N * 2, N * 2), Image.NEAREST).save(d / "height.png", optimize=True)


def dirt():
    h = fbm(8) * 0.4
    img = ramp(fbm(12, 6, 0.7), "2a2019", "43342a", "55443a", "6b5844")
    img = grit(img, 0.45)
    stones(img, h, 900, 1.2, 3.5, ["7a6e60", "5c4e42", "8a7a66", "4a3e34"])
    stones(img, h, 60, 4, 8, ["6e655a", "7c705e"])
    strokes(img, h, 500, 8, ["6e5a34", "3a2a1a", "7a6840"])
    return img, h


def grass():
    h = fbm(10) * 0.3
    img = ramp(fbm(10, 6, 0.7), "2e2a1a", "3b3a1f", "4c5428", "556030")
    img = over(img, np.clip((fbm(6) - 0.58) * 5, 0, 1), ramp(fbm(20), "3a2e20", "5a4a34"))
    img = grit(img, 0.4)
    stones(img, h, 120, 1.2, 3, ["6a6454", "54503e"])
    strokes(img, h, 7000, 6, ["4c5a26", "62702e", "39451f", "7a7c3a", "8a7c44"], upright=True)
    moss = np.clip((fbm(8) - 0.6) * 6, 0, 1)
    img = over(img, moss * 0.75, ramp(fbm(64, 3), "2c3a18", "566428", "78803a"))
    return img, h


def rock(tones, moss_amount):
    edge = cracks(7, 4.0)
    fine = cracks(18, 2.0) * np.clip((fbm(6) - 0.45) * 4, 0, 1)
    bump = fbm(9, 6, 0.65)
    lit = np.clip((bump - np.roll(bump, (3, 3), (0, 1))) * 3.0, -0.5, 0.5)
    img = ramp(fbm(7, 6, 0.65), *tones) * (1 + lit[..., None])
    img = grit(img, 0.35)
    img = img * (1 - 0.6 * edge[..., None]) * (1 - 0.35 * fine[..., None])
    lip = np.roll(edge, (3, 3), (0, 1)) * (1 - edge)
    img = img * (1 + 0.3 * lip[..., None])
    moss = np.clip((fbm(8) - 0.62) * 6, 0, 1) * moss_amount + edge * np.clip((fbm(10) - 0.5) * 5, 0, 1) * moss_amount
    img = over(img, np.clip(moss, 0, 0.85), ramp(fbm(64, 3), "2e3818", "55602c", "747a40"))
    return img, np.clip(bump * 0.7 + 0.2 - 0.5 * edge, 0, 1)


def sand():
    h = fbm(6) * 0.5 + 0.1
    img = ramp(fbm(8, 6, 0.65), "6e5c40", "87724e", "9c865c", "ab966a")
    ripple = np.sin((Y + fbm(4) * 90) * 2 * np.pi * 22 / N)
    img = img * (1 + 0.08 * ripple[..., None])
    img = grit(img, 0.3)
    stones(img, h, 260, 1.0, 2.5, ["756a56", "b4a684", "58503e"])
    return img, h


def snow():
    h = fbm(6, 5)
    img = ramp(h, "8a93a4", "a8b0bc", "c2c6c8", "d4d4cc")
    img = grit(img, 0.12)
    stones(img, h, 90, 1.0, 2.2, ["6c6a64", "8a867c"], 0.2)
    return img, h


def gravel():
    h = fbm(8) * 0.3
    img = grit(ramp(fbm(12, 6, 0.7), "2a2620", "3e382e", "504a3e"), 0.4)
    stones(img, h, 3200, 2.0, 5.5, ["6e685c", "827a6a", "5a544a", "746250", "8e887a"])
    stones(img, h, 120, 6, 10, ["767064", "625a4e"])
    return img, h


def moss():
    lumps = fbm(16, 4, 0.7)
    lit = np.clip((lumps - np.roll(lumps, (3, 3), (0, 1))) * 2.5, -0.5, 0.5)
    img = ramp(fbm(20, 5, 0.75), "1e2810", "364418", "4e5c24", "6c7630") * (1 + lit[..., None])
    img = grit(img, 0.45)
    h = lumps * 0.7
    strokes(img, h, 1600, 4, ["7a8438", "56662a", "6e5a2c"], upright=True)
    return img, h


save("dirt", *dirt())
save("grass", *grass(), colours=64)
save("stone", *rock(["46443e", "5e5a50", "77736a", "8c877a"], 0.8))
save("deep_stone", *rock(["282a2c", "383a3e", "4a4a4c", "5a5852"], 0.3))
save("sand", *sand())
save("snow", *snow())
save("gravel", *gravel())
save("moss", *moss())
(OUT / "materials.yaml").write_text("".join(f"{n}: {n}, 32\n" for n in ["grass", "dirt", "sand", "stone", "deep_stone", "snow", "gravel", "moss"]), newline="\n")
