---
status: open
updated: 2026-12-26
---

# Graphics: checklist

The project manager's list for the graphics work. The plan itself is `graphics.md` here, once written.

## The brief, in the user's words (2026-12-26)

- "Can you work on vertex lighting? It should not be hard because of the 3D grid, however some
  mountains disappear so their shadows are not calculated. Do a thorough research on the matter, and
  any shortcomings that need to be mitigated."
- "I want instanced trees, and do a thorough research on drawing grass on field, as many as possible
  as far as possible etc. Think of LODs."
- "12 trees per type and higher poly with transparent leaves." Also bushes.
- "Aim for a 2000s game graphically, PS2 style." "Do not do AA on textures."
- "The character and shadows of Halo CE, textures of Gothic 2."
- Create a checklist first, an own branch, Blender and its MCP server if needed, many agents,
  experiments, research, one cohesive plan. No questions while working.

References sent (not kept in the repo, they are other people's pictures):

| # | picture | what it is for |
|---|---|---|
| 1 | a night walk with a torch, blue sky, a bare-backed wanderer | overall feeling |
| 2 | dense conifers and birches over blocky ground with flowers | the trees |
| 3 | Metal Gear Solid 3, jungle | the foliage feeling |
| 4 | Halo CE, a canyon | character and shadows |
| 5 | Gothic 2, a courtyard | textures |
| 6 | The Witcher 3, ferns and giant mushrooms | the world wished for |
| 7 | Ocarina of Time 3D cover art | the world wished for |

## Decisions, in the user's words (2026-12-26)

- "no character still that is gonna be a different story altogether, do not do the shadow height map
  that is just plain stupid, textures I love the idea. Okay so Ocarina of TIme 3D colorful. Make AA on
  textures configurable, No night and day cycle, leave sky blue, Do not make a character we are doing
  only noclip, Soft and readable, but its gonna be vertex lighting shadows, 7) sure, actually leave
  the grass alone for now, that is gonna be future. I think tree height is tall enough, 10) yes. Use the
  new bevy 0.20 render graph to make a specialized render system for this game, because it is not using
  any of Bevy advanced features."

The numbers answer the plan's table of questions as it was then: 7, overhangs and pits may be shaded
roughly; 10, 12 shapes for every kind. These replace parts of the brief above: the PS2 look, the
character, "no AA on textures" (now a setting), grass.

## Checklist

- [x] Own branch, `graphics-plan` under `docs/`-type branches
- [x] This checklist

### Research (each a note in `docs/research/`)

- [x] What the code does now: light, sky light, far terrain, trees, grass, budget
- [x] Vertex lighting and sun shadows on this terrain, the missing mountains
- [x] Grass: as dense and as far as the machine allows, LODs
- [x] Trees and bushes: instancing, cut-out leaves, LODs, impostors, 12 per type
- [x] What Bevy 0.20 offers an own renderer
- [x] The look: what PS2, Halo CE, MGS3, Gothic 2 did; textures without smoothing
- [x] Character, torch and character shadow (dropped from the plan: a later story)

### Tools

- [x] Blender 5.3.1, portable, in `C:\Users\toth\Tools\blender-5.3.1-windows-x64` (official zip, checksum matched)
- [x] Blender MCP server added: the official one (projects.blender.org/lab/blender_mcp), add-on installed and
      enabled, registered for this project only. Its tools load in a new session. It needs Blender running:
      the GUI with the add-on started, or `blender --background --command blender_mcp`. It runs any Python
      it is sent inside Blender.

### Experiments (branches `experiment/...`, never merged)

On hold: the user said "stop any type of coding yet". Four were started and stopped uncommitted,
none measured; see [graphics](graphics.md#trials).

- [ ] Vertex shadows: the land test against an exact march, pictures
- [ ] Trees: instanced against merged meshes, cost of leaf cards
- [ ] A tree and a bush made by script in Blender
- [ ] Hard or smooth texels and texture density, pictures
- [ ] Later, with the grass: density and distance

### Plan

- [x] [graphics.md](graphics.md): look, light, renderer, trees, bushes, textures, order of work
- [x] Budget: frame time and memory for each part
- [x] Independent review of the first plan, and its findings fixed
- [x] The user read the first plan and decided (above); the plan rewritten
- [ ] The user answers the open questions and says yes to coding
