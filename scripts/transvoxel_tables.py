#!/usr/bin/env python3
"""Writes crates/mesh/src/transvoxel/tables.rs from Lengyel's Transvoxel.cpp.

Only the transition tables are taken (the regular cells stay flying edges'
own table). The values are copied verbatim.

    curl -sSfL -o /tmp/tv/Transvoxel.cpp \
        https://raw.githubusercontent.com/EricLengyel/Transvoxel/main/Transvoxel.cpp
    python3 -I scripts/transvoxel_tables.py /tmp/tv/Transvoxel.cpp crates/mesh/src/transvoxel/tables.rs
"""

import re
import sys


def array_body(src, name):
    """The text between the braces of `name`'s initialiser."""
    m = re.search(re.escape(name) + r"\s*\[[^=]*=\s*\{", src)
    if not m:
        sys.exit(f"{name} not found")
    depth, i = 1, m.end()
    while depth:
        depth += {"{": 1, "}": -1}.get(src[i], 0)
        i += 1
    return src[m.end() : i - 1]


def numbers(text):
    return [int(t, 0) for t in re.findall(r"0x[0-9A-Fa-f]+|\d+", text)]


def groups(body):
    """The `{...}` groups of a nested initialiser, as number lists."""
    return [numbers(g) for g in re.findall(r"\{([^{}]*)\}", body)]


def rows(values, per, fmt):
    return "\n".join("    " + " ".join(fmt(v) + "," for v in values[i : i + per]) for i in range(0, len(values), per))


def main(cpp, out):
    src = open(cpp).read()
    classes = numbers(array_body(src, "transitionCellClass"))
    assert len(classes) == 512
    # {geometryCounts, {indexes}}: the outer groups hold one inner group each.
    cell_body = array_body(src, "transitionCellData")
    cells = [(int(c, 0), numbers(ix)) for c, ix in re.findall(r"\{\s*(0x[0-9A-Fa-f]+)\s*,\s*\{([^{}]*)\}\s*\}", cell_body)]
    assert len(cells) == 56
    for counts, ix in cells:
        assert len(ix) == 3 * (counts & 0x0F), (counts, ix)
    vertex = groups(array_body(src, "transitionVertexData"))
    assert len(vertex) == 512

    lines = [
        "//! Eric Lengyel's Transvoxel transition-cell tables, copied verbatim by",
        "//! `scripts/transvoxel_tables.py` from",
        "//! <https://github.com/EricLengyel/Transvoxel/blob/main/Transvoxel.cpp>.",
        "//! Their numbering is translated in [`super::cell`]; nothing here is ours.",
        "//!",
        "//! MIT License",
        "//!",
        "//! Copyright (c) 2009 Eric Lengyel",
        "//!",
        "//! Permission is hereby granted, free of charge, to any person obtaining a copy",
        "//! of this software and associated documentation files (the \"Software\"), to deal",
        "//! in the Software without restriction, including without limitation the rights",
        "//! to use, copy, modify, merge, publish, distribute, sublicense, and/or sell",
        "//! copies of the Software, and to permit persons to whom the Software is",
        "//! furnished to do so, subject to the following conditions:",
        "//!",
        "//! The above copyright notice and this permission notice shall be included in all",
        "//! copies or substantial portions of the Software.",
        "//!",
        "//! THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR",
        "//! IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,",
        "//! FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE",
        "//! AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER",
        "//! LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,",
        "//! OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE",
        "//! SOFTWARE.",
        "",
        "/// `transitionCellClass`: the equivalence class of each 9-bit case. The",
        "/// high bit says the case is the class's inverse: wind its triangles the",
        "/// other way. AND with `0x7F` before indexing [`TRANSITION_CELL_DATA`].",
        "#[rustfmt::skip]",
        "pub const TRANSITION_CELL_CLASS: [u8; 512] = [",
        rows(classes, 16, lambda v: f"0x{v:02X}"),
        "];",
        "",
        "/// `transitionCellData`: per class, the vertex count (high nibble) and",
        "/// triangle count (low nibble), and the triangles as indexes into the",
        "/// case's [`TRANSITION_VERTEX_DATA`] row.",
        "#[rustfmt::skip]",
        "pub const TRANSITION_CELL_DATA: [(u8, &[u8]); 56] = [",
    ]
    for counts, ix in cells:
        lines.append(f"    (0x{counts:02X}, &[{', '.join(str(i) for i in ix)}]),")
    lines += [
        "];",
        "",
        "/// `transitionVertexData`: per case, its vertices. Low byte: the edge's two",
        "/// endpoints (high nibble, low nibble), numbered 0-8 on the full-resolution",
        "/// face and 9-C on the half-resolution one. High byte: reuse data (unused).",
        "#[rustfmt::skip]",
        "pub const TRANSITION_VERTEX_DATA: [&[u16]; 512] = [",
    ]
    for v in vertex:
        lines.append(f"    &[{', '.join(f'0x{x:04X}' for x in v)}],")
    lines += ["];", ""]
    open(out, "w").write("\n".join(lines))


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
