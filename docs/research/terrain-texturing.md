---
status: current
updated: 2026-12-26
code: [assets/shaders/terrain, src/render/terrain, tools/texture_maker]
---

# What the terrain's texturing costs

**Question:** can it be 100 times faster, with textures from files and little memory?

**Answer:** in these views it takes some 15 to 40 times less GPU time than the triplanar blend
before it, and the whole pass 7 to 14 times less (before the sides were blended, which
took back 0.1 to 0.2 ms). By the estimate below, about 40 to 110 times is
the most there is with this vertex format, for a picture without borders, grass tint or ores.

**How far to trust this.** GTX 1060 6 GB, driver 581.57, Vulkan, 1920×1080, still views, clock
1.92 to 1.95 GHz. Nearly all are **single runs**. The old shader's times are averages, the later ones
the least of 120 frames, which flatters the later ones a little. Runs of the same build agreed to
about 1% on some days; on another, one view (V1) differed by 14%. Other builds often ran beside.
Not measured: flights, frame times' worst cases, the process's RAM, other cards.

## Main opaque pass, ms

| View | Old | Old, one flat colour | New (97b03fe) | New, one flat colour |
|---|---|---|---|---|
| far | 10.02 | 0.78 | 0.83 | 0.61 |
| rock | 6.59 | 0.75 | 0.70 | 0.42 |
| grass | 5.85 | 0.82 | 0.85 | 0.51 |
| cave | 5.67 | 0.58 | 0.37 | 0.20 |

Texturing is the pass less the same with one flat colour: 9.2 to 0.22 ms (far), 5.8 to 0.28 (rock),
5.0 to 0.34 (grass), 5.1 to 0.17 (cave).

## Where the time went, and the floor

- One texture sample of one material: 0.02 ms or less. The old shader's cost was in its many samples
  and in noise worked out per pixel.
- Noise into small maps: rock 1.19 to 0.71, far 1.76 to 1.00.
- **Vertex outputs:** from 11 numbers to 12 cost about 0.1 ms (far 0.79 to 0.88).
- Without the border blend: far 0.92 to 0.74, before that was limited to 150 units.
- The floor: with the weights read and one sample of the right material, and nothing else, the pass
  took 0.09 ms (far, rock) to 0.13 (grass) more than flat colour. That is what "the most there is" rests on.

Tried and dropped (1 to 4%): cheaper hash, trimmed arithmetic, position rebuilt from depth.

## Stone from a photo, in patches (2026-12-26)

One session, the machine quiet, one run each:

| View | Before | New picture | And in shifted patches |
|---|---|---|---|
| rock | 0.707 | 0.686 | 0.757 |
| V1, a mountainside | 1.090 | 1.017 | 1.136, 1.101 |
| grass, hills | | | 0.887, 0.722 |

The picture costs nothing that shows; the patches 0.07 to 0.12 ms. A second run of rock in patches
is left out: the card had clocked down to 0.9 GHz.

The two values for V1 and the 0.757 are of slightly different stone pictures (512² and 1024²).

## Two sides blended (2026-12-26)

The cracked slabs (32 units), on which a bad blend shows most. One session, the machine quiet, one
run each, the least of 120 frames, the same program with the old and the new shader:

| View | Hard edges | Blended, band 0.15 |
|---|---|---|
| near rock | 0.763 | 0.887; with marble 0.861 |
| V1, a mountainside | 1.093 | 1.284 |
| grass, rock from above | 0.895 | 1.079 |
| a wall at 45 degrees, close | 0.414 | 0.547 |

- So 0.1 to 0.2 ms. Views with many small triangles pay as much as the near rock, though little there is
  blended: the two further vertex outputs, by the look of it; not measured apart. The wall's 0.547 was
  at 1.885 GHz, the 0.414 at 1.949.
- Near rock, grass and wall ran a test copy of the shader that could switch bands; V1 and marble the real one.
- A first try without leaving out sides the face hardly shows smeared the top's texture down upright
  facets near the camera. With it, a few facets at sharp creases keep a hard edge.
- A band of 0.35 instead of 0.15 fades the cracks over large parts of a wall. No better anywhere.
- The wall at 45 degrees is mostly band. Slabs stay whole; some cracks end early or run double.

## Packing (BC7)

`bc7.rs` has one line of colours and height a block. A photo's height has little to do with its
colour, and as the height counted in full, colours came out as squares. Counted at 0.02, the mean colour
error (of 255) went from 2.28 to 1.57 in `marble`, 2.53 to 1.09 in `stone`, 1.93 to 1.07 in `grass`; the
height's rose from 4 to 9, 11 to 14 and 4 to 9. It only decides which material shows at a border.
Measured by packing and unpacking the files, not seen in the game.

## Memory and loading

By arithmetic, not measured: 12.85 MB of video memory (array 11.19, climate 1.05, broad noise
0.35, badlands 0.26), 4.5 MB with `--texture-quality low`, whatever files are used; 1.2 MB before.
The copies in RAM are dropped once uploaded. The array is read from its cache in 7 to 8 ms beside the
world's build; the first start after a change makes it, about 1.5 s (4.2 once, with builds running).
