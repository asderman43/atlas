# A playable character

Agreed 2026-12-04: a third-person character that walks, jumps and swims
in the editable window, colliding with the terrain's own meshes.

## Collision: the meshes

Every level-0 node (the window's chunks and the ring of full-detail
chunks beside it) gets a **triangle collider** built with its mesh, in the
same task on the pool: the mesh's triangles before skirts (skirts hang
inside the rock and would snag), in world coordinates, bucketed into a
grid of 4-unit cells (`TriCollider`, CSR: one start index per cell, one
list). It is swapped in with the mesh (`TerrainLod::install`), so what the
player stands on is exactly what is drawn, edits included, a frame or two
after the dig like the mesh itself. Coarser nodes have none: the
character is always inside the window, whose surroundings are level 0.

## The body

A capsule, radius 0.4, 1.8 tall (cells are a metre). Kinematic:

- **Input.** WASD relative to the camera's yaw, Shift runs, Space jumps
  (and swims up). Acceleration on the ground, less in the air.
- **Move.** Gravity, then the velocity in substeps of at most a quarter
  radius, so it can't tunnel through a thin wall.
- **Resolve.** Four rounds of push-out: the capsule's segment against each
  triangle near it (closest points), pushed out along the contact
  direction by the overlap. A capsule found behind a face (inside the
  rock) is pushed out along the face's normal, which always points to the
  empty side. The velocity loses its part into each contact.
- **Ground.** A contact whose normal is steeper than 50° from up is
  ground: grounded, gravity's push cancelled, jumping allowed. Steeper is
  a wall: the body slides.
- **Water.** Where the water field is wet at the chest
  (`WaterField::value_at`), gravity mostly gives way to buoyancy and drag,
  Space swims up, and the body floats with its head out.
- **Safety.** No collider loaded under it (startup, far away): it waits in
  place. Fallen out of the world: back on the ground at its position.

## The camera and the window

The orbit camera stays: its focus follows the character's head each
frame, so mouse orbit and zoom work as before, and the window follows the
character, since it follows the focus. A focus moved from outside (a save
loaded, the start) teleports the character there, onto the ground. Tab
toggles the free camera (the old behaviour) and back. Scripted runs
(`BEVY_VERSE_VIEW`, `BEVY_VERSE_FLY`) start in the free camera.

Dig, build and pour still act at the mouse cursor.

## Not now

Animation, a character model, stepping up ledges taller than the
capsule's roundness climbs, collision outside the window.
