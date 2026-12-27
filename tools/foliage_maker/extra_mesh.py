"""Opaque swept and lathed shapes for snag, cactus and giant mushroom, on mesh.Mesh's lists."""

from math import cos, pi, sin

from mathutils import Vector

from mesh import UP, Mesh


def new():
    mesh = Mesh([])
    mesh.marks = {}
    return mesh


def clamp(v, lo=0.0, hi=1.0):
    return max(lo, min(v, hi))


def grid(mesh, rows, uvs, aos, layer, sway):
    """Closed rings (first point repeated last), stacked. Smooth normals from the neighbours.

    Faces look out when rings run counter-clockwise (from above) and the stack runs up.
    A ring shrunk to a point closes the surface with one triangle a side.
    """
    n, sides = len(rows), len(rows[0]) - 1
    index = []
    for i, row in enumerate(rows):
        ids = []
        for s, p in enumerate(row):
            lo, hi = rows[max(i - 1, 0)], rows[min(i + 1, n - 1)]
            around = row[(s + 1) % sides] - row[(s - 1) % sides]
            normal = around.cross(hi[s] - lo[s])
            if normal.length < 1e-6:  # an apex: the direction of the stack's end
                ring = rows[i - 1] if i else rows[1]
                centre = sum(ring[:-1], Vector()) / sides
                normal = p - centre if (p - centre).length > 1e-6 else (UP if i else -UP)
            normal = normal.normalized()
            ids.append(mesh.vertex(p, normal, uvs[i][s], layer, sway(p), aos[i][s]))
        index.append(ids)
    for i, (lo, hi) in enumerate(zip(index, index[1:])):
        for s in range(sides):
            a, b, c, d = lo[s], lo[s + 1], hi[s + 1], hi[s]
            for tri in ((a, b, c), (a, c, d)):
                x, y, z = (mesh.co[v] for v in tri)
                if (y - x).cross(z - x).length > 1e-6:
                    mesh.tris.append(tri)
    return index


def frames(points):
    """A carried frame (a, b) at each point of a path, so a sweep does not twist."""
    out = []
    for i in range(len(points)):
        d = (points[min(i + 1, len(points) - 1)] - points[max(i - 1, 0)]).normalized()
        if out:
            a = out[-1][0]
        else:
            a = Vector((1, 0, 0)) if abs(d.x) < 0.9 else Vector((0, 1, 0))
        a = (a - d * a.dot(d)).normalized()
        out.append((a, d.cross(a).normalized()))
    return out


def ring(centre, frame, radius, sides, shape=None, spin=0.0):
    """One closed ring; `shape(s)` scales the radius of corner s."""
    a, b = frame
    pts = []
    for s in range(sides):
        t = 2 * pi * s / sides + spin
        r = radius * (shape(s) if shape else 1.0)
        pts.append(centre + (a * cos(t) + b * sin(t)) * r)
    return pts + [pts[0].copy()]


def star(mesh, centre, normal, radius, points, lift, layer, sway, cup=0.0, notch=1.0):
    """A small pointed rosette: a flower, or with few points a cap spot."""
    a = normal.cross(Vector((1, 0, 0)) if abs(normal.x) < 0.9 else Vector((0, 1, 0))).normalized()
    b = normal.cross(a).normalized()
    mid = mesh.vertex(centre + normal * lift, normal, (0.5, 0.5), layer, sway)
    edge = []
    for i in range(points):
        t = 2 * pi * i / points
        d = a * cos(t) + b * sin(t)
        r = radius * (notch if i % 2 else 1.0)
        edge.append(mesh.vertex(centre + d * r + normal * cup, (normal + d * (0.4 if cup <= 0 else -0.3)).normalized(),
                                (0.5 + 0.48 * cos(t), 0.5 + 0.48 * sin(t)), layer, sway, 0.95))
    for i in range(points):
        mesh.tris.append((mid, edge[i], edge[(i + 1) % points]))
