//! Water (`docs/volume-water.md`): finite still water (`still`, 8 levels a
//! sample, Terraria-style) whose trickles are springs of infinite rivers
//! (`rivers`, Minecraft's rules from `sim`, each sample keeping its
//! parent); drawn as a volume by marching cubes (`volume`) with the
//! material in `render`; `world`: in the game (F pours, G drains).

pub mod render;
pub mod rivers;
pub mod sim;
pub mod still;
pub mod volume;
pub mod world;
