# Regions: large-scale variety in the generator

Status: **built** (`world/generator.rs` `raw_shape`, save v8).

## The problem

From the ground the world varied well, but at the scale of a journey it
didn't. A 48 km map (`world_map -- map.ppm 3000 16`) showed the same mix
everywhere: sea inlets, grass and rock blobs a kilometre or two across,
evenly spread. Cut into 4 km tiles, every tile was alike: water 22 % ± 7,
rock 26 % ± 4, mean height 49 ± 6. Every height term had one scale, at most
2.6 km (the continent noise), and nothing larger said "here are plains,
there a range".

The art direction asks for Breath of the Wild's vastness: regions you
cross, each with a character, and landmarks seen from far.

## Design

The fields that are already there stay. Their *weights* now come from
slow regional fields, so the generator stays a pure function of position.
The window's surroundings are kept as they were (`near`, `around`), so the
start (its lake, valley, spring and the tests built on them) doesn't move.

1. **Continents and oceans.** The continent noise is sampled at 9 km
   instead of 2.6, with more octaves: oceans and land masses tens of km
   across, with coasts still detailed.
2. **Mountain ranges.** Mountains follow ridged noise at 6 km
   (`range`), which makes long, connected chains rather than evenly
   scattered massifs. The old massif noise only shapes peaks *along* a
   range, plus rare lone massifs.
3. **Regional character** (`wild`, at 7 km): from low, gentle plains (low
   hills, few lone massifs) to rough uplands (higher, steeper hills).
4. **Mesa country** (`mesas`, at 4 km): terraced mesas only in their own
   regions, not dotted everywhere.

## Measure

The same 4 km tiles, as a spread across them (standard deviation): the
goal is that water, rock and height all vary several times more between
tiles than before, while the start and the tests stay as they are.

## Result

`world_map` over 4 km tiles (spread across tiles, standard deviation):

| | before | after |
|---|---|---|
| water | 0.22 ± 0.07 | ± 0.20 |
| rock | 0.26 ± 0.04 | ± 0.12 |
| mean height | 49 ± 6.4 | ± 16.0 |

From high up the world now shows coasts, open plains and long ranges; the
start (lake, valley, massifs) is as it was. A level-0 node still generates
in about 8 ms, and the whole first view in 0.42 s.

Test changes: lakes are as dense as before within 2 km of the start (the
lake district only thins them further out); the skirt test needs 500
crossing rays, not 1000, since the seam it finds is now on gentler ground;
the window-on-a-lake and window-on-a-river tests search for a suitable
lake or river point instead of taking the first.

## Costs

- Saves are laid over the generator, so v7 saves load into a different
  world: `VERSION` goes to 8 (older saves are refused and moved aside).
- A few more noise samples per column (`shape` is called per column, not
  per sample).
