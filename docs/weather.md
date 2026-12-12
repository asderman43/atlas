> **Removed 2026-12-12** at the user's request. Weather and fireflies no longer exist in the game; the code is at tag `before-sky-weather-removal`. This note describes it as it was.

# Weather

Built 2026-12-06 (the user's goal: "more fun, more Minecraft").

`render/sky/weather.rs` `Weather`: spells of rain come and go on real time.
Clear spells last 5–12 minutes, rain 2–5 minutes at strength 0.6–1, and
the first rain comes 4–8 minutes in. A spell eases in and out at 0.08 a
second. What falls depends on where the camera is:
- **Snow** in tundra (`tundra > 0.5`), or above the snow line less 20.
- **Nothing** in deserts (the drops are scaled by `1 − desert`).
- **Nothing** underground (scaled by `1 − Underground.eye`).

Screenshot runs hold the weather clear. `ATLAS_WEATHER=rain|clear|0.7`
holds it at that strength. The weather is not saved.

**Drops** (`precip.wgsl`): one mesh of 7000 quads whose positions are
seeds in [0, 1)³. The vertex stage makes them fall (rain 17/s with a slant,
snow 1.7/s swaying), wraps them into a 44-unit box round the camera, and
turns rain into thin camera-facing streaks and snow into round billboard
flakes. Of the drops, the share drawn is the strength; the rest are sent to
w = 0 and clipped. They fade toward the box's edge and within 2–5 units of
the eye. `MaterialPlugin` has no prepass and no shadows.

**Light** (`daylight::light_at(t, rain)`):
- the sun at 20 %, the ambient at 60 % and the fill at 55 %;
- the fog greys (`RAIN_FOG`) and closes in to 30–900;
- the zenith turns to the fog;
- stars and dusk are hidden.

The sky's `horizon.w` (overcast) spreads the cloud cover and greys it, and
dims the sun disc. A clear sky is exactly the light it was before.

## Fireflies

`render/sky/fireflies.rs` + `fireflies.wgsl`, built 2026-12-06. On calm nights in
temperate land (savanna at half; none in deserts, tundra, rain or caves), 128
flies blink over the grass within 30 units of the camera. The CPU keeps one
anchor per fly: a raycast down the window's samples at a random column round
the camera, kept if the solid sample under the hit is grass and the field is
dry there, lifted 0.5–1.9 units; anchors that fall behind are moved ahead, six
a frame. The anchors go to the shader as a uniform array (rewritten only when
one moves: `Assets::get_mut` marks a material changed, so it is called only
then; `run_weather` does the same now). The shader drifts each fly a metre or
two round its anchor, blinks it (lit about 40% of a 2–4 s period) and draws a
small hot core in a wide halo, added onto the scene (`AlphaMode::Add`). They
light nothing. Outside the window (the camera beyond it) there are none.

## Wet ground

`Weather::wet` soaks toward the rain falling (not snow) in about half a
minute and dries over two; `run_weather` hands it to the terrain material
(binding 106, `weather.x`, only when it changed by a hundredth).
`terrain.wgsl` darkens what is open to the sky (vertex sky light near full:
nothing under overhangs or in caves) by up to 30% and lowers its roughness
to 0.35, walls half as much as floors. `ATLAS_WEATHER=rain` starts wet.

## Lying snow

`Weather::cover` settles toward the snow falling (shown × snow × falls) over
about a minute and melts over four; `Weather::line` is the snow line at the
eye less 20 (`BASE_LEVEL` less 20 in tundra). `run_weather` hands both to the
terrain (`weather.y`, `weather.z`) and the trees (`wind.z`, `wind.w`), only
when they change. Above the line, `terrain.wgsl` lays `SNOW_COVER` on open
ground facing up (normal y 0.5–0.8), in patches (two noise octaves) that grow
with the cover, rough and not wet; `trees.wgsl` frosts faces turned up (up
to 65%), not the glowing mushrooms, and thins the grass out by dither (every
pass) as the cover deepens. `ATLAS_WEATHER=1` somewhere cold starts
snowed over. Far tree cards stay green.

## Thunderstorms

In heavy rain (shown rain × not snow over 0.7), lightning strikes every
8–33 s (`run_weather`; never while the weather is held, so screenshot runs
stay still). A strike sets `Weather::flash` to 1, fading at e^(−8t), with a
0.7 flicker 0.12 s later, and counts `Weather::bolts`. `run_day` adds the
flash to the ambient (+4000 at full, its colour toward white) and brightens the sky's horizon and
zenith every frame of it, then hands the light over afresh. Caves stay dark:
the terrain's ambient is scaled by sky light. `sound.rs` `thunder` hears each
new bolt and rumbles 1–4 s later (deep low-passed noise, crackling at first),
quieter the later and underground.
