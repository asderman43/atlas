//! The land's shadow (`docs/plans/graphics/lighting.md`, test 1): how much of the sun gets
//! past the generator's ground to a point.
//!
//! A point is in shadow below `C(x, z)`, the highest `height(x − k, z + k) − k` toward the sun.
//! `C` is worked out on the columns of a level (step `2^level`, the columns its nodes' samples
//! are at) and is a pure function of world position and level, so footprints agree wherever
//! they share a column. Which columns are asked is in `land/sweep.rs`. Only the generator's
//! ground is seen here: overhangs and builds are the mesher's test, and those in other chunks
//! [`beyond`]'s.

pub mod beyond;
mod cache;
pub mod edited;
mod kept;
mod known;
pub mod relight;
pub mod rim;
mod rows;
mod sweep;
pub mod trees;
#[cfg(test)]
mod tests;

use bevy_math::prelude::*;

use crate::{generator::WorldGen, lod::NodeKey, terrain::STRIDE};
use atlas_voxel::APRON;

pub use cache::LandCache;
pub use kept::KeptShadow;

/// Dark this far under `C`, lit at `C`.
pub const SOFT: f32 = 3.0;

/// How far sunward a dug column still lowers what casts a shadow, in world units along x
/// (and as far along z).
pub const EDIT_REACH: f32 = 120.0;

/// From this level on a point is tested no lower than the generator's ground, as coarse
/// meshes dip under it.
const RAISED_FROM: u8 = 3;

/// New ground heights of dug columns, asked by world `(x, z)` and the generator's height
/// there: `None` where nothing was dug ([`edited::dug_top`]).
pub type DugTops<'a> = dyn Fn(IVec2, f32) -> Option<f32> + 'a;

/// A rectangle of one level's columns. Column `c` is at world `APRON + c · 2^level`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Footprint {
    pub level: u8,
    /// The first column.
    pub min: IVec2,
    /// Columns along x and z.
    pub n: UVec2,
}

impl Footprint {
    /// The columns a node's mesh lies over, both borders in: the same for every node of a
    /// vertical stack.
    pub fn node(key: NodeKey) -> Self {
        Footprint { level: key.level, min: key.index.xz() * STRIDE as i32, n: UVec2::splat(STRIDE as u32 + 1) }
    }

    /// The four columns round the world point `(x, z)`: for one thing alone, such as a tree
    /// with no chunk.
    pub fn round(level: u8, world: Vec2) -> Self {
        let min = ((world - APRON as f32) / (1 << level) as f32).floor().as_ivec2();
        Footprint { level, min, n: UVec2::splat(2) }
    }

    pub fn step(self) -> i32 {
        1 << self.level
    }

    /// The world `(x, z)` of column `c`.
    pub fn world(self, c: IVec2) -> IVec2 {
        APRON as i32 + c * self.step()
    }

    /// What `v`, a value a column with x first, is at a world point over the footprint.
    fn between(self, v: &[f32], world: Vec3) -> f32 {
        let at = (world.xz() - APRON as f32) / self.step() as f32 - self.min.as_vec2();
        let last = (self.n - 1).as_vec2();
        debug_assert!(at.cmpge(Vec2::splat(-0.01)).all() && at.cmple(last + 0.01).all(), "{world} is outside {self:?}");
        let at = at.clamp(Vec2::ZERO, last);
        let low = at.floor().min(last - 1.0).max(Vec2::ZERO);
        let t = at - low;
        let low = low.as_ivec2();
        let high = (low + 1).min(self.n.as_ivec2() - 1);
        let row = |z: i32| v[self.index(IVec2::new(low.x, z))].lerp(v[self.index(IVec2::new(high.x, z))], t.x);
        row(low.y).lerp(row(high.y), t.y)
    }

    fn index(self, local: IVec2) -> usize {
        debug_assert!(local.cmpge(IVec2::ZERO).all() && local.cmplt(self.n.as_ivec2()).all(), "column {local} of {self:?}");
        local.x as usize + self.n.x as usize * local.y as usize
    }
}

/// `C` over a footprint.
pub struct LandShadow {
    footprint: Footprint,
    /// `C`, x first.
    caster: Vec<f32>,
    /// The ground of the columns themselves, from level [`RAISED_FROM`]; else empty.
    ground: Vec<f32>,
}

impl LandShadow {
    /// The shadow over `footprint`, worked out afresh. With `dug`, columns within
    /// [`EDIT_REACH`] sunward of a point cast from their new tops, where lower; the columns
    /// asked are the same.
    pub fn new(gen: &WorldGen, footprint: Footprint, dug: Option<&DugTops>) -> Self {
        sweep::shadow(&|at, out| gen.heights_at(at, out), footprint, dug, None)
    }

    /// The world columns whose heights a shadow over `footprint` is worked out from. For timing them.
    pub fn asks(footprint: Footprint) -> Vec<Vec2> {
        let asked = std::cell::RefCell::new(Vec::new());
        let flat = |at: &[Vec2], out: &mut Vec<f32>| {
            asked.borrow_mut().extend_from_slice(at);
            out.resize(at.len(), 0.0);
        };
        sweep::shadow(&flat, footprint, None, None);
        asked.into_inner()
    }

    pub fn footprint(&self) -> Footprint {
        self.footprint
    }

    /// `C` of each column, x first.
    pub fn casters(&self) -> &[f32] {
        &self.caster
    }

    /// `C` of column `c` of the level, which is in the footprint.
    pub fn caster(&self, c: IVec2) -> f32 {
        self.caster[self.footprint.index(c - self.footprint.min)]
    }

    /// How much of the sun reaches the world point, 0 to 1. Over the footprint, between its
    /// columns.
    pub fn sun(&self, world: Vec3) -> f32 {
        let y = if self.ground.is_empty() { world.y } else { world.y.max(self.footprint.between(&self.ground, world)) };
        lit(y, self.footprint.between(&self.caster, world))
    }
}

/// The soft edge: how lit a point at height `y` is under shadow line `caster`.
pub fn lit(y: f32, caster: f32) -> f32 {
    ((y - caster) / SOFT + 1.0).clamp(0.0, 1.0)
}
