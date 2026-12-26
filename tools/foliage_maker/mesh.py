"""A conifer as plain lists: tapered tubes and trimmed, bent cards. Z is up, units of 0.5 m."""

from math import cos, exp, pi, sin

from mathutils import Matrix, Vector

import textures as tx

UP = Vector((0, 0, 1))
STATIONS = (0.0, 0.3, 0.68, 1.0)  # four of them: six triangles a card
BARK_TILE = 1.6  # units of trunk one bark picture covers


class Mesh:
    def __init__(self, spans):
        self.spans = spans  # per clump layer, from textures.trim
        self.co, self.normal, self.uv, self.ao, self.layer, self.sway = [], [], [], [], [], []
        self.shadow = []  # a clump's underside and root, darker
        self.tris = []
        self.cards = []  # (first vertex, centre, area)
        self.wood_tris = 0

    def vertex(self, co, normal, uv, layer, sway, ao=1.0):
        self.co.append(co)
        self.normal.append(normal)
        self.uv.append(uv)
        self.layer.append(layer)
        self.sway.append(sway)
        self.ao.append(ao)
        self.shadow.append(1.0)
        return len(self.co) - 1

    def card(self, base, along, across, width, sag, layer, clump, height):
        """`base` to `base + along`, sagging `sag` at the tip, trimmed to the picture."""
        first = len(self.co)
        across = across.normalized()
        length = along.length
        rows = []
        for t, (v, u0, u1) in zip(STATIONS, self.spans[layer]):
            mid = base + along * t - UP * sag * t * t
            row = []
            for u in (u0, u1):
                p = mid + across * ((u - 0.5) * width)
                # Normals point out of the crown first, out of the clump second.
                crown = Vector((p.x, p.y, 0))
                crown = crown.normalized() if crown.length > 1e-3 else Vector((0, -1, 0))
                local = p - clump
                local = local.normalized() if local.length > 1e-3 else UP
                normal = (crown * 0.85 + local * 1.0 + UP * 0.4).normalized()
                row.append(self.vertex(p, normal, (u, v), layer, min(p.z / height, 1.0)))
                under = min(max((clump.z + 0.3 - p.z) / 1.0, 0.0), 1.0)
                self.shadow[row[-1]] = (1 - 0.22 * under) * (0.8 if t == 0 else 1.0)
            rows.append(row)
        for lo, hi in zip(rows, rows[1:]):
            self.tris.append((lo[0], lo[1], hi[1]))
            self.tris.append((lo[0], hi[1], hi[0]))
        self.cards.append((first, base + along * 0.5, length * width))

    def tube(self, points, radii, sides, height):
        """Tapered tube; a last radius of 0 closes it to a point with one triangle a side."""
        frames = []
        for i in range(len(points)):
            d = (points[min(i + 1, len(points) - 1)] - points[max(i - 1, 0)]).normalized()
            a = d.cross(Vector((1, 0, 0)) if abs(d.x) < 0.9 else Vector((0, 1, 0)))
            if frames:  # carry the frame along so the tube does not twist
                prev = frames[-1][0]
                a = prev - d * prev.dot(d)
            a.normalize()
            frames.append((a, d.cross(a).normalized()))
        rows, run = [], 0.0
        for i, (p, r) in enumerate(zip(points, radii)):
            if i:
                run += (p - points[i - 1]).length
            a, b = frames[i]
            row = []
            around = max(round(2 * pi * radii[0] / 1.1), 1)  # whole repeats, so no seam
            for s in range(sides + 1):
                t = 2 * pi * s / sides
                n = a * cos(t) + b * sin(t)
                uv = (s / sides * around, run / BARK_TILE)
                row.append(self.vertex(p + n * r, n.normalized(), uv, tx.BARK,
                                       min(max(p.z, 0) / height, 1.0) ** 2))
            rows.append(row)
        before = len(self.tris)
        for i, (lo, hi) in enumerate(zip(rows, rows[1:])):
            for s in range(sides):
                if radii[i + 1] > 0:
                    self.tris.append((lo[s], lo[s + 1], hi[s + 1]))
                    self.tris.append((lo[s], hi[s + 1], hi[s]))
                else:
                    self.tris.append((lo[s], lo[s + 1], hi[s]))
        self.wood_tris += len(self.tris) - before

    def occlude(self, radius_at, height):
        """Bake 0.55 (core, underside) to 1.0 (top, tips) into each vertex."""
        cell = 0.6
        grid = {}
        for _, c, area in self.cards:
            key = (int(c.x // cell), int(c.y // cell), int(c.z // cell))
            grid[key] = grid.get(key, 0.0) + area * 0.5 / cell ** 2
        rays = [UP] + [Vector((cos(i * pi / 3) * 0.66, sin(i * pi / 3) * 0.66, 0.75)) for i in range(6)]
        rays += [Vector((cos(i * pi / 2 + 0.4), sin(i * pi / 2 + 0.4), 0.1)) for i in range(4)]
        for i, p in enumerate(self.co):
            seen = 0.0
            for ray in rays:
                depth = 0.0
                for step in range(1, 7):
                    q = p + ray * (step * cell)
                    depth += grid.get((int(q.x // cell), int(q.y // cell), int(q.z // cell)), 0.0)
                seen += exp(-depth * 0.22)
            seen = min(seen / len(rays) * 1.7, 1.0)
            out = min(Vector((p.x, p.y)).length / max(radius_at(p.z), 0.4), 1.0)
            value = 0.55 + 0.45 * min(0.6 * out ** 2 + 0.5 * seen, 1.0)
            if self.layer[i] == tx.BARK:
                value = min(value + 0.08, 1.0)
            self.ao[i] = value * self.shadow[i] * (0.86 + 0.14 * min(max(p.z / height, 0) * 1.6, 1))


def rolled(direction, roll):
    """A vector across `direction`, level at roll 0, on edge at a quarter turn."""
    level = direction.cross(UP)
    level = level.normalized() if level.length > 1e-3 else Vector((1, 0, 0))
    return Matrix.Rotation(roll, 3, direction.normalized()) @ level


def turned(angle, lift):
    """A unit direction at `angle` round the trunk, raised by `lift` radians."""
    return Vector((cos(angle) * cos(lift), sin(angle) * cos(lift), sin(lift)))
