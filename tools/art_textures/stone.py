"""A weathered cliff: flat-lying layered blocks, crisp joints, small stains."""

import numpy as np

from common import blob, blur, flatten, noise, quantise, ramp, rgb, to_height

SIZE = 512
ROCK = ["3b383d", "767372", "b1ada0"]


def cells(u, v, rng, cw, ch):
    """Wrapping Worley cells stretched level: cell id and distance to the joint."""
    nx, ny = round(SIZE / cw), round(SIZE / ch)
    cw, ch = SIZE / nx, SIZE / ny
    px = rng.uniform(0.1, 0.9, (ny, nx))
    py = rng.uniform(0.2, 0.8, (ny, nx))
    shift = rng.uniform(0, 1, ny)
    gy = np.floor(v / ch).astype(int)
    best = np.full(u.shape, 1e9, np.float32)
    second = best.copy()
    ident = np.zeros(u.shape, np.int32)
    for oy in (-1, 0, 1):
        row = (gy + oy) % ny
        ux = u / cw - shift[row]
        gx = np.floor(ux).astype(int)
        for ox in (-2, -1, 0, 1, 2):
            col = (gx + ox) % nx
            dx = (gx + ox + px[row, col] - ux) * cw
            dy = (gy + oy + py[row, col]) * ch - v
            # Joints between layers weigh more than upright ones.
            d = np.abs(dx) ** 2.6 + np.abs(dy * cw / ch * 0.9) ** 2.6
            d = (d ** (1 / 2.6)).astype(np.float32)
            closer = d < best
            second = np.where(closer, best, np.minimum(second, d))
            ident = np.where(closer, row * nx + col, ident)
            best = np.where(closer, d, best)
    return ident, second - best, rng.random((nx * ny, 3)).astype(np.float32)


def cuts(rng, low, high):
    """Random places round the square, between `low` and `high` apart."""
    steps = []
    while sum(steps) < SIZE - low:
        steps.append(rng.uniform(low, high))
    steps = np.array(steps) * SIZE / sum(steps)
    return (np.cumsum(steps) + rng.uniform(0, SIZE)) % SIZE


def nearest(pos, marks):
    """(signed distance to the closest mark, id of the span holding pos), wrapping."""
    marks = np.sort(marks)
    d = (pos[..., None] - marks + SIZE / 2) % SIZE - SIZE / 2
    closest = np.abs(d).argmin(-1)
    signed = np.take_along_axis(d, closest[..., None], -1)[..., 0]
    span = np.searchsorted(marks, pos % SIZE) % len(marks)
    return signed.astype(np.float32), span, closest


def slabs(u, v, rng):
    """Flat courses, each broken into long blocks by leaning joints."""
    marks = np.sort(cuts(rng, 13, 48))
    down, course, line = nearest(v, marks)
    across = np.zeros_like(u)
    block = np.zeros(u.shape, np.int32)
    seen = 0
    for i in range(len(marks)):
        here = course == i
        joints = cuts(rng, 26, 100)
        lean = rng.uniform(-0.5, 0.5)
        signed, span, _ = nearest(u[here] + lean * down[here], joints)
        across[here] = np.abs(signed)
        block[here] = seen + span
        seen += len(joints)
    return block, course, down, line, across, len(marks), seen


