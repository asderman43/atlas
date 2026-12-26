//! Far chunks: level 4 and up, about 1 km off and further (`lod::select` gives none nearer
//! than 960 units). Out there the lines of sight aren't worth following: what they would save
//! is a few cheap draws, so one fact a chunk, known once it is built, stands for them.
//!
//! What follows:
//! - to the fan every far chunk is open air: its lines meet none and ask for none (`sight`);
//! - one in view is built behind the near ones in sight (`Sight::rank`);
//! - none is hidden (`cull_terrain`): Bevy leaves out what is outside the camera, depth what is
//!   behind a hill;
//! - every one is built, but for those wholly under the ground and not dug ([`left_out`]).

use atlas_world::lod::{BoundsCache, NodeKey};

/// The finest level that is far.
const FROM_LEVEL: u8 = 4;

pub(crate) fn is_far(key: NodeKey) -> bool {
    key.level >= FROM_LEVEL
}

/// Whether a far chunk without edits needs no mesh: it lies wholly under the ground. Not one
/// whose footprint's ground isn't known yet (building it finds out), nor known sky or rock,
/// which goes in without a build anyway.
pub(crate) fn left_out(key: NodeKey, bounds: &BoundsCache) -> bool {
    bounds.lowest_ground(key).is_some_and(|ground| key.max().y as f32 <= ground - 4.0) && !bounds.known_empty(key)
}
