"""The files: a texture saved under a name, whole or not at all, and
one material's line in materials.yaml. `terrain` is the folder assets/textures/terrain.
"""

import os
import re
import shutil

from .picture import Wrong

# As src/render/terrain/materials.rs has them.
MATERIALS = ["grass", "dirt", "sand", "stone", "deep_stone", "snow", "gravel", "moss"]
# Windows keeps these for itself.
RESERVED = re.compile(r"(con|prn|aux|nul|com\d|lpt\d)", re.I)


def good_name(name):
    return bool(re.fullmatch(r"[A-Za-z0-9_-]+", name)) and not RESERVED.fullmatch(name)


def save(terrain, before, name, colour, height):
    """Makes the folder `name` with both pictures. One that is there already is moved into
    `before` whole and never deleted; gives where it is then, or None."""
    folder, new = terrain / name, terrain / f".{name}.new"
    shutil.rmtree(new, ignore_errors=True)
    kept = None
    try:
        new.mkdir()
        colour.save(new / "colour.png", optimize=True)
        height.save(new / "height.png", optimize=True)
        if folder.exists():
            before.mkdir(parents=True, exist_ok=True)
            kept = next(p for p in (before / f"{name}-{n}" for n in range(1, 10**6)) if not p.exists())
            os.rename(folder, kept)
        os.rename(new, folder)
    except BaseException:  # Ctrl-C too
        if kept and kept.exists() and not folder.exists():
            os.rename(kept, folder)
        raise
    finally:
        shutil.rmtree(new, ignore_errors=True)
    return kept


def with_material(listed, material, folder, units):
    """materials.yaml's text with one material's folder and units, all else as it was."""
    line = re.compile(rf"^{material}[ \t]*:(?P<value>[^#\r\n]*?)(?=[ \t]*(?:#[^\r\n]*)?\r?$)", re.M)
    found = line.search(listed)
    short = f"{material}: {folder}, {units:g}"
    if not found:
        return listed + ("" if not listed or listed.endswith("\n") else "\n") + short + "\n"
    if "{" in found["value"]:  # a table between braces
        start = found.start("value")
        end = listed.find("}", start) + 1
        if not end:
            raise Wrong(f"materials.yaml: the table of {material} has no end. Put this in it:  {short}")
        return listed[:start] + in_table(listed[start:end], folder, units, "{", ", ") + listed[end:]
    if not found["value"].strip():  # a table or a list in the lines under it
        body = re.compile(r"[^\n]*\n((?:[ \t]+[^\n]*(?:\n|$)|-[ \t][^\n]*(?:\n|$)|[ \t]*(?:#[^\n]*)?\r?\n)*)").match(listed, found.start())
        first = body and re.search(r"^([ \t]*)([^\s#])", body[1], re.M)
        if first and first[2] == "-":
            return listed[: found.start()] + short + "\n" + listed[body.end(1) :]
        if first:
            table = in_table(body[1], folder, units, "", "\r\n" if "\r\n" in body[0] else "\n", first[1])
            return listed[: body.start(1)] + table + listed[body.end(1) :]
    return listed[: found.start()] + short + listed[found.end() :]


def in_table(table, folder, units, opened, between, indent=" "):
    """A material's table with these two values, put at its start where it has none."""
    for name, value in (("units", f"{units:g}"), ("texture", folder)):
        there = re.compile(rf"""((?:^|[{{,])[ \t]*{name}[ \t]*:[ \t]*)(?:"[^"\r\n]*"|'[^'\r\n]*'|[^,}}#\r\n]*?)(?=[ \t]*(?:[,}}#\r\n]|$))""", re.M)
        if there.search(table):
            table = there.sub(lambda m: m[1] + value, table, count=1)
        else:
            at = table.index(opened) + len(opened)
            table = f"{table[:at]}{indent}{name}: {value}{between}{table[at:].lstrip(' ') if opened else table[at:]}"
    return table


def use(terrain, material, folder, units):
    listing = terrain / "materials.yaml"
    new = listing.with_name("materials.yaml.new")
    try:
        listed = listing.read_bytes().decode()
    except UnicodeDecodeError:
        raise Wrong(f"{listing} isn't UTF-8 text. Save it as UTF-8 in your editor, then put this in it:  {material}: {folder}, {units:g}") from None
    try:
        new.write_bytes(with_material(listed, material, folder, units).encode())
        os.replace(new, listing)
    finally:
        new.unlink(missing_ok=True)
