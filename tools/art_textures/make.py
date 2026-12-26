"""Draws every test texture and the preview sheets.

From the repository's root: uv run --project tools python tools/art_textures/make.py
"""

from pathlib import Path

import numpy as np
from PIL import Image

import bark
import clumps
import dirt
import grass
import gravel
import moss
import sand
import sheets
import snow
import sprays
import stone

OUT = Path(__file__).resolve().parents[2] / "data" / "textures-test"

GROUNDS = {
    "grass": grass.make,
    "dirt": dirt.make,
    "sand": sand.make,
    "stone": stone.make,
    "deep_stone": lambda: stone.make(37, stone.DEEP),
    "snow": snow.make,
    "gravel": gravel.make,
    "moss": moss.make,
}
# name, maker, share of the card that should be covered
LEAVES = [
    ("leaf_conifer_bough", sprays.conifer_bough, (55, 65)),
    ("leaf_conifer_tuft", sprays.conifer_tuft, (35, 60)),
    ("leaf_birch", clumps.birch, (40, 50)),
    ("leaf", clumps.broadleaf, (55, 70)),
    ("leaf_broadleaf_edge", clumps.broadleaf_edge, (35, 55)),
    ("leaf_bush_round", clumps.bush_round, (60, 75)),
    ("leaf_bush_spiky", clumps.bush_spiky, (60, 75)),
    ("leaf_bush_berries", clumps.bush_berries, (60, 75)),
    ("leaf_jungle_rosette", sprays.jungle_rosette, (50, 65)),
    ("leaf_jungle_vine", sprays.jungle_vine, (25, 45)),
    ("leaf_acacia", sprays.acacia, (40, 55)),
]


def save(name, colour, height):
    folder = OUT / name
    folder.mkdir(parents=True, exist_ok=True)
    Image.fromarray(colour).save(folder / "colour.png")
    Image.fromarray(height).save(folder / "height.png")


def report(name, colour):
    """Colours, the ceiling, evenness and the step over the wrap."""
    size = colour.shape[0]
    luma = colour.astype(np.float32) @ np.array([0.3, 0.59, 0.11], np.float32)
    squares = luma.reshape(8, size // 8, 8, size // 8).mean((1, 3)) / luma.mean() - 1
    used = len(np.unique(colour.reshape(-1, 3), axis=0))
    seam = [np.abs(np.roll(luma, 1, a) - luma).mean(1 - a)[0] / np.abs(np.diff(luma, axis=a)).mean()
            for a in (0, 1)]
    over = "" if (colour.max((0, 1)) <= (0xCA, 0xD1, 0xDF)).all() else " OVER THE CEILING"
    print(f"{name}: {used} colours, eighths within {np.abs(squares).max():.1%}, "
          f"seam {seam[0]:.2f} {seam[1]:.2f}{over}")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    ground = {}
    for name, maker in GROUNDS.items():
        colour, height = maker()
        save(name, colour, height)
        report(name, colour)
        ground[name] = colour

    cards = {}
    for name, maker, (low, high) in LEAVES:
        card = maker()
        folder = OUT / name
        folder.mkdir(exist_ok=True)
        card.save(folder / "colour.png")
        card.resize((512, 512), Image.Resampling.NEAREST).save(folder / "colour_4x.png")
        a = np.asarray(card)
        used = len(np.unique(a[a[..., 3] == 255][:, :3], axis=0))
        cover = 100 * (a[..., 3] == 255).mean()
        note = "" if low <= cover <= high else f" OUTSIDE {low} to {high}"
        print(f"{name}: {used} colours, covered {cover:.0f}%{note}")
        cards[name] = card

    barks = {}
    for name, maker in bark.ALL.items():
        colour, height = maker()
        save(name, colour, height)
        report(name, colour)
        barks[name] = colour

    cells = [c for name, colour in ground.items() for c in sheets.ground_cells(name, colour, 512)]
    sheets.grid(cells, 4).save(OUT / "all-ground.png")
    cells = [sheets.leaf_cell(name, card) for name, card in cards.items()]
    cells += [sheets.bark_cell(name, colour) for name, colour in barks.items()]
    sheets.grid(cells, 4).save(OUT / "all-leaves-bark.png")

    rows = [sheets.ground_row(name, ground[name]) for name in ("dirt", "stone")]
    rows += [sheets.leaf_row(cards["leaf"], sheets.SKY, "on sky"),
             sheets.leaf_row(cards["leaf"], sheets.DARK, "on dark")]
    sheet = Image.new("RGB", (rows[0].width, sum(r.height + 8 for r in rows) - 8), sheets.WHITE)
    top = 0
    for image in rows:
        sheet.paste(image, (0, top))
        top += image.height + 8
    sheet.save(OUT / "preview.png")


if __name__ == "__main__":
    main()
