# Your own terrain textures

The materials are `grass`, `dirt`, `sand`, `stone`, `deep_stone`, `snow`, `gravel` and `moss`. `materials.yaml`
says which folder here each one takes its files from. Put files in that folder with these names, start
the game, and they are used.

| File | What | Needed |
|---|---|---|
| `colour.png` | the colours, as painted | yes |
| `height.png` | grey: white stands high, black lies low. Decides which material shows where two meet | no: taken from how bright the colour is |
| `normal.png` | a normal map, "OpenGL" kind (`NormalGL`). Its light and shade are drawn into the colour | no |

- **Format:** PNG or JPG (`colour.jpg`), 8 bits a channel is enough. `color` works for `colour`.
- **Size:** square, best 1024×1024. Any other size is brought to that, so a larger one gains nothing
  and the graphics card's memory stays the same.
- **Tiling:** the right edge must go on at the left, and the bottom at the top.
- **How large it is in the world:** the number in `materials.yaml`, in units, for one copy. A photo of 2 m
  of ground looks right at about 4.
- **Roughness** files aren't read: the game has no light yet. Leave them here if you like.

A file that is missing or can't be read is said in the log, and that material is drawn as the code makes it.
The first start after a change takes about a second longer; the result is kept in `data/cache/`.

## From a photo

The texture maker makes these files from a picture of rock or ground, by questions, and shows you the
result before it saves anything: `uv run --project tools texture_maker` (`tools/texture_maker/README.md`,
with an example). It saves under a name of your own and can set `materials.yaml` for you.

Rock (`stone`, `deep_stone`) is laid in the game as patches, each showing another part of the texture, so
that copies don't line up. Any texture that tiles will do.

## Where the pictures here are from

- `*_painted`, what every material but `stone` uses now: drawn by the graphics work's own scripts
  (`tools/art_textures` on `experiment/ps2-look`), at 32 units a copy.
- `stone_photo`, what `stone` uses now: the colour of Poly Haven's "Rock Face 03"
  ([page](https://polyhaven.com/a/rock_face_03), CC0), only recoloured grey.
- `marble`, `marble_deep`: changed copies of parts of "Marble Cliff 05" by Amal Kumar, from
  [Poly Haven](https://polyhaven.com/a/marble_cliff_05), [CC0](https://polyhaven.com/license), made with the
  texture maker. `marble` and `marble_deep` are no longer in the list.
- The others are drawn by the game's own code: `cargo run --release --example make_textures`
  **writes over them**, yours too, but not over a folder with a name of its own. `stone` and
  `deep_stone`, the cracked slabs, are still there: set `stone: stone, 32` in `materials.yaml` for them.
