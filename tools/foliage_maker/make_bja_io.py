"""Reading back a glb and hashing a mesh, copied from make.py (importing it would run it)."""

import hashlib
import json
import struct

import numpy as np


def inspect(path):
    """(triangles, highest y) read back from a glb."""
    raw = path.read_bytes()
    length = struct.unpack_from("<I", raw, 12)[0]
    doc = json.loads(raw[20:20 + length])
    prims = [p for m in doc["meshes"] for p in m["primitives"]]
    tris = sum(doc["accessors"][p["indices"]]["count"] // 3 for p in prims)
    return tris, max(doc["accessors"][p["attributes"]["POSITION"]]["max"][1] for p in prims)


def digest(mesh):
    data = np.array([c for p in mesh.co for c in p] + mesh.ao, np.float32)
    return hashlib.sha1(data.tobytes()).hexdigest()[:12]
