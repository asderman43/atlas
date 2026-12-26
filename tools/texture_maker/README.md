# Texture maker

Makes a texture for the terrain out of a picture of rock or ground. It cuts a square from the
picture, paints over cracks and stains, makes the edges meet so that it can lie side by side
with itself, shows you the result, and saves it only if you say yes.

## Start it

You need [uv](https://docs.astral.sh/uv/). In the repository's folder:

    uv run --project tools texture_maker

or, in `tools/`, `uv run texture_maker`. The first start fetches what it needs into `tools/.venv`.
You can put the picture behind it: `uv run texture_maker C:\Users\me\Downloads\rock.jpg`.

It asks, and Enter takes the answer in [brackets]:

1. **Picture**: type the path, or drag the file into the terminal. PNG or JPG.
2. **Height picture**: a grey one, white is high. It offers the one that belongs to yours
   (`rock_diff.jpg`, `rock_disp.png`). None is fine: then bright counts as high.
3. **Find a calm spot for you?** Yes: it looks for few cracks and an even tone. No: type how far
   from the left and from the top the square's corner lies, in pixels.
4. **Soften cracks and stains?**, **Make the edges meet?**, **Darker and cooler?**
5. A window shows your picture with the square, the texture, and nine copies side by side.
   **OK?** No: nothing is saved, and you can try again; your answers are remembered, and yes to
   "another calm spot" goes to the next one.
6. **Name**: letters, digits, `_` and `-`. A name that exists is replaced only if you say so, and
   the old one is moved to `data/textures-before/`, not deleted.
7. **Use it for a material now?** Yes changes that material's line in
   `assets/textures/terrain/materials.yaml` and nothing else in it.

Ctrl-C stops it at any time; nothing is left half-saved.

## The settings: `texture_maker.yaml`

Read at every start.

| Line | What it means |
|---|---|
| `square` | how large a square is cut, in pixels of your picture. Larger: more rock, but smaller in the game |
| `resolution` | how large the finished texture is, in pixels. The game uses 1024 at most |
| `units` | how much of the world one copy covers (a tree is about 8 tall). Larger: fewer repeats, blurrier up close |
| `soften` | how strongly cracks are painted over when you say yes, 0.1 to 1 |
| `darker`, `cooler` | how much of each when you say yes to that, 0 to 1 |
| `picture`, `height` | a picture you use often, so that Enter is enough (they start switched off, with a `#`) |

## Example: the stone the game has now

The game's `marble` and `marble_deep` are changed copies of parts of "Marble Cliff 05" by Amal Kumar, from
[Poly Haven](https://polyhaven.com/a/marble_cliff_05), [CC0](https://polyhaven.com/license). They were made with
the settings as they are, from its 4096×4096 picture (not in the repository):

    uv run --project tools texture_maker marble_cliff_05_diff_4k.jpg

- `marble`: Enter for the picture and the height it finds, Enter for a calm spot (it finds
  1664, 64), Enter for cracks, edges and not darker. OK: `y`, name `marble`, use it: `y`, `stone`.
- `marble_deep`: the same, but `n` to the calm spot, then `0` and `1024`, and `y` to darker and
  cooler. Name `marble_deep`, used for `deep_stone`.

The same picture, place and settings always give the same files.

## For whoever changes it

`app.py` the questions and the way through, `picture.py` the picture work, `window.py` the window
(a process of its own), `files.py` saving. Tests in `tests/`, without a window:
`uv run --project tools python -m unittest discover -s tools`.
