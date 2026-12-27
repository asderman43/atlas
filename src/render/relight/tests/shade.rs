//! The shade of other chunks' natural rock, worked out the plain way: from each sample at which a
//! ray toward the sun leaves a chunk, a step at a time through the joined world. It shares no code
//! with what it checks (`atlas_world::land::beyond`, `relight.wesl`).

use atlas_world::{land::EDIT_REACH, lod::NodeKey};
use bevy::{math::IVec3, platform::collections::HashSet};

use super::plain::World;

const LAST: i32 = 63;

/// The rows (`y + 64 z`) of a chunk's samples whose ray meets rock of the chunks `known`, past its
/// buffer.
pub(super) fn from_others(world: &World, known: &HashSet<NodeKey>, key: NodeKey) -> Vec<u64> {
    let own = world[&key].as_ref().expect("a chunk with a surface");
    let sun = IVec3::new(-1, 1, 1);
    let is_dark = |e: IVec3| {
        // A unit at a time, as one of level 0 has samples between those of level 1.
        // Rock of the other level counts from its own chunk on, which begins in this one's apron.
        (-key.step()..=EDIT_REACH as i32).any(|k| {
            let at = key.sample_origin() + e * key.step() + sun * k;
            [key.level, 1 - key.level].into_iter().filter(|level| k > 0 || *level != key.level).any(|level| {
                // The sample of that level on the line of its own that this one rounds down to.
                let (min, step) = (NodeKey { level, index: IVec3::ZERO }.sample_origin(), 1 << level);
                let p = at - min;
                let (a, b, x) = ((p.x + p.y).div_euclid(step), (p.x + p.z).div_euclid(step), p.x.div_euclid(step));
                let sample = |x: i32| min + IVec3::new(x, a - x, b - x) * step;
                let owner = NodeKey::holding(sample(x), level);
                if !known.contains(&owner) || level != key.level && known.contains(&NodeKey::holding(sample(x), key.level)) {
                    return false;
                }
                let Some(Ok(masks)) = world.get(&owner) else { return false };
                let rock = |x: i32| {
                    let q = (sample(x) - owner.sample_origin()) / step;
                    masks.row(q.y as usize, q.z as usize) >> q.x & 1 == 1
                };
                // Where rock goes on away from the sun, what is there is to say that.
                rock(x) && !rock(x + 1)
            })
        })
    };
    let mut out = vec![0u64; 64 * 64];
    // By where a line leaves; a sample as the one before it, if it isn't rock.
    for z in (0..=LAST).rev() {
        for y in (0..=LAST).rev() {
            let mut row = 0;
            for x in 0..=LAST {
                let q = IVec3::new(x, y, z);
                let leaves = x == 0 || y == LAST || z == LAST;
                let dark = if leaves {
                    own.row(y as usize, z as usize) >> x & 1 == 0 && is_dark(q)
                } else {
                    out[(y + 1 + 64 * (z + 1)) as usize] >> (x - 1) & 1 == 1
                };
                row |= (dark as u64) << x;
            }
            out[(y + 64 * z) as usize] = row;
        }
    }
    out
}
