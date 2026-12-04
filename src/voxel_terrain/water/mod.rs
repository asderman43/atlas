//! Dynamic water, after Enshrouded: stacked water columns ([`sim`]),
//! voxelised per cell ([`cells`]), turned into a smooth field and meshed by
//! the terrain's mesher ([`render`]).

pub mod cells;
pub mod far;
pub mod gpu;
pub mod parked;
pub mod render;
pub mod sim;
pub mod volume;
