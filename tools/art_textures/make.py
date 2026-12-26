"""Draws the three test textures and their preview sheets.

From the repository's root: uv run --project tools python tools/art_textures/make.py
"""

from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw

import dirt
import leaf
import stone

OUT = Path(__file__).resolve().parents[2] / "data" / "textures-test"
CELL = 768
SKY, DARK = (0x9E, 0xC4, 0xF0), (0x14, 0x1C, 0x16)


def label(img, text):
    d = ImageDraw.Draw(img)
    d.rectangle((0, 0, 8 + 6 * len(text), 16), fill=(0, 0, 0))
    d.text((4, 2), text, fill=(255, 255, 255))
    return img


def row(cells):
    out = Image.new("RGB", (CELL * len(cells) + 8 * (len(cells) - 1), CELL), (255, 255, 255))
    for i, cell in enumerate(cells):
        out.paste(cell, (i * (CELL + 8), 0))
    return out


def ground_row(name, colour):
    tiled = Image.fromarray(np.tile(colour, (3, 3, 1)))
    # The crop crosses a corner of the tile, where a seam would show.
    crop = tiled.crop((416, 416, 608, 608))
    return row([
        label(tiled.resize((CELL, CELL), Image.Resampling.BOX), f"{name} 3x3, 48 m"),
        label(crop.resize((CELL, CELL), Image.Resampling.NEAREST), f"{name} 6 m, hard texels"),
        label(crop.resize((CELL, CELL), Image.Resampling.BILINEAR), f"{name} 6 m, smoothed"),
    ])


def cut_out(card, back, mode):
    """The card 3x3 on a background, filtered first and then cut at half alpha."""
    tiled = Image.fromarray(np.tile(np.asarray(card), (3, 3, 1)), "RGBA")
    big = [band.resize((CELL, CELL), mode) for band in tiled.split()]
    mask = big[3].point(lambda a: 255 if a >= 128 else 0)
    out = Image.new("RGB", (CELL, CELL), back)
    out.paste(Image.merge("RGB", big[:3]), (0, 0), mask)
    return out


def leaf_row(card, back, name):
    far = cut_out(card, back, Image.Resampling.NEAREST).resize((192, 192), Image.Resampling.BOX)
    small = Image.new("RGB", (CELL, CELL), back)
    small.paste(far, (288, 288))
    return row([
        label(cut_out(card, back, Image.Resampling.NEAREST), f"leaf {name}, hard texels"),
        label(cut_out(card, back, Image.Resampling.BILINEAR), f"leaf {name}, smoothed"),
        label(small, f"leaf {name}, far"),
    ])


def save_ground(name, module):
    colour, height = module.make()
    folder = OUT / name
    folder.mkdir(parents=True, exist_ok=True)
    Image.fromarray(colour).save(folder / "colour.png")
    Image.fromarray(height).save(folder / "height.png")
    luma = colour.astype(np.float32) @ np.array([0.3, 0.59, 0.11], np.float32)
    squares = luma.reshape(8, 64, 8, 64).mean((1, 3)) / luma.mean() - 1
    used = len(np.unique(colour.reshape(-1, 3), axis=0))
    # The step over the wrap against the usual step between neighbours.
    seam = [np.abs(np.roll(luma, 1, a) - luma).mean((1 - a,))[0] / np.abs(np.diff(luma, axis=a)).mean()
            for a in (0, 1)]
    print(f"{name}: {used} colours, 64 px squares within {np.abs(squares).max():.1%}, "
          f"seam step {seam[0]:.2f} down, {seam[1]:.2f} across (1 is usual)")
    return colour


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    rows = {}
    for name, module in (("dirt", dirt), ("stone", stone)):
        rows[name] = ground_row(name, save_ground(name, module))

    card = leaf.make()
    folder = OUT / "leaf"
    folder.mkdir(exist_ok=True)
    card.save(folder / "colour.png")
    card.resize((512, 512), Image.Resampling.NEAREST).save(folder / "colour_4x.png")
    a = np.asarray(card)
    used = len(np.unique(a[a[..., 3] == 255][:, :3], axis=0))
    print(f"leaf: {used} colours, covered {(a[..., 3] == 255).mean():.0%}, alpha {np.unique(a[..., 3])}")
    sky, dark = leaf_row(card, SKY, "on sky"), leaf_row(card, DARK, "on dark")
    rows["leaf"] = Image.new("RGB", (sky.width, CELL * 2 + 8), (255, 255, 255))
    rows["leaf"].paste(sky, (0, 0))
    rows["leaf"].paste(dark, (0, CELL + 8))

    sheet = Image.new("RGB", (sky.width, sum(r.height for r in rows.values()) + 16), (255, 255, 255))
    top = 0
    for name, image in rows.items():
        image.save(OUT / f"preview_{name}.png")
        sheet.paste(image, (0, top))
        top += image.height + 8
    sheet.save(OUT / "preview.png")


if __name__ == "__main__":
    main()
