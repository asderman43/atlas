//! Which groups of objects are drawn, kept up as chunks come into sight and go and as groups do.
//!
//! What is known of a chunk is one number: the height from which on what touches it is in sight
//! ([`EVERYTHING`] for one that is shown). A chunk that changes asks only the groups in its list.

use bevy_platform::collections::HashMap;

use atlas_voxel::size::VOXEL;
use atlas_world::lod::NodeKey;

/// The height of a chunk that is shown: whatever touches it is drawn.
pub const EVERYTHING: f32 = f32::NEG_INFINITY;

/// Of the chunk's height, how far under the lowest line an object may end and still be drawn.
/// Without it objects appear late on the move.
const ROOM: f32 = 1.0 / 15.0;

/// From what height on things in a chunk are in sight, in world units, the lowest line through it
/// `low` samples over its lower side ([`Fan::seen_through`](crate::fan::Fan::seen_through)).
pub fn over_line(key: NodeKey, low: f32) -> f32 {
    key.low().y + low * VOXEL - key.width() * ROOM
}

/// Objects drawn as one: they touch the same chunks.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub chunks: Vec<NodeKey>,
    /// Its highest object's highest point.
    pub top: f32,
}

impl Group {
    /// Whether it is in sight, by these chunks and from what height on each counts.
    pub fn seen_from(&self, chunks: &[(NodeKey, f32)]) -> bool {
        chunks.iter().any(|(k, from)| self.top >= *from && self.chunks.contains(k))
    }
}

#[derive(Default)]
pub struct Lists {
    /// Per chunk, the groups that touch it.
    of: HashMap<NodeKey, Vec<u32>>,
    groups: Vec<Option<Group>>,
    /// Per group, in how many of its chunks it is in sight.
    count: Vec<u16>,
    free: Vec<u32>,
    /// The chunks where something may be in sight, and from what height on.
    from: HashMap<NodeKey, f32>,
}

impl Lists {
    /// A new group. Its number is another's again once it is removed.
    pub fn add(&mut self, group: Group) -> u32 {
        let id = self.free.pop().unwrap_or_else(|| {
            self.groups.push(None);
            self.count.push(0);
            self.groups.len() as u32 - 1
        });
        self.count[id as usize] = group.chunks.iter().filter(|k| self.from.get(*k).is_some_and(|from| group.top >= *from)).count() as u16;
        group.chunks.iter().for_each(|k| self.of.entry(*k).or_default().push(id));
        self.groups[id as usize] = Some(group);
        id
    }

    pub fn remove(&mut self, id: u32) -> Group {
        let group = self.groups[id as usize].take().expect("a group that is there");
        for k in &group.chunks {
            let list = self.of.get_mut(k).expect("the list of its chunk");
            list.swap_remove(list.iter().position(|i| *i == id).expect("itself in the list"));
            if list.is_empty() {
                self.of.remove(k);
            }
        }
        self.count[id as usize] = 0;
        self.free.push(id);
        group
    }

    pub fn draws(&self, id: u32) -> bool {
        self.count[id as usize] > 0
    }

    /// A group that is there.
    pub fn group(&self, id: u32) -> &Group {
        self.groups[id as usize].as_ref().expect("a group that is there")
    }

    /// The chunks where something may be in sight, and from what height on.
    pub fn from(&self) -> &HashMap<NodeKey, f32> {
        &self.from
    }

    /// All that is known of the chunks now; those not in it are out of sight. The groups that may
    /// have appeared or gone.
    pub fn see(&mut self, now: HashMap<NodeKey, f32>) -> Vec<u32> {
        let old = std::mem::take(&mut self.from);
        let mut changed = Vec::new();
        for (k, was) in &old {
            if !now.contains_key(k) {
                self.set(*k, *was, f32::INFINITY, &mut changed);
            }
        }
        for (k, is) in &now {
            self.set(*k, old.get(k).copied().unwrap_or(f32::INFINITY), *is, &mut changed);
        }
        self.from = now;
        changed
    }

    fn set(&mut self, key: NodeKey, was: f32, is: f32, changed: &mut Vec<u32>) {
        let Some(ids) = self.of.get(&key).filter(|_| was != is) else { return };
        for &i in ids {
            let top = self.groups[i as usize].as_ref().expect("a group in a list").top;
            let c = &mut self.count[i as usize];
            match (top >= was, top >= is) {
                (false, true) => *c += 1,
                (true, false) => *c -= 1,
                _ => continue,
            }
            changed.push(i);
        }
    }
}
