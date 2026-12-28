//! Chunks that aren't built, but may have objects that reach into one that counts.
//!
//! Each kind says how far it goes at most ([`Reach`]); every chunk not built within that of one
//! that counts is asked, not only those beside it: a finest chunk is 60 units, and a longer thing
//! can hang through a whole one.

use bevy_math::prelude::*;

use atlas_world::lod::NodeKey;

/// How far a kind goes at most from where it stands, in units.
#[derive(Clone, Copy, Debug)]
pub struct Reach {
    pub side: f32,
    pub up: f32,
    pub down: f32,
}

/// Per chunk of `unbuilt`, the places in `counting` of the chunks something in it may reach into:
/// those with one at least. (Both are some hundreds; every pair is tried.)
pub fn reaching_into(unbuilt: &[NodeKey], counting: &[NodeKey], reach: Reach) -> Vec<(NodeKey, Vec<usize>)> {
    // Where something may stand that reaches into each.
    let from: Vec<(Vec3, Vec3)> = counting.iter().map(|k| (k.min().as_vec3() - Vec3::new(reach.side, reach.up, reach.side), k.max().as_vec3() + Vec3::new(reach.side, reach.down, reach.side))).collect();
    let one = |k: &NodeKey| {
        let (lo, hi) = (k.min().as_vec3(), k.max().as_vec3());
        let into: Vec<usize> = from.iter().enumerate().filter(|(_, (a, b))| lo.cmple(*b).all() && hi.cmpge(*a).all()).map(|f| f.0).collect();
        (!into.is_empty()).then_some((*k, into))
    };
    unbuilt.iter().filter_map(one).collect()
}
