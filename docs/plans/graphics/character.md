---
status: proposed
updated: 2026-12-26
---

# Graphics: character, camera, character shadow, torch

Part of the [graphics plan](../graphics.md). Sources:
[ps2-look](../../research/ps2-look.md), [vertex-lighting](../../research/vertex-lighting.md).
Agreeing it reverses the character part of
[the removal](../../decisions/2026-12-07-no-character-or-sound.md); sound stays removed.

## What the old code gives back (`c32a1c3^`)

| old | verdict |
|---|---|
| `player.rs`: acceleration on ground and in air, gravity, jump, substeps, slope limit 50 degrees, "straight up off a slope", stop without input, waits for ground, teleport on load | rewrite from it; numbers scale with the character's size |
| `world/collide.rs`: triangle grid from terrain meshes, `resolve_capsule` | drop: meshes are packed and GPU-only now. Collide with the window's samples |
| orbit camera (`bevy_panorbit_camera`) | rebuild, small and our own |
| capsule-and-visor body | nothing: new model and animation |

## Scale

1 unit is about 0.5 m (ps2-look, "Style guide numbers"), so the character is **3.6 units**, not
the old 1.8. Radius 0.6. Walk 6, run 12 units a second, jump 3 units high (all *estimated*, tuned
by play). Cave passages narrower than this block the way: checked in task 1.

## Collision

Pure, in `atlas-world` (`body.rs`), against `Terrain::density_at` (trilinear, solid above
`CROSSING`). `density_at` (and `raycast`) take **window-local** positions: `local = world -
terrain.origin()`. The body keeps world positions and converts at each call. Edits are in the window at once, so what is dug is walkable the same frame, with no
collider to build or store.

- A capsule as 5 spheres along its axis. For each: density and gradient at the centre and the
  rim; push out by the distance `(d - CROSSING) / |grad|` against the radius; four rounds.
- Substeps of at most half the radius. Ground when the push's normal is under 50 degrees.
- Outside the window, or while a load is pending: stand still. The window follows the camera,
  which stays within a few units, so this is only at starts and loads.
- Trunks: upright cylinders from the standing trees (`TerrainLod` tree lists, `Plant::trunk`).
  Bushes, grass and torches are walked through.
- The density surface and the drawn triangles differ inside a cell; the gap is measured (task 2).

## Camera

- Third person: pivot at the shoulders, about 7 behind and 3.5 up, pitch -1.2 to 1.0, wheel 4 to 14.
- A ray from pivot to eye through the window (`Terrain::raycast`, a few rays round it for width)
  pulls the eye in at once and lets it out slowly. Trunks count; leaves don't.
- Tab toggles with noclip (`play/camera.rs`). Scripted runs (`--view`, replay) stay noclip
  unless `--character` is given, so existing pictures and timings don't move.
- Saves: keep `camera: (eye, focus)` with focus at the character's head; no format change.
- E, R and Q still act at the crosshair; reach is measured from the character, and building
  into its capsule is refused.

## The asset

Original design: a lean traveller with a short hooded shoulder cape, patched ochre tunic, rolled
sleeves, pack with bedroll and rope coil, wrapped boots, a torch in the left hand. A readable
outline from behind and chunky painted forms; nothing taken from any game's character.

| part | number (*estimated*) |
|---|---|
| body | 3 500 to 4 500 triangles, one mesh, one material |
| torch | 120 triangles, a separate mesh on the hand bone |
| bones | 28: hips, 3 spine, neck, head, 2 x (clavicle, upper, fore, hand, mitten fingers, thumb), 2 x (thigh, shin, foot, toe), 2 cape |
| weights | at most 2 a vertex |
| texture | one 256² atlas, painted-in shade, under 64 colours, nearest with mips |

Animations: `idle`, `walk`, `run`, `jump`, `fall`, `land`, and `torch_hold` (left arm only,
layered by an `AnimationGraph` mask). Walk and run cross-fade by speed, playback scaled to it so
feet don't slide.

Made by a Python script run headless in the portable Blender 5.3.1 (`tools/character_maker/`,
texture painted by the same script), exported to `assets/models/traveller.glb`. The script is the
source, so a change is a rerun. The Blender MCP server may help to look at it.

## In Bevy 0.16

- `SceneRoot` with `GltfAssetLabel`, `AnimationPlayer` and `AnimationGraph`. On the scene's
  ready event, swap `StandardMaterial` for `CharacterMaterial`.
- `CharacterMaterial`: unlit, our own vertex shader using `bevy_pbr::skinning::skin_model`.
  Leave `specialize` alone so the skinned vertex layout and Bevy's prepass shader stay as they are.
