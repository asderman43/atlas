//! The trees: their kinds, the standing and felled sets (`docs/design/foliage.md`).

use std::sync::Arc;

use bevy_math::prelude::*;
use bevy_platform::collections::HashSet;

/// The kinds of tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    /// Round canopy clusters: valleys and meadows.
    Broadleaf,
    /// Stacked cones: slopes and high ground.
    Conifer,
    /// Pale thin trunks.
    Birch,
    /// Bare and dead: rare, high and exposed.
    Snag,
    /// A canopy blob on the ground: forest edges.
    Bush,
    /// A green column with arms: deserts (`docs/design/biomes.md`).
    Cactus,
    /// A flat umbrella crown on a forked trunk: savanna.
    Acacia,
}

/// A tree that stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tree {
    /// Its candidate cell (what felling records).
    pub cell: IVec2,
    /// Its root, in world units, on the ground.
    pub root: Vec3,
    pub kind: Kind,
    /// Size factor, about 0.6–1.4.
    pub scale: f32,
    /// Rotation about the vertical, radians.
    pub yaw: f32,
    /// Lean of the trunk's top, as a horizontal offset per unit of height.
    pub lean: Vec2,
    /// Canopy colour variation, -1 to 1.
    pub tint: f32,
    /// How dry its leaves are, 0 (green) to 1 (straw): savanna and plains.
    pub dry: f32,
    /// How far its leaves have turned, 0 to 1 (cool, moist land).
    pub autumn: f32,
    /// [`place`](super::place) leaves it [`OPEN`](TreeLight::OPEN): the chunk's build works it
    /// out (`land/trees.rs`).
    pub light: TreeLight,
}

/// The light a tree has, one for all of it, as mesh and as card, in 255ths. Worked out in
/// `land/trees.rs` at [`Tree::lit_at`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeLight {
    /// What its chunk's own rock leaves of the sun. Kept apart: edits outside the chunk change
    /// `sun` and `sky`, and never this.
    pub near: u8,
    /// How much of the sun reaches it, all told.
    pub sun: u8,
    /// Sky light. At 0, with no sun, the tree is black.
    pub sky: u8,
}

impl TreeLight {
    /// Nothing stands in its light.
    pub const OPEN: TreeLight = TreeLight { near: 255, sun: 255, sky: 255 };
}

impl Tree {
    /// Its height, in world units.
    pub fn height(&self) -> f32 {
        self.scale
            * match self.kind {
                Kind::Broadleaf => 9.0,
                Kind::Conifer => 13.0,
                Kind::Birch => 10.0,
                Kind::Snag => 8.0,
                Kind::Bush => 2.2,
                Kind::Cactus => 3.6,
                Kind::Acacia => 7.5,
            }
    }

    /// Where its light is taken, in the world: over its root, at two thirds of its height.
    pub fn lit_at(&self) -> Vec3 {
        self.root + Vec3::Y * (self.height() * 2.0 / 3.0)
    }

    /// The trunk's radius, for felling (0: none).
    pub fn trunk(&self) -> f32 {
        self.scale
            * match self.kind {
                Kind::Broadleaf => 0.4,
                Kind::Conifer => 0.35,
                Kind::Birch => 0.25,
                Kind::Snag => 0.3,
                Kind::Bush => 0.0,
                Kind::Cactus => 0.32,
                Kind::Acacia => 0.3,
            }
    }
}

/// Felled trees' cells: gone for good (saved).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Felled(pub Arc<HashSet<IVec2>>);

impl Felled {
    pub fn contains(&self, cell: IVec2) -> bool {
        self.0.contains(&cell)
    }

    pub fn insert(&mut self, cell: IVec2) -> bool {
        Arc::make_mut(&mut self.0).insert(cell)
    }
}
