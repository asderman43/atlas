> **Removed 2026-12-12** at the user's request. Animals no longer exist in the game; the code is at tag `before-sky-weather-removal`. This note describes it as it was.

# Animals

Built 2026-12-06 (the user's goal: "more fun, more Minecraft").

`play/animals.rs`: sheep, cows, pigs and chickens. Each is a blocky mesh (body
and head boxes with vertex colours on one `StandardMaterial`) with leg
children that swing from the hip while it walks: four, or a chicken's two
thin ones (`Kind::hips`). A chicken's head sits up over the front of its
body, with a beak, comb, wattle and a tail; it clucks a few times in a row.

- **Spawning** (`spawn_animals`): while fewer than `HERD` (18) are about,
  one try every 0.4 s at a random point 24–75 from the camera's focus.
  The point must be grass, in the window and not in desert
  or deep tundra. The ground is found from above the generated surface,
  so caves don't count. Chickens are about one in eight (more on plains),
  sheep likelier on plains, cows in savanna.
  Animals further than 115 from the focus, or out of the window, are
  despawned.
- **Moving** (`move_animals`): they rest and walk in turns of a few
  seconds, turning gently. A step must go no steeper than 40° up (a
  frame's step is tiny, so a height limit alone let them climb cliffs),
  and at most 3 down. Otherwise they turn back. Ground dug
  from under them drops them. The character within 3 units makes them
  turn away and hurry.
- **Ground** comes from the window's samples (`Terrain::raycast`), so
  edits count at once. Trees don't stop them.

Not saved. Off in screenshot runs, which would differ run to run;
`ATLAS_ANIMALS=1` turns them on there, and `=0` off anywhere.
