"""The giant mushroom: dome, flat plate or tall funnel, four seeds each, 11 to 30 units."""

import random
from math import cos, pi, sin

from mathutils import Vector

import extra_mesh as em
import extra_tex as tx
from mesh import UP, turned

NAME = "mushroom"
HABITS = ("dome", "plate", "funnel")
TITLES = {"dome": "dome cap", "plate": "wide plate", "funnel": "tall funnel"}
BUDGET = 600
VIEW = 25.0
COLOURS = (tx.CAP_RED, tx.CAP_OCHRE, tx.CAP_MAGENTA)

# (height, cap width, stem radius, S-bend, small ones at the foot, spots, colour)
SEEDS = {
    "dome": [(18.0, 10.5, 1.05, 0.8, 2, 13, 0), (11.0, 9.0, 1.2, 0.2, 2, 10, 0),
             (26.0, 12.0, 1.0, 2.0, 1, 18, 1), (15.0, 7.0, 0.75, 1.4, 2, 0, 2)],
    "plate": [(20.0, 13.0, 0.8, 1.5, 1, 14, 1), (29.2, 14.0, 1.15, 1.0, 2, 16, 0),
              (13.0, 11.5, 0.9, 0.4, 2, 0, 2), (24.0, 10.0, 0.6, 2.0, 1, 9, 1)],
    "funnel": [(22.0, 9.5, 0.85, 1.0, 1, 0, 2), (29.4, 11.0, 1.0, 1.7, 2, 12, 1),
               (14.0, 8.5, 0.8, 0.5, 2, 6, 1), (18.0, 7.0, 0.55, 2.0, 1, 16, 0)],
}
# Variants whose first small one is a half-grown twin: its height as a share of the big one.
TWINS = {("plate", 3): 0.55, ("funnel", 0): 0.5, ("dome", 3): 0.62}

# Cap profile as (radius / R, height / cap height), from the stem out underneath, over the rim,
# in to the crown.
PROFILES = {
    "dome": {"under": [(0.14, 0.16), (0.55, 0.12), (0.93, -0.06)],
             "top": [(0.93, -0.06), (1.0, 0.08), (0.9, 0.46), (0.55, 0.88), (0.0, 1.02)]},
    "plate": {"under": [(0.12, -0.55), (0.45, -0.1), (0.95, 0.34)],
              "top": [(0.95, 0.34), (1.0, 0.56), (0.88, 0.68), (0.45, 0.62), (0.0, 0.8)]},
    "funnel": {"under": [(0.1, -0.5), (0.34, 0.0), (0.93, 0.83)],
               "top": [(0.93, 0.83), (1.0, 0.99), (0.8, 0.88), (0.4, 0.5), (0.0, 0.32)]},
}
CAP_HEIGHT = {"dome": 0.62, "plate": 0.3, "funnel": 0.9}  # in cap radii


def _stem(mesh, foot, top, radius, side, bend, sides, stations, height):
    """An S-bent stem with a bulb foot, from the ground to `top`."""
    def axis(f):
        return foot.lerp(Vector((top.x, top.y, foot.z)), f * f * (3 - 2 * f)) \
            + side * bend * sin(2 * pi * f) + UP * (top.z - foot.z) * f

    fs = [-0.02] + [i / stations for i in range(stations + 1)][1:]
    fs.insert(1, 0.06)
    pts = [axis(f) for f in fs]
    frames = em.frames(pts)
    rows, uvs, aos = [], [], []
    around = max(round(2 * pi * radius / 2.5), 1)
    for p, f, frame in zip(pts, fs, frames):
        r = radius * (1 + 0.75 * max(1 - abs(f - 0.05) / 0.2, 0) - 0.25 * sin(pi * em.clamp(f * 1.1)))
        r *= 0.75 if f <= 0 else 1.0
        rows.append(em.ring(p, frame, r, sides))
        uvs.append([(s / sides * around, p.z / 5.0) for s in range(sides + 1)])
        ao = em.clamp(0.62 + f * 2.2, 0.62, 1.0) * em.clamp(1.0 - (f - 0.7) * 1.25, 0.62, 1.0)
        aos.append([ao] * (sides + 1))
    em.grid(mesh, rows, uvs, aos, tx.STEM, lambda p: em.clamp(p.z / height) ** 2 * 0.5)
    return axis


