"""The preview sheets."""

import numpy as np
from PIL import Image, ImageDraw

SKY, DARK = (0x9E, 0xC4, 0xF0), (0x14, 0x1C, 0x16)
WHITE = (255, 255, 255)


def label(img, text):
    d = ImageDraw.Draw(img)
    d.rectangle((0, 0, 8 + 6 * len(text), 16), fill=(0, 0, 0))
    d.text((4, 2), text, fill=WHITE)
    return img


def grid(cells, columns, gap=8):
    """Equal cells laid out in rows."""
    w, h = cells[0].size
    rows = -(-len(cells) // columns)
    out = Image.new("RGB", (columns * w + gap * (columns - 1), rows * h + gap * (rows - 1)), WHITE)
    for i, cell in enumerate(cells):
        out.paste(cell, ((i % columns) * (w + gap), (i // columns) * (h + gap)))
    return out


def tiled(colour, times):
    return Image.fromarray(np.tile(colour, (times, times, 1)))


def crop_across(colour):
    """6 m round a corner of the tile, where a seam would show."""
    return tiled(colour, 3).crop((416, 416, 608, 608))


def ground_cells(name, colour, size):
    over = tiled(colour, 3).resize((size, size), Image.Resampling.BOX)
    near = crop_across(colour).resize((size, size), Image.Resampling.NEAREST)
    return [label(over, f"{name} 3x3, 48 m"), label(near, f"{name} 6 m")]


def ground_row(name, colour, size=768):
    """The sheet of the first three: overview, hard texels, smoothed."""
    smooth = crop_across(colour).resize((size, size), Image.Resampling.BILINEAR)
    cells = ground_cells(name, colour, size) + [label(smooth, f"{name} 6 m, smoothed")]
    return grid(cells, 3)


def cut_out(card, back, size, mode=Image.Resampling.NEAREST, times=1):
    """The card on a background, filtered first and then cut at half alpha."""
    picture = Image.fromarray(np.tile(np.asarray(card), (times, times, 1)), "RGBA")
    big = [band.resize((size, size), mode) for band in picture.split()]
    mask = big[3].point(lambda a: 255 if a >= 128 else 0)
    out = Image.new("RGB", (size, size), back)
    out.paste(Image.merge("RGB", big[:3]), (0, 0), mask)
    return out


def leaf_cell(name, card):
    """Near on sky; on the dark side, three far sizes."""
    cell = Image.new("RGB", (576, 384), DARK)
    cell.paste(cut_out(card, SKY, 384), (0, 0))
    top = 40
    for size in (96, 48, 24):
        cell.paste(cut_out(card, DARK, size, Image.Resampling.BOX), (480 - size // 2, top))
        top += size + 40
    return label(cell, name)


def bark_cell(name, colour):
    cell = Image.new("RGB", (576, 384), WHITE)
    cell.paste(tiled(colour, 1).resize((384, 384), Image.Resampling.NEAREST), (0, 0))
    cell.paste(tiled(colour, 3).resize((192, 192), Image.Resampling.BOX), (384, 0))
    cell.paste(tiled(colour, 1).resize((64, 64), Image.Resampling.BOX), (448, 256))
    return label(cell, name)


def leaf_row(card, back, name, size=768):
    far = cut_out(card, back, 192, Image.Resampling.BOX, 3)
    small = Image.new("RGB", (size, size), back)
    small.paste(far, (288, 288))
    return grid([
        label(cut_out(card, back, size, times=3), f"leaf {name}, hard texels"),
        label(cut_out(card, back, size, Image.Resampling.BILINEAR, 3), f"leaf {name}, smoothed"),
        label(small, f"leaf {name}, far"),
    ], 3)
