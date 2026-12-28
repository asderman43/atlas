//! What stands or hangs in the world and may reach over a chunk's sides: trees now, buildings and
//! things hanging in caves when there are any. Data of their own, apart from the chunk's ground.
//!
//! An [`Object`] knows which chunks its shape really touches, at every level. One rule says
//! whether it is drawn, and never asks a line about an object:
//!
//! > It touches a chunk that is shown (its ground drawn, or open air a line reached), or one a line
//! > from the eye went through, and it stands as high there as the lowest of those lines.
//!
//! The game takes all air it knows of for reached, as the lines don't say (`docs/memory/culling.md`).
//!
//! - [`touch`]: which chunks a shape touches.
//! - [`lists`]: which groups of objects are drawn, kept up as chunks come into sight and go.
//! - [`reach`]: which chunks not built may have objects that reach into one that counts.
//!
//! How a kind is drawn, a mesh for a whole group or instances, is its own choice: nothing here
//! knows. What the rule was measured to cost: `docs/research/object-visibility.md`.

pub mod lists;
pub mod reach;
pub mod touch;
#[cfg(test)]
mod tests;

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_world::lod::NodeKey;

pub use lists::{Group, Lists};
pub use reach::Reach;

/// What an object is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Tree,
    /// (The world has none yet.)
    Building,
    /// From a ceiling down. (The world has none yet.)
    Hanging,
}

impl Kind {
    /// The farthest any of this kind goes from where it stands: chunks never built are asked for
    /// objects no farther off than that ([`reach`]).
    pub fn reach(self) -> Reach {
        match self {
            // The widest canopies of the coarsest levels; bushes there, as meshes, go into the ground.
            Kind::Tree => Reach { side: 22.0, up: 19.0, down: 4.0 },
            Kind::Building => Reach { side: 260.0, up: 260.0, down: 10.0 },
            Kind::Hanging => Reach { side: 12.0, up: 2.0, down: 170.0 },
        }
    }

    /// How far it moves out of its shape (wind in a tree's top), and a hair for rounding.
    fn sway(self) -> f32 {
        if self == Kind::Tree { 0.36 } else { 0.01 }
    }
}

/// An object: what it is, where, and what it touches.
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub kind: Kind,
    /// Where it stands or hangs from.
    pub at: Vec3,
    /// The chunk that places it: `at` lies in it.
    pub owner: NodeKey,
    /// The chunks it touches, of every level, sorted: whichever of them are there, nothing is to be
    /// done when a chunk beside it changes level.
    pub touches: Vec<NodeKey>,
    /// Its highest point.
    pub top: f32,
}

impl Object {
    /// From its shape's triangles, in the world. `None` if it goes farther than its kind may: from
    /// a chunk that isn't built it would never be found.
    pub fn new(kind: Kind, owner: NodeKey, at: Vec3, triangles: impl Iterator<Item = [Vec3; 3]> + Clone) -> Option<Object> {
        let (lo, hi) = triangles.clone().flatten().fold((at, at), |(lo, hi), p| (lo.min(p), hi.max(p)));
        Self::made(kind, owner, at, (lo, hi), || touch::cells(triangles, kind.sway()))
    }

    /// One that turns with the eye (a far tree's card), by the box round it however it is turned.
    pub fn boxed(kind: Kind, owner: NodeKey, at: Vec3, (lo, hi): (Vec3, Vec3)) -> Option<Object> {
        Self::made(kind, owner, at, (lo, hi), || touch::cells_of(lo - kind.sway(), hi + kind.sway()).collect())
    }

    fn made(kind: Kind, owner: NodeKey, at: Vec3, (lo, hi): (Vec3, Vec3), cells: impl FnOnce() -> Vec<IVec3>) -> Option<Object> {
        let (far, sway) = (kind.reach(), kind.sway());
        let side = (at - lo).max(hi - at).max(Vec3::ZERO) + sway;
        if side.x.max(side.z) > far.side || hi.y + sway - at.y > far.up || at.y - lo.y + sway > far.down {
            return None;
        }
        // Most lie well inside their chunk.
        let inside = (lo - sway).cmpge(owner.min().as_vec3()).all() && (hi + sway).cmplt(owner.max().as_vec3()).all();
        let touches = if inside { vec![owner] } else { touch::at_every_level(cells(), owner) };
        Some(Object { kind, at, owner, touches, top: hi.y + sway })
    }
}

/// A chunk's objects in groups that are drawn as one: those that touch the same chunks. Per group,
/// the places in `objects` of its own.
///
/// Chunks more than a level finer than their own don't keep them apart: those are hardly ever
/// beside it, and a coarse chunk's side has hundreds of places for them, each a mesh of a tree or
/// two. The group lists all that its objects do.
pub fn groups(objects: &[Object]) -> Vec<(Group, Vec<usize>)> {
    let mut out: Vec<(Group, Vec<usize>)> = Vec::new();
    let mut at: HashMap<Vec<NodeKey>, usize> = HashMap::default();
    for (i, o) in objects.iter().enumerate() {
        let apart = o.touches.iter().filter(|k| k.level + 1 >= o.owner.level).copied().collect();
        let g = *at.entry(apart).or_insert_with(|| {
            out.push((Group { chunks: Vec::new(), top: f32::NEG_INFINITY }, Vec::new()));
            out.len() - 1
        });
        let (group, of) = &mut out[g];
        group.top = group.top.max(o.top);
        group.chunks.extend(o.touches.iter().filter(|k| !group.chunks.contains(k)).copied().collect::<Vec<_>>());
        of.push(i);
    }
    out
}
