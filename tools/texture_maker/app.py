"""Makes a terrain texture out of a picture of ground or rock, by questions.

    uv run --project tools texture_maker [picture]     from the repository's root
    uv run texture_maker [picture]                     from tools/

It asks which picture, where to cut the square, and what to do to it, shows the result
in a window, and saves it under a name you give if you say yes. The sizes are in
texture_maker.yaml beside it. Enter takes the answer in [brackets]; Ctrl-C stops, and
nothing is left half-saved.

The way through and the questions are here; picture.py does the picture work, window.py
shows it, files.py saves. README.md beside it says how to use it.
"""

import contextlib
import re
import shlex
import subprocess
import sys
import tempfile
from pathlib import Path

import yaml
from PIL import Image, ImageDraw

from . import files
from . import picture as work

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
# Each number in texture_maker.yaml: its kind and what is allowed.
NUMBERS = {"square": (int, work.LEAST, 16384), "resolution": (int, 64, 2048), "units": (float, 0.5, 1024), "soften": (float, 0.1, 1), "darker": (float, 0, 1), "cooler": (float, 0, 1)}
PATHS = ("picture", "height")


# --- Settings ----------------------------------------------------------------

def read_settings(path):
    """texture_maker.yaml, every number in it checked."""
    try:
        read = yaml.safe_load(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, yaml.YAMLError) as e:
        raise work.Wrong(f"{path}: {e}") from e
    if not isinstance(read, dict):
        raise work.Wrong(f"{path}: expected lines such as  square: 1536")
    if strange := [str(k) for k in read if k not in NUMBERS and k not in PATHS]:
        raise work.Wrong(f"{path}: no setting is called {', '.join(strange)}; there are {', '.join([*NUMBERS, *PATHS])}")
    out = {}
    for key, (kind, least, most) in NUMBERS.items():
        value = read.get(key)
        right = isinstance(value, (int, kind)) and not isinstance(value, bool) and least <= value <= most
        if not right:
            what = "a whole number" if kind is int else "a number"
            raise work.Wrong(f"{path}, {key}: expected {what} from {least} to {most}, found {'nothing' if value is None else value}")
        out[key] = kind(value)
    for key in PATHS:
        if not isinstance(read.get(key), (str, type(None))):
            raise work.Wrong(f"{path}, {key}: expected the path of a picture, found {read[key]}")
        out[key] = read.get(key)
    return out


# --- Questions ---------------------------------------------------------------

def yes(question, default):
    while True:
        said = input(f"{question} [{'Y/n' if default else 'y/N'}] ").strip().lower()
        if said in ("", "y", "yes", "n", "no"):
            return said[0] == "y" if said else default
        print("  y for yes, n for no.")


def number(question, most, default):
    while True:
        said = input(f"{question}, 0 to {most} [{default}]: ").strip()
        if not said:
            return default
        if re.fullmatch(r"[0-9]+", said) and int(said) <= most:
            return int(said)
        print(f"  {said} is outside: a whole number from 0 to {most}, please.")


def path_from(said):
    """A path as typed, pasted in quotes or dragged into the terminal."""
    said = said.strip().removeprefix("& ").strip()
    if len(said) > 1 and said[0] == said[-1] and said[0] in "'\"":
        return Path(said[1:-1])
    if "\\ " in said and not Path(said).exists():  # as other systems' terminals write spaces
        with contextlib.suppress(ValueError):
            return Path(shlex.split(said)[0])
    return Path(said).expanduser()


def ask_picture(question, default, opens, optional=False):
    """Asks until `opens` can read the file. `optional`: `-` is none, and so is no default."""
    while True:
        said = input(f"{question}{f' [{default}]' if default else ''}: ").strip() or str(default or "")
        if optional and said in ("", "-"):
            return None
        if said:
            try:
                return path_from(said), opens(path_from(said))
            except work.Wrong as e:
                print(f"  {e}")
        else:
            print("  Type a path, or drag the file into this window.")


def height_beside(colour):
    """The height picture that belongs to a colour, by their names: rock_diff.jpg, rock_disp.png."""
    colours, heights = "diff diffuse color colour col albedo basecolor".split(), "disp displacement height".split()

    def words(path):
        return re.split(r"[ _.-]+", path.stem.lower())

    mine = words(colour)
    wanted = [mine[:i] + [h] + mine[i + 1:] for i, w in enumerate(mine) if w in colours for h in heights]
    return next((p for p in sorted(colour.parent.iterdir()) if p.suffix.lower() in (".png", ".jpg", ".jpeg") and words(p) in wanted), None)


# --- The window --------------------------------------------------------------

