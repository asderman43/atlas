# Your own terrain textures

Each material has a folder here: `grass`, `dirt`, `sand`, `stone`, `deep_stone`, `snow`, `gravel`, `moss`.
Put files in it with these names, start the game, and they are used.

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

The pictures here now are drawn by the game's own code: `cargo run --release --example make_textures`
**writes over them**, yours too.