def make(seed=11):
    rng = np.random.default_rng(seed)
    y, x = np.mgrid[0:SIZE, 0:SIZE].astype(np.float32)
    wu = x + 9 * noise(SIZE, 48, rng) + 4 * noise(SIZE, 13, rng) + 1.8 * noise(SIZE, 5, rng)
    wv = y + 6 * noise(SIZE, 70, rng) + 3.5 * noise(SIZE, 21, rng) + 1.6 * noise(SIZE, 6, rng)

    block, course, down, line, across, courses, blocks = slabs(wu, wv, rng)
    small, small_edge, small_rand = cells(wu + 5 * noise(SIZE, 9, rng), wv, rng, 21, 9)
    block_rand = rng.random((blocks, 2)).astype(np.float32)
    tone = block_rand[block, 0]
    piece = small_rand[small, 0]

    level = 0.57 + 0.2 * (tone - 0.5) + 0.2 * (piece - 0.5)
    level += 0.1 * (rng.random(courses).astype(np.float32)[course] - 0.5)
    level += 0.11 * noise(SIZE, 11, rng) + 0.12 * noise(SIZE, 4, rng)
    colour = ramp(level, ROCK).astype(np.float32)
    hue = (block_rand[block, 1] - 0.5)[..., None]
    colour *= 1 + hue * np.array([0.06, 0.01, -0.05], dtype=np.float32)
    beds = blur_level(noise(SIZE, 3, rng), 9)
    colour *= (1 + 0.13 * np.clip(beds * 3, -1, 1))[..., None]

    # The level joints are the strong ones; each fades in and out along its run.
    strength = np.clip(noise(SIZE, 33, rng) * 1.5 + noise(SIZE, 11, rng) + 0.9, 0, 1)
    wide = 1.5 + 1.5 * np.clip(noise(SIZE, 27, rng) * 2, -0.4, 1)
    flat = np.clip((wide - np.abs(down)) / 1.0 + 0.4, 0, 1) * (0.35 + 0.65 * strength)
    upright = np.clip((1.8 - across) / 1.0, 0, 1) * np.clip(noise(SIZE, 17, rng) * 3 + 0.8, 0, 1)
    open_small = np.clip(noise(SIZE, 19, rng) * 3 - 0.45, 0, 1)
    hair = np.clip((1.7 - small_edge) / 1.0, 0, 1) * open_small
    joint = np.maximum(flat, upright * 0.85)

    # Pale lip on the block under a joint, a little shade above it.
    lip = np.clip(1 - np.abs(down - wide - 2.0) / 2.2, 0, 1) * strength * (1 - joint)
    under = np.clip(1 - np.abs(down + wide + 2.5) / 3.5, 0, 1) * strength
    colour *= (1 + 0.26 * lip - 0.16 * under)[..., None]
    dark = rgb("3b383d") * 0.86
    colour = colour * (1 - hair[..., None] * 0.55) + dark * hair[..., None] * 0.55
    colour = colour * (1 - joint[..., None] * 0.9) + dark * joint[..., None] * 0.9

    height = 8 * tone + 4 * piece + 2.0 * noise(SIZE, 7, rng) + 1.0 * noise(SIZE, 3, rng)
    height += np.minimum(np.abs(down), 8) * 0.5 + np.minimum(across, 7) * 0.3
    height += np.minimum(small_edge, 5) * 0.3 - joint * 8 - hair * 3

    stains(colour, rng, "8c7c58", 170, joint)
    stains(colour, rng, "6e7a58", 160, joint)
    stains(colour, rng, "aca996", 150, joint)

    grain = noise(SIZE, 2, rng)
    pit = noise(SIZE, 3, rng)
    colour *= (1 + 0.13 * grain)[..., None]
    colour[pit > 0.58] *= 0.77
    colour[pit < -0.66] *= 1.17
    cavity = height - blur(height, 5)
    colour *= (1 + np.clip(cavity * 0.035, -0.2, 0.12))[..., None]
    colour = flatten(colour, 16, 0.25)
    return quantise(colour, 32), to_height(height)


def blur_level(a, length):
    """Smears along the layers only."""
    return sum(np.roll(a, s, 1) for s in range(-length, length + 1)) / (2 * length + 1)


def stains(colour, rng, tint, count, joint):
    """Lichen: tight speckle clusters no larger than a hand."""
    speckle = noise(SIZE, 3, rng) + 0.6 * noise(SIZE, 2, rng)
    for _ in range(count):
        cx, cy = rng.uniform(0, SIZE, 2)
        r = rng.uniform(2.5, 7)
        rows, cols, d = blob(SIZE, cx, cy, r * rng.uniform(1, 1.6), r, 0, rng, 0.5)
        mask = np.clip(1.3 - d, 0, 1) * (speckle[rows, cols] > -0.1) * (1 - joint[rows, cols])
        mask = np.minimum(mask * 1.5, 0.55)[..., None]
        under = colour[rows, cols]
        light = (under @ np.array([0.3, 0.59, 0.11], np.float32) / 115)[..., None]
        colour[rows, cols] = under * (1 - mask) + rgb(tint) * np.clip(light, 0.75, 1.25) * mask
