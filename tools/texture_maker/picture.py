"""The picture work: a square of a picture made into a texture
that tiles and has nothing to know it by. No questions and no files but the pictures read.
"""

import math
from dataclasses import dataclass

import numpy as np
from PIL import Image

# The edges are joined over a strip as wide as the square's side by this, cut beyond the square.
JOIN = 5
# Fewer pixels a side than this are no texture.
LEAST = 32
# Looking for a calm square: darker than the tone round it by this much of 1 is a crack.
CRACK = 0.07
# Rounds of looking for cracks: after the first, the tone round one is no longer dark with it.
ROUNDS = 2
# How far apart two heights hide one another where the edges are joined.
COVER = 0.35
LIGHT = (0.3, 0.59, 0.11)


class Wrong(Exception):
    """What the user has to put right, in words."""


# --- The square --------------------------------------------------------------

def whole(side):
    """The side with the strip its edges are joined over."""
    return side + side // JOIN


def largest(picture):
    """The largest square this picture has room for."""
    small = min(picture.size)
    side = max((s for s in range(small + 1) if whole(s) <= small), default=0)
    if side < LEAST:
        raise Wrong(f"a picture of {picture.width}x{picture.height} is too small; at least {whole(LEAST)} pixels a side")
    return side


def room(picture, side):
    """How far right and down the corner of a square may lie."""
    return picture.width - whole(side), picture.height - whole(side)


