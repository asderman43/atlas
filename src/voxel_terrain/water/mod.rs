//! Water (branch water-in-world): moving water as a film on the terrain's
//! own faces (`docs/moving-water.md`). `sim`: Minecraft-like sources and
//! flowing water on the terrain's empty samples; `film`: the mesh;
//! `render`: its texture and UVs; `world`: in the game (F pour, G take).

pub mod film;
pub mod render;
pub mod sim;
pub mod world;