- Per vertex: `ambient × sky + sun × max(N·L, 0) × visible + torch`, multiplied onto the texel
  (0 to 2, as for terrain). `visible` and `sky` are read once a frame for the whole character, at
  its place, from the shadow-height map, the canopy texture and the sky light, and eased over 0.2 s (Halo and Gothic
  took an object's light from the ground under it).
- `NoFrustumCulling` on the skinned meshes (their box is the bind pose).

## Character shadow

**Chosen: a projected silhouette**, as Halo CE did (ps2-look [4][7]).

- A second mesh entity sharing the skeleton, on its own render layer, flat white.
- An orthographic camera along the sun draws it into a 128² `R8` image, about 6 units wide,
  centred on the character. `terrain.wgsl` takes the matrix and the image, four taps a pixel.
- Receivers: terrain, and the near grass and ferns, which would else hide the shadow: they read
  the same image at each vertex. Only within the box and down-sun of the character, fading out by
  12 units. If grass shadows look poor, ask the user.
- Under the torch with no sun (night, cave) the camera looks from the flame straight down
  instead, weaker. In a mountain's shadow the sun's silhouette fades to nothing and a small
  contact dark remains.
- Needs from the lighting plan: the terrain's sun share must reach the fragment shader as its
  own number, or the shadow can only dim the whole light and doubles in shade.

**Alternative: capsule shadows.** 6 to 8 capsules from the bones, tested in `terrain.wgsl`
against the sun ray. No extra pass or camera and soft by nature, but a blobby shape and a per
pixel loop. Take it if the second camera costs over 0.3 ms or fights the render layers.

## Torch at night

- Light: per vertex in our own shaders, one list of up to 8 lights (the carried torch first, then
  the nearest placed `Torches`), `colour × (1 - d²/r²)² × max(N·L, 0)` with a little wrap.
  Carried: radius 16, colour `#ffb060`; placed keep 22. Flicker: the two sines already in
  `light/torches.rs`, ±8%, and the source moved by 0.1 units.
- The terrain's vertex output is full: pass the torches' sum as one number (one colour for all).
- Terrain, trees, grass and the character take the same term (far cards do not). The term is
  built by the [lighting plan](lighting.md)'s task 10. No torch shadows except the character's; light leaks through thin walls (accepted, as now).
- Flame: two crossed upright quads turned to the eye, an 8-frame 32 x 64 cut-out flipbook made by
  our script, unlit, not fogged near; 6 rising spark quads. Placed torches get the same flame in
  place of today's cube. F toggles the carried torch.
- Night itself is a fixed look (dark blue ambient, `#1a1640` haze and clear colour, no sun term),
  chosen at start by an option. No day cycle: it was removed by choice.
- Alternative: per pixel torch light: rounder pools, dearer, less of the period.

## Order of work

Tasks 1 to 5 need nothing from the lighting work. 7 to 10 need the new terrain shader.

| # | task | check |
|---|---|---|
| 1 | Size trial: a 3.6 capsule placeholder, screenshots by trees, cave mouths, a brush hole | pictures; user or PM confirms the height |
| 2 | `atlas-world/body.rs`: capsule against density, movement step | tests: stands on flat, climbs 45 degrees, slides 60, no tunnel at 50 units/s, walks into a dug hole; the same in a moved window; gap to mesh vertices under 0.3 units |
| 3 | Character systems, Tab, `--character` option, save focus, trunks | `cargo test -p atlas`; a replay without `--character` draws the same image (`image_diff`) |
| 4 | Third-person camera with pull-in | test of the boom against a wall; a walk into a cave never shows inside rock |
| 5 | Blender script and `traveller.glb` | script checks triangles, bones, weights, clip names; renders from 4 sides |
| 6 | Load, `CharacterMaterial`, animation graph | screenshots of each clip; frame time with and without |
| 7 | Sun and sky on the character | screenshot in sun, in a mountain's shadow, in a cave |
| 8 | Silhouette shadow, on terrain and near grass | screenshots on flat, slope, step, tall grass; GPU ms; no shadow through a roof |
| 9 | Torch term on the character, the carried torch in the list | night screenshot against `data/graphics-refs/1.png`; 8 torches under 0.4 ms |
| 10 | Flame, sparks, flicker, night option | a frame sequence; flame stays on the hand while running |
| 11 | Docs: `docs/memory/{play-dev,rendering,structure}.md`, the decision note, commands | `python scripts/check_docs.py` |

## Budget (all *estimated*, GTX 1060, 1080p)

| item | GPU | CPU a frame | memory |
|---|---|---|---|
| character and torch, about 2 draws | 0.05 ms | animation 0.05 ms | under 1 MB |
| shadow pass and terrain taps | 0.2 ms | 0.05 ms | under 0.1 MB |
| torch light, 8 per vertex (counted in the lighting plan) | 0.4 ms | 0.01 ms | none |
| flame and sparks | 0.05 ms | 0.01 ms | under 0.1 MB |
| collision and camera rays | none | under 0.1 ms | none |

Total, without the torch light, about 0.3 ms GPU and 0.25 ms CPU, of a 12.5 ms frame.

## Risks

- A 3.6-unit body may not fit caves and dug tunnels made for a free camera.
- Scripted art can look stiff, the animation most of all. Judge from renders early (task 5).
- Density collision: thin walls built or left by brushes (under 1 unit) may be passed or snag.
- The shadow camera adds a render graph pass; its cost in Bevy 0.16 is unmeasured, and may beat
  the estimate by the camera's fixed overhead. The alternative is above.
- Window moves and loads swap `Terrain`; the character must never be resolved against the old one
  after a teleport.
- Culling and streaming follow the eye; a pulled-in camera near a cave wall changes what is built.
- Per vertex torch light on coarse or flat-shaded ground can look blocky.

## Questions for the user

Work goes on with the answer in brackets.

1. Who is the traveller: sex, age, clothes, anything on the back? [the design above]
2. About 1.8 m in the world (3.6 units), or smaller? [3.6]
3. Night: an option beside day, or always? A day cycle is not planned. [option, day default]
4. Start in the character or in noclip? [character; Tab for noclip]
5. Is the torch always available, or a thing to take out? [F toggles, always available]
