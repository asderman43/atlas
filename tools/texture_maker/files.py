"""The files: a texture saved under a name, whole or not at all, and
one material's line in materials.yaml. `terrain` is the folder assets/textures/terrain.
"""

import os
import re
import shutil

from .picture import Wrong

# As src/render/terrain/sources.rs has them.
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
    line = re.compile(rf"^{material}[ \t]*:[^#\r\n]*?(?=[ \t]*(?:#[^\r\n]*)?\r?$)", re.M)
    value = f"{material}: {folder}, {units:g}"
    if line.search(listed):
        return line.sub(lambda _: value, listed, count=1)
    return listed + ("" if not listed or listed.endswith("\n") else "\n") + value + "\n"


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