def views(colour, texture, corner, side, into):
    """What the window shows, as files with words: where the square is, the result, 3×3 of it."""
    marked = colour.convert("RGB")
    scale = 900 / max(marked.size)
    marked = marked.resize((round(marked.width * scale), round(marked.height * scale)), Image.Resampling.BILINEAR)
    box = [round(v * scale) for v in (*corner, corner[0] + side, corner[1] + side)]
    draw = ImageDraw.Draw(marked)
    draw.rectangle(box, outline="black", width=9)
    draw.rectangle([box[0] + 3, box[1] + 3, box[2] - 3, box[3] - 3], outline="yellow", width=3)
    copy, tiled = texture.resize((300, 300), Image.Resampling.BILINEAR), Image.new("RGB", (900, 900))
    for i in range(9):
        tiled.paste(copy, (i % 3 * 300, i // 3 * 300))
    out = []
    for name, picture, words in [("picture", marked, "Your picture, and the square cut from it"), ("texture", texture, "The texture"), ("tiled", tiled, "The texture three by three: does it repeat?")]:
        picture.save(into / f"{name}.png")
        out.append(f"{into / name}.png={words}")
    return out


@contextlib.contextmanager
def window(pictures):
    """Open while the block runs. The terminal can be used meanwhile."""
    shown = subprocess.Popen([sys.executable, "-m", "texture_maker.window", *pictures], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    try:
        if shown.stdout.readline().strip() != "shown":
            print(f"  The window can't be opened. Look at the pictures in {Path(pictures[0]).parent} instead.")
        yield
    finally:
        with contextlib.suppress(OSError):
            shown.stdin.close()
        try:
            shown.wait(5)
        except subprocess.TimeoutExpired:
            shown.kill()
            shown.wait()
        shown.stdout.close()


# --- The way through -----------------------------------------------------------

def ask_name(terrain):
    """A name for the folder, or None to leave it."""
    while True:
        name = input("Name to save it as (Enter alone: don't save): ").strip()
        if not name:
            return None
        if not files.good_name(name):
            print("  Letters without accents, digits, _ and - only, such as marble_2.")
        elif not (terrain / name).exists() or yes(f"There is a texture called {name} already. Replace it?", False):
            return name


def ask_material(terrain, name, units):
    if not yes("Use it for a material now?", False):
        print(f"To use it later, put this in {terrain / 'materials.yaml'}:  stone: {name}, {units:g}")
        return
    while (material := input(f"Which one ({', '.join(files.MATERIALS)})? ").strip()) not in files.MATERIALS:
        print("  One of those names, please.")
    files.use(terrain, material, name, units)
    print(f"{material} is now {name}, {units:g} units a copy. Start the game to see it.")


def session(settings, picture, root):
    """All the questions. Gives the name it saved, or None."""
    terrain = root / "assets/textures/terrain"
    path, colour = ask_picture("Picture", picture or settings["picture"], work.open_picture)
    largest = work.largest(colour)
    side = min(settings["square"], largest)
    if side < settings["square"]:
        print(f"  A square of {settings['square']} doesn't fit in {colour.width}x{colour.height}; {side} is taken.")
    beside = settings["height"] if settings["height"] and not picture else height_beside(path)
    found = ask_picture("Height picture (- for none)" if beside else "Height picture (Enter: none)", beside, lambda p: work.open_height(p, colour), optional=True)
    height = found[1] if found else None

    right, down = work.room(colour, side)
    calm, soft, meet, dark = True, True, True, False
    corner, places = (0, 0), None
    while True:
        calm = yes("Find another calm spot for you?" if places else "Find a calm spot for you?", calm)
        if calm:
            # The next one each time, round again after the last.
            places = places[1:] + places[:1] if places else work.calmest(colour, side)
            corner = places[0]
            print(f"  The square's upper left corner: {corner[0]}, {corner[1]}")
        else:
            corner = number("  Corner, from the left", right, corner[0]), number("  Corner, from the top", down, corner[1])
        soft = yes("Soften cracks and stains?", soft)
        meet = yes("Make the edges meet, so that it tiles?", meet)
        dark = yes("Darker and cooler?", dark)
        recipe = work.Recipe(settings["resolution"], settings["soften"] if soft else 0.0, meet, *((settings["darker"], settings["cooler"]) if dark else (0.0, 0.0)))
        print("Working ...", flush=True)
        texture, tall = work.make(colour, height, corner, side, recipe)
        with tempfile.TemporaryDirectory() as held, window(views(colour, texture, corner, side, Path(held))):
            name = ask_name(terrain) if yes("Look at the window. OK?", False) else None
        if name:
            kept = files.save(terrain, root / "data/textures-before", name, texture, tall)
            print(f"Saved in {terrain / name}")
            if kept:
                print(f"What was there before: {kept}")
            ask_material(terrain, name, settings["units"])
            return name
        print("Nothing was saved.")
        if not yes("Try again?", True):
            return None


def main():
    if len(sys.argv) > 2 or sys.argv[1:] in (["--help"], ["-h"]):
        sys.exit(__doc__)
    try:
        settings = read_settings(HERE / "texture_maker.yaml")
        print("From texture_maker.yaml: " + ", ".join(f"{k} {settings[k]:g}" for k in NUMBERS))
        session(settings, path_from(sys.argv[1]) if len(sys.argv) > 1 else None, ROOT)
    except (work.Wrong, OSError) as e:
        sys.exit(f"Stopped: {e}")
    except (KeyboardInterrupt, EOFError):
        sys.exit("\nStopped.")

