# Sound

Built 2026-12-06 (the goal "more Minecraft": the world was silent). Every
sound is synthesised; there are no sound files.

## Shape

`src/voxel_terrain/sound.rs`. One endless mono source (`Synth`, 44.1 kHz) is
registered as a Bevy audio source (`Ambience`, `add_audio_source`) and played
once, looped. The game talks to it through `Shared`:

- **Levels** (atomics, 0..1), set once a frame by `set_ambience`; the synth
  eases them over about half a second, so they never click.
- **A queue of one-shots** (`Sfx::play`), drained by the synth with
  `try_lock` every 256 samples (never blocking the audio thread). `Sfx::held`
  throttles held actions to one sound per 0.22 s.
- **Muted** (M; off in screenshot and fly runs unless `BEVY_VERSE_SOUND=1`,
  `BEVY_VERSE_SOUND=0` anywhere). Muted, the queue takes nothing and the synth
  outputs zero.

## Layers

| Layer | Sound | Level |
|---|---|---|
| Rain | white noise between two low-passes (hiss), plus drop clicks | `weather.shown()` × (1 − snow) × outside |
| Wind | brown noise, low-passed, in slow random gusts that brighten it | 0.12 + 0.55 by height (60–400) + 0.35 × falling weather, × outside |
| Birds | calls of 1–6 swept sine chirps, 2.4–4.6 kHz | day × calm × outside, not in snow, fading out above 200–450 |
| Crickets | two, chirps of three pulses at 4.4 and 4.9 kHz | night × calm × outside, not in snow, fading above 150–350 |
| Drips | a rising plink and two echoes | underground (`Underground::eye`) |

Outside is `1 − Underground::eye`. Loudness was balanced by RMS at full level
(rain and wind about 0.075, birds 0.016, crickets 0.007, drips 0.005; the
calls are sparse, their peaks 0.06–0.1).

## One-shots

A voice is a swept sine plus filtered noise under one envelope (a hit: fast
attack, exponential decay; or a bump: half a sine), optionally gated into
grains (crunch) or repeated (calls):

- steps every 1.7 units walked (`footsteps`, from the character's velocity),
  by the material underfoot: soft (grass, dirt, moss), hard (stone), crunch
  (sand, gravel), snow; strokes when swimming, a splash on falling in;
- dig (low thud), build (thunk), pour (hiss), held at most every 0.22 s;
- torch (a soft whump, placed or taken), felling (a cracking thud);
- thunder 1–4 s after each lightning strike (`thunder`, from `Weather::bolts`):
  a deep rumble of low-passed noise, crackling at first;
- animal calls (`animal_calls`: each animal about every 20 s, within 45 units,
  quieter with distance): a cow's falling low, a sheep's wavering bleat
  (tremolo 7 Hz), a pig's grunts; sine plus second and third harmonics.

At most 24 voices play; the output goes through `tanh`. With the eye under
water (`Layer::Under`, from the field at the camera) the mix is low-passed:
only the low end gets through.

## Not in this

No spatial sound (everything is at the listener), no music.
