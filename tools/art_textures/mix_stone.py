"""Stone and deep stone mixed: the photo's large relief under the drawn surface and cracks.

Neither source is changed, and neither's files are written. The relief is shaded mostly by its
height and steepness, so that the picture also suits floors and ceilings.

From the repository's root: uv run --project tools python -I tools/art_textures/mix_stone.py
"""

import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))

import photo_stone
import sheets
import stone
from common import LUMA, blur, flatten, flatten_hue, quantise, ramp, rgb, to_height
from make import OUT, report, save
from photo_stone import unit

STONE = dict(
    drawn=(23, stone.STONE),
    photo=(5, photo_stone.STONE),
    mid="767372",
    floor=None,
    detail=1.05,  # the drawn surface's strength
    calm=0.3,  # how much weaker it is on whole faces than on broken rock
    crisp=0.45,  # edges between the planes
    split=4,  # texels: the drawn surface keeps what is finer than this
    hollow=0.080,  # tone spread: hollows dark, raised rock light
    crevice=0.14,  # the dark under an edge
    arris=0.08,  # and the pale edge over it
    light=0.022,  # the faint one-way part, on edges
    faces=0.030,  # and on whole faces
)
DEEP = dict(
    drawn=(37, stone.DEEP),
    photo=(11, photo_stone.DEEP),
    mid="4a4a62",
    floor="34344a",
    detail=1.0,
    calm=0.3,  # how much weaker it is on whole faces than on broken rock
    crisp=0.45,
    split=4.5,
    hollow=0.100,
    crevice=0.18,
    arris=0.10,
    light=0.030,
    faces=0.040,
)


def relief(seed, style):
    """The photo's quilted shape, as `photo_stone.make` lays it with the same seed."""
    rng = np.random.default_rng(seed)
    layers = photo_stone.load(style["photo"], style["span"])
    _, p, q, height = photo_stone.quilt(rng, layers, style["patches"])
    p = p - blur(p, style["broad"])
    q = q - blur(q, style["broad"])
    return p, q, height - blur(height, 28)


def shade(p, q, height, style):
    """Tone about zero for the large relief: raised faces, and dark feet under them."""
    # Raised rock against what lies round it.
    hollow = np.clip(unit(blur(height, 3) - blur(height, 20)), -1.6, 1.4)
    # The sharp folds only: an edge of rock with the dark under it, whichever way it faces.
    fold = unit(blur(height, 0.8) - blur(height, 5), 4)
    crevice = np.clip(-fold - 0.9, 0, 1.6)
    arris = np.clip(fold - 1.1, 0, 1.2)
    light = unit(photo_stone.painted_light(blur(p, 2.5), blur(q, 2.5)))
    # Whole faces a metre or two across, which carry the shape from far off.
    faces = unit(photo_stone.painted_light(blur(p, 5), blur(q, 5)))
    shape = (style["faces"] * faces + style["hollow"] * hollow - style["crevice"] * crevice + style["arris"] * arris
             + style["light"] * light)
    # Planes with edges, as a brush would lay them, not the photo's smooth slopes.
    tone = 0.75 * photo_stone.paint(shape, 3) + 0.25 * blur(shape, 0.6)
    return tone + style["crisp"] * (tone - blur(tone, 1.6))


def make(style):
    drawn, drawn_height = stone.make(*style["drawn"])
    p, q, height = relief(style["photo"][0], style["photo"][1])

    shape = shade(p, q, height, style)

    ramps = style["drawn"][1]["ramp"]
    colour = ramp(0.5 + shape, ramps).astype(np.float32)

    drawn = drawn.astype(np.float32)
    fine = drawn - np.stack([blur(drawn[..., k], style["split"]) for k in range(3)], -1)
    # The drawn surface is busiest where the rock is broken and calmer on whole faces.
    broken = blur(np.abs(unit(blur(height, 1) - blur(height, 6))), 9)
    busy = np.clip(1 + style["calm"] * unit(broken), 0.45, 1.25)[..., None]
    colour += style["detail"] * busy * fine
    colour += rgb(style["mid"]) - colour.reshape(-1, 3).mean(0)

    colour = flatten(colour.astype(np.float32), 24, 0.1)
    colour = flatten_hue(colour, 20, 0.15)
    floor = rgb(style["floor"]) if style["floor"] else None
    if floor is not None:
        colour = np.maximum(colour, floor)
    colour = quantise(colour, 32)
    if floor is not None:
        colour = np.maximum(colour, floor.astype(np.uint8))

    h = drawn_height.astype(np.float32)
    height = 0.65 * to_height(height).astype(np.float32) + 0.35 * (h - blur(h, style["split"]) + 128)
    return colour, to_height(height)


def main():
    rows = []
    for kind, style, title in (("stone", STONE, "stone"), ("deep_stone", DEEP, "deep stone")):
        drawn = stone.make(*style["drawn"])[0]
        photo = photo_stone.make(*style["photo"])[0]
        mixed, height = make(style)
        save(f"mix_{kind}", mixed, height)
        for name, colour in (("drawn", drawn), ("photo", photo), ("mixed", mixed)):
            report(f"{name} {kind}", colour)
            mean = colour.reshape(-1, 3).mean(0).round().astype(int)
            low = colour.reshape(-1, 3).min(0)
            print("  mean #%02x%02x%02x" % tuple(mean), " darkest channels #%02x%02x%02x" % tuple(low),
                  " luma spread %.1f" % (colour.astype(np.float32) @ LUMA).std())
            rows += sheets.ground_cells(f"{name} {title}", colour, 768)
    sheets.grid(rows, 2).save(OUT / "stone-mix.png")


if __name__ == "__main__":
    main()