def calmest(picture, side):
    """Up to six corners of squares that lie mostly apart, the calmest first: few
    texels much darker than round them (cracks, stains), and an even tone."""
    width, height = picture.size
    scale = max(min(width, height) // 512, 1)
    small = light(floats(picture.resize((width // scale, height // scale), Image.Resampling.BILINEAR)))
    tone = blurred(small, 12)
    n = min(-(-whole(side) // scale), *small.shape)

    def means(values):
        """The mean over the square at every eighth place."""
        total = np.pad(np.cumsum(np.cumsum(values, 0, dtype=np.float64), 1), ((1, 0), (1, 0)))
        return (total[n:, n:] - total[:-n, n:] - total[n:, :-n] + total[:-n, :-n])[::8, ::8] / n**2

    uneven = np.sqrt(np.maximum(means(tone**2) - means(tone) ** 2, 0))
    score = means(small < tone - CRACK) + 2 * uneven
    out = []
    for place in np.argsort(score, axis=None, kind="stable"):
        row, column = divmod(int(place), score.shape[1])
        # Rounding of the scale must not carry it over the edge.
        x, y = min(column * 8 * scale, width - whole(side)), min(row * 8 * scale, height - whole(side))
        if all(max(abs(x - a), abs(y - b)) > whole(side) // 2 for a, b in out):
            out.append((x, y))
            if len(out) == 6:
                break
    return out


# --- The picture, as numbers from 0 to 1: [row, column, channel] ----------------

def open_picture(path):
    try:
        picture = Image.open(path)
        if max(picture.size) > 16384:
            raise Wrong(f"{path}: {picture.width}x{picture.height} is too large; at most 16384 a side")
        picture.load()
        return picture
    except (OSError, ValueError, SyntaxError, Image.DecompressionBombError) as e:
        raise Wrong(f"{path}: {e}") from e


def open_height(path, colour):
    """The height that belongs to `colour`, brought to its size."""
    height = open_picture(path)
    if height.width * colour.height != height.height * colour.width:
        raise Wrong(f"{path}: {height.width}x{height.height} has another shape than the colour's {colour.width}x{colour.height}, so it is not of the same place")
    if height.size == colour.size:
        return height
    # One channel of floats: Pillow doesn't resize every 16-bit kind.
    return Image.fromarray(light(floats(height)).astype(np.float32)).resize(colour.size, Image.Resampling.BILINEAR)


def floats(picture):
    """Whatever kind of picture, as three channels from 0 to 1."""
    if picture.mode == "F":  # open_height's
        grey = np.asarray(picture, dtype=np.float64)
    elif picture.mode.startswith("I"):  # 16 bits of grey
        grey = np.asarray(picture).astype(np.float64) / 65535
    else:
        return np.asarray(picture.convert("RGB")).astype(np.float64) / 255
    return np.repeat(grey[..., None], 3, axis=2)


def light(texels):
    return texels @ np.array(LIGHT)


def resized(texels, size):
    channels = [Image.fromarray(texels[..., c].astype(np.float32)).resize((size, size), Image.Resampling.BILINEAR) for c in range(texels.shape[2])]
    return np.stack([np.asarray(c, dtype=np.float64) for c in channels], axis=2)


def blurred(values, r):
    """The mean of the `r` texels each way round each, going on at the other side."""
    for axis in (0, 1):
        n = values.shape[axis]
        at = np.arange(-r, n + r) % n
        total = np.cumsum(np.take(values, at, axis), axis, dtype=np.float64)
        total = np.concatenate([np.zeros_like(np.take(total, [0], axis)), total], axis)
        ends = np.arange(n)
        values = (np.take(total, ends + 2 * r + 1, axis) - np.take(total, ends, axis)) / (2 * r + 1)
    return values


# --- Calming it -----------------------------------------------------------------

def plain_mean(texels, marks):
    """The mean of the texels that are not marked."""
    plain = marks < 0.5
    return texels[plain].mean(0) if plain.any() else texels.mean((0, 1))


def without(texels, marks, r):
    """The mean of the `r` texels each way that are not marked."""
    left = (1 - blurred(marks, r))[..., None]
    mean = blurred(texels * (1 - marks)[..., None], r)
    return np.where(left > 1e-3, mean / np.maximum(left, 1e-3), plain_mean(texels, marks))


def cracks(colour, r, depth, speck):
    """1 at what is darker than the tone round it by `depth` and just round that, 0 at
    plain rock. A few texels alone, `speck` each way, are grain, but not where they are
    darker by half as much again: that is a crack, however thin."""
    marks = np.zeros(colour.shape[:2])
    for _ in range(ROUNDS):
        under = light(without(colour, marks, r)) - light(colour)
        wide = blurred((under > depth).astype(np.float64), speck) > 0.3
        thin = blurred((under > 1.5 * depth).astype(np.float64), 1) > 0.05
        marks = (wide | thin).astype(np.float64)
    return marks


def healed(texels, marks, r):
    """What stands out of the tone round it, the marked texels' taken from plain rock
    elsewhere: the first of a row of places that is plain, so that most of a crack
    takes it from one."""
    grain = texels - without(texels, marks, r)
    soft = blurred(marks, 1)
    soft[soft < 1e-9] = 0  # the sums' rounding
    rows, columns = np.nonzero(soft)
    down, across = soft.shape
    best = np.full(len(rows), np.inf)
    from_rows, from_columns = rows.copy(), columns.copy()
    for k in range(1, 200):
        # Out in a spiral, by the golden angle.
        turn, far = k * 2.4, r * 0.6 * math.sqrt(k)
        there_rows = (rows + int(far * math.sin(turn))) % down
        there_columns = (columns + int(far * math.cos(turn))) % across
        mark = soft[there_rows, there_columns]
        better = mark < best
        best[better] = mark[better]
        from_rows[better], from_columns[better] = there_rows[better], there_columns[better]
        if not best.any():
            break
    share = np.minimum(soft[rows, columns] * 2, 1)[:, None]
    out = grain.copy()
    out[rows, columns] = grain[rows, columns] * (1 - share) + grain[from_rows, from_columns] * share
    return out


def stretched(height):
    """From its lowest fiftieth to its highest, brought to 0.15 to 0.8: pictures use
    little of the range, and the game blends materials by it."""
    low, high = np.quantile(height, [0.02, 0.98])
    if high - low < 1e-4:
        return np.full_like(height, 0.5)
    return np.clip(0.15 + 0.65 * (height - low) / (high - low), 0, 1)


def joined(colour, height, size):
    """Both cut to `size`. Over the strip at its start the picture goes over into what
    lies beyond its end, the taller texel first: so the start goes on from the end."""
    for _ in range(2):  # down, then (turned) across
        strip = len(height) - size
        t = (np.arange(strip)[:, None, None] + 0.5) / strip
        lead = (height[:strip] - height[size:]) * 2 * t * (1 - t)
        share = np.clip((t + lead - 0.5) / COVER + 0.5, 0, 1)

        def turned(v):
            return np.concatenate([v[:strip] * share + v[size:] * (1 - share), v[strip:size]]).swapaxes(0, 1)

        colour, height = turned(colour), turned(height)
    return colour, height


@dataclass(frozen=True)
class Recipe:
    """What to make of a square: the same picture, square and recipe give the same texture."""

    resolution: int = 1024
    calm: float = 0.5  # 0 leaves cracks and stains, 1 paints over all that stands out
    meet: bool = True  # join the edges
    darker: float = 0.0  # this share of the light goes
    cooler: float = 0.0  # this share of the colour goes, and a little blue comes


def make(colour, height, corner, side, recipe):
    """The texture's colour and height as pictures. Without a height, bright is high."""
    (x, y), size = corner, recipe.resolution
    box = (x, y, x + whole(side), y + whole(side))
    colour = resized(floats(colour.crop(box)), whole(size))
    height = resized(floats(height.crop(box))[..., :1], whole(size)) if height else light(colour)[..., None]

    r = max(size // 25, 1)  # how wide "round it" is
    if recipe.calm > 0:
        marks = cracks(colour, r, 0.11 * 0.25**recipe.calm, max(size // 400, 1))
        own, slow = plain_mean(colour, marks), without(colour, marks, 3 * r)
        # Slow changes of tone would show each copy. The cracks held most of the
        # contrast: what is left is drawn a little stronger.
        colour = own + (1 + 0.8 * recipe.calm) * healed(colour, marks, r) + max(1 - 1.5 * recipe.calm, 0) * (slow - own)
        height = healed(height, marks, r)
    height = stretched(height)
    colour, height = joined(colour, height, size) if recipe.meet else (colour[:size, :size], height[:size, :size])
    grey, cool = light(colour)[..., None], recipe.cooler
    colour = (grey + (1 - cool) * (colour - grey)) * np.array([1 - 0.06 * cool, 1, 1 + 0.12 * cool]) * (1 - recipe.darker)
    return tuple(Image.fromarray(np.ascontiguousarray(np.clip(np.rint(v * 255), 0, 255).astype(np.uint8))) for v in (colour, height[..., 0]))
