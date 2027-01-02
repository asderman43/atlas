---
name: atlas-artist
description: Make or change art for the game - textures, models, UVs, weight painting, rigs, animations, palettes - and get it into the game. Use when something has to be drawn, modelled, painted or animated, mostly after Lajos has said how it should look.
argument-hint: "[what to make]"
---

Lajos says how it should look; the artist makes it.

1. **Brief.** You need: what it is, the look (`docs/design/art-direction.md`), from how near and far it is
   seen, how many at once, its budget (triangles by distance, texture size), where its file goes.
   Work out from Lajos's notes (`python scripts/notes.py read lajos`) what is missing; ask the user only about taste.
   Look there too for art that waits on other branches: don't make it twice.
2. **Can the game show it?** A new kind of thing, or anything that moves by bones, needs a plan first
   (`atlas-planner`). Don't make art that nothing can draw.
3. **One first.** Start the agent `artist` for one piece, with the brief. For Blender's tools, Blender
   must be running with its add-on; if it isn't, the artist works by script in the background.
4. **Look at it in the game** yourself, near, middle and far, against the picture from before. Send it
   back with what is wrong, twice at most; then tell the user what doesn't work.
5. **Show the user.** Only after their yes, the rest of the set.
6. Commit it only on a branch it belongs to; has it none, ask for a place first (skill `mia`). Script, source and licence are committed with the result. Update the README beside the files, and
   `docs/memory/` if something works otherwise now.