def _cap(mesh, rng, habit, centre, tilt, radius, tall, colour, sides, spots, height, wave, neck=None):
    phase = rng.uniform(0, 2 * pi), rng.uniform(0, 2 * pi)
    sway = lambda p: em.clamp(p.z / height) ** 2 * 0.5

    def point(a, rr, hh):
        ripple = sin(a * 3 + phase[0]) * 0.6 + sin(a * 5 + phase[1]) * 0.4
        r = rr * radius * (1 + wave * ripple * rr * rr)
        z = hh * tall + wave * radius * 1.3 * sin(a * 2 + phase[1]) * rr ** 3
        p = Vector((cos(a) * r, sin(a) * r, z))
        return centre + p + UP * tilt.dot(p)

    def surface(profile, uv, ao, layer):
        angles = [2 * pi * s / sides for s in range(sides)] + [0.0]
        rows = [[point(a, rr, hh) for a in angles] for rr, hh in profile]
        uvs = [[uv(s, rr) for s in range(sides + 1)] for rr, _ in profile]
        aos = [[ao(rr)] * (sides + 1) for rr, _ in profile]
        em.grid(mesh, rows, uvs, aos, layer, sway)

    under, top = list(PROFILES[habit]["under"]), PROFILES[habit]["top"]
    if neck:  # start the gills at the stem's own width
        under[0] = (neck / radius, under[0][1])
    repeats = max(round(radius * 0.75), 1)
    surface(under, lambda s, rr: (s / sides * repeats, rr), lambda rr: 0.55 + 0.4 * rr, tx.GILL)
    # The crown's picture coordinates are a view from above, so grain runs out from the middle.
    angles = [2 * pi * s / sides for s in range(sides + 1)]
    rows = [[point(a % (2 * pi), rr, hh) for a in angles] for rr, hh in top]
    uvs = [[(0.5 + 0.49 * rr * cos(a), 0.5 + 0.49 * rr * sin(a)) for a in angles] for rr, _ in top]
    aos = [[em.clamp(0.82 + 0.18 * i / 2)] * (sides + 1) for i in range(len(top))]
    em.grid(mesh, rows, uvs, aos, colour, sway)

    def surface_at(a, rr):
        for (r0, h0), (r1, h1) in zip(top[1:], top[2:]):
            if r1 <= rr <= r0:
                # On the flat facet between the two nearest sides, so a spot does not sink.
                step = 2 * pi / sides
                i = int(a / step)
                t = a / step - i
                p = [point((i + j) * step, r0, h0).lerp(point((i + j) * step, r1, h1), (r0 - rr) / (r0 - r1))
                     for j in (0, 1)]
                return p[0].lerp(p[1], t)
        return point(a, rr, top[-1][1])

    placed = []
    for _ in range(spots * 30):
        if len(placed) == spots:
            break
        a, rr = rng.uniform(0, 2 * pi), rng.uniform(0.04, 1.0) ** 0.6 * 0.9
        size = rng.uniform(0.065, 0.13) * radius * (1.0 if len(placed) % 4 else 1.35)
        p = surface_at(a, rr)
        if any((p - q).length < size + s * 1.15 for q, s in placed):
            continue
        along = surface_at(a, max(rr - 0.06, 0.0)) - p
        normal = (surface_at(a + 0.12, rr) - p).cross(along)
        if normal.length < 1e-5:
            continue
        normal.normalize()
        if normal.z < 0:
            normal = -normal
        em.star(mesh, p + normal * size * 0.16, normal, size, 5, size * 0.22, tx.STEM, sway(p))
        placed.append((p, size))


def _skirt(mesh, axis, f, radius, sides, height):
    """The torn ring a stem keeps."""
    p, q = axis(f), axis(f + 0.02)
    frame = em.frames([p, q])[0]
    outer = em.ring(p - UP * radius * 1.0, frame, radius * 1.75, sides, lambda s: 1.18 if s % 2 else 0.86)
    inner = em.ring(p + UP * radius * 0.1, frame, radius * 0.8, sides)
    uvs = [[(s / sides * 3, v) for s in range(sides + 1)] for v in (0.0, 0.4)]
    em.grid(mesh, [outer, inner], uvs, [[0.95] * (sides + 1), [1.0] * (sides + 1)], tx.GILL,
            lambda p: em.clamp(p.z / height) ** 2 * 0.5)


def build(habit, seed):
    rng = random.Random(f"mushroom:{habit}:{seed}")
    height, width, stem_r, bend, young, spots, colour = SEEDS[habit][seed]
    mesh = em.new()
    radius, tall = width / 2, CAP_HEIGHT[habit] * width / 2
    heading = rng.choice((0, pi)) + rng.uniform(-0.5, 0.5)
    side = turned(heading, 0)
    drift = -side * bend * rng.uniform(0.4, 1.1)
    tilt = Vector((rng.uniform(-0.12, 0.12), rng.uniform(-0.2, 0.02), 0))
    top_of_profile = max(h for _, h in PROFILES[habit]["top"])
    centre = drift + UP * (height - tall * top_of_profile - radius * 0.08)
    under0 = PROFILES[habit]["under"][0]
    axis = _stem(mesh, Vector(), centre + UP * tall * (under0[1] + 0.12), stem_r, side, bend, 7, 8, height)
    _cap(mesh, rng, habit, centre, tilt, radius, tall, COLOURS[colour], 16, spots, height,
         0.02 + 0.015 * seed, neck=stem_r * 0.78)
    if (habit == "dome" or seed % 2 == 0) and (habit, seed) not in TWINS:
        _skirt(mesh, axis, (0.66, 0.7, 0.62, 0.55)[seed], stem_r * 0.95, 8, height)
    for i in range(young):
        # Small ones beside and before the foot, never hidden behind it.
        a = (-2.75, -0.45, -1.9)[i] + rng.uniform(-0.25, 0.25)
        foot = turned(a, 0) * (stem_r * 2.2 + rng.uniform(0.5, 1.6))
        twin = TWINS.get((habit, seed)) if i == 0 else None
        h = height * twin if twin else min(height * rng.uniform(0.14, 0.27), 6.0) * (1.0, 0.72, 0.52)[i]
        r = h * (0.24 if twin else rng.uniform(0.34, 0.46))
        top = foot + turned(a, 0) * h * (0.3 if twin else 0.22) + UP * (h - r * 0.5)
        kind = habit if twin or (i == 0 and habit != "funnel") else "dome"
        if twin:  # its cap leans clear of the big stem
            foot = turned(a, 0) * stem_r * 1.3
            top = foot + turned(a, 0) * h * 0.38 + UP * (h - r * 0.5)
        thick = stem_r * 0.55 if twin else r * 0.22
        _stem(mesh, foot, top + UP * r * CAP_HEIGHT[kind] * 0.15, thick, turned(a, 0), h * 0.05,
              6 if twin else 5, 4 if twin else 2, height)
        _cap(mesh, rng, kind, top, Vector((cos(a) * 0.22, sin(a) * 0.22, 0)), r, r * CAP_HEIGHT[kind],
             COLOURS[colour], 10 if twin else 7, 0, height, 0.02, neck=thick * 0.78)
    return mesh
