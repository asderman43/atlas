//! Far chunks: 960 units wide and up (level 4, by default), about 1 km off and further (`lod::select` gives none nearer
//! than 960 units). Out there the lines of sight aren't worth following: what they would save
//! is a few cheap draws.
//!
//! What follows:
//! - to the fan every far chunk is open air: its lines meet none and ask for none (`sight`);
//! - one in view is built behind the near ones in sight (`Sight::rank`);
//! - none is hidden (`cull_terrain`): Bevy leaves out what is outside the camera, depth what is
//!   behind a hill;
//! - every one is built, those under the ground too: ravines and cave mouths run down into most
//!   of them, so the ground's height doesn't tell whether one is seen. Left out, they were holes.

use atlas_voxel::size::level_as_wide;
use atlas_world::lod::NodeKey;

/// The finest level that is far.
pub(crate) const FROM_LEVEL: u8 = level_as_wide(4);

pub(crate) fn is_far(key: NodeKey) -> bool {
    key.level >= FROM_LEVEL
}
