> **Removed 2026-12-12** at the user's request. The day-night cycle no longer exist in the game; the code is at tag `before-sky-weather-removal`. This note describes it as it was.

# Day and night

Built 2026-12-06 (the user's goal: "more fun, more Minecraft").

`render/sky/daylight.rs`. `DayCycle.t` runs 0..1 over `DAY_SECS` (1200 s, as
in Minecraft): 0 sunrise, ¼ noon, ½ sunset, ¾ midnight. The HUD shows it as
a clock (0 = 06:00). **N** held runs it 60× as fast. The world starts at
`START` (0.12, mid-morning, within 18° of the old fixed sun, with the same
ambient and fog). Saves keep the time (v13). Screenshot runs hold the time
still so runs compare; `ATLAS_TIME=t` picks it (and overrides a save).

`light_at(t)` gives everything at once, and `run_day` hands it out:

- **Sun and moon**: the sun's path leans `TILT` (0.45 rad) off overhead.
  Below the horizon the one `DirectionalLight` (marked `Sun`) becomes the
  moon, opposite the sun, bluish, 350 lux at most. Both fade to 0 at the
  horizon, so the hand-over doesn't show (`the_light_never_jumps`).
  The sun is warm when low.
- **Ambient**: 900 → 80. **Hemisphere fill** (`terrain.wgsl`, binding 105):
  strength 1 → 0.06, tinted blue at night.
- **Fog** (`DayFog`, which `cave_light` blends to the cave fog, now
  comparing the colour too): day blue → night `NIGHT_FOG`, warm at dusk.
- **Sky** (`sky.wgsl`): horizon = fog, the zenith darkens; `sun.w` = night
  shows twinkling stars and draws the disc as the moon; `zenith.w` = dusk
  warms the clouds. At night the clouds go dark (3 % lit).
- **Lantern**: lit at night anywhere (70 %), as well as underground.
  Torches matter at night.

The light moves every frame. Materials are touched only when the light
has visibly changed (`close`), so a 20-minute day costs a few updates a
second.

## Shooting stars and rainbows

Added 2026-12-06, in `sky.wgsl` alone. Shooting stars: time is cut into 6 s
slots; in 45% of them (hashed by slot) one streaks for 0.7–1.1 s from a hashed
point 20–50° up, across and down along a great circle, a short bright tail,
faded in and out, by night only and under the clouds. Rainbows: `sky.extra.x`,
set by `run_day` from `daylight::rainbow(rain, target, falls)`: only while a
shower clears (target below the rain), strongest as the rain falls through
0.15–0.3, none after snow, times the day; drawn 40–42.4° round the antisolar
point, red outside, faded toward the horizon, under the clouds.
`ATLAS_WEATHER=clearing` starts with a shower ending (rain 0.3), to see
one: e.g. `ATLAS_TIME=0.06 ATLAS_WEATHER=clearing
ATLAS_SCREENSHOT_SECS=1.5 ATLAS_VIEW=60,60,200,160,75,100`.
