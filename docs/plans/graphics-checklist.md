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

## Checklist

- [x] Own branch, `graphics-plan` under `docs/`-type branches
- [x] This checklist

### Research (each a note in `docs/research/`)

- [x] What the code does now: light, sky light, far terrain, trees, grass, budget
- [x] Vertex lighting and sun shadows on this terrain, the missing mountains
- [x] Grass: as dense and as far as the machine allows, LODs
- [x] Trees and bushes: instancing in Bevy 0.16, cut-out leaves, LODs, impostors, 12 per type
- [x] The look: what PS2, Halo CE, MGS3, Gothic 2 did; textures without smoothing
- [x] Character, torch and character shadow

### Tools

- [x] Blender 5.3.1, portable, in `C:\Users\toth\Tools\blender-5.3.1-windows-x64` (official zip, checksum matched)
- [x] Blender MCP server added: the official one (projects.blender.org/lab/blender_mcp), add-on installed and
      enabled, registered for this project only. Its tools load in a new session. It needs Blender running:
      the GUI with the add-on started, or `blender --background --command blender_mcp`. It runs any Python
      it is sent inside Blender.

### Experiments (branches `experiment/...`, never merged)

On hold: the user said "stop any type of coding yet". Four were started and stopped, none measured.

Four were started and stopped uncommitted when the user said no coding yet; see
[graphics](graphics.md), "Experiments".

- [ ] Baked sun visibility: cost, memory, distant mountains
- [ ] Grass density and distance: frame times on the GTX 1060
- [ ] Trees: instanced against merged meshes
- [ ] A tree and a bush made by script in Blender
- [ ] Texture filtering: nearest against smooth, pictures

### Plan

- [x] [graphics.md](graphics.md): look, lighting, grass, trees, bushes, textures, character, order of work
- [x] Budget: frame time and memory for each part
- [x] Independent review of the plan, and its findings fixed
- [ ] Committed (done); the user reads it and says yes or no
