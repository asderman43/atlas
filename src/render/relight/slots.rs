//! Which chunk's bits are where in the buffer of them all.

use std::collections::BTreeSet;

use atlas_world::lod::NodeKey;
use bevy::platform::collections::HashMap;

/// Slots the buffer grows and shrinks by.
pub(super) const STEP: u32 = 32;

/// Numbered places, the lowest free one taken first, so that the end of the buffer comes free.
#[derive(Default)]
pub(super) struct Slots {
    of: HashMap<NodeKey, u32>,
    taken: BTreeSet<u32>,
    free: BTreeSet<u32>,
    /// Chunks gone while jobs wait that may read them, `held`: they keep their places till then.
    leaving: Vec<NodeKey>,
    held: bool,
}

impl Slots {
    /// The chunk's place, a new one if it has none.
    pub(super) fn take(&mut self, key: NodeKey) -> u32 {
        self.leaving.retain(|k| *k != key);
        if let Some(&slot) = self.of.get(&key) {
            return slot;
        }
        let slot = self.free.pop_first().unwrap_or(self.taken.last().map_or(0, |s| s + 1));
        self.of.insert(key, slot);
        self.taken.insert(slot);
        slot
    }

    pub(super) fn give_back(&mut self, key: NodeKey) {
        if self.held {
            self.leaving.push(key);
            return;
        }
        if let Some(slot) = self.of.remove(&key) {
            self.taken.remove(&slot);
            self.free.insert(slot);
            let end = self.taken.last().map_or(0, |s| s + 1);
            self.free.split_off(&end);
        }
    }

    /// Whether jobs wait that may read any chunk there is now.
    pub(super) fn hold(&mut self, held: bool) {
        self.held = held;
        if !held {
            std::mem::take(&mut self.leaving).into_iter().for_each(|k| self.give_back(k));
        }
    }

    pub(super) fn get(&self, key: NodeKey) -> Option<u32> {
        self.of.get(&key).copied()
    }

    pub(super) fn is_taken(&self, slot: u32) -> bool {
        self.taken.contains(&slot)
    }

    /// How many slots the buffer should have, of `now`: room for all; less only once two steps
    /// are free, so that it doesn't go back and forth.
    pub(super) fn room(&self, now: u32) -> u32 {
        let need = self.taken.last().map_or(0, |s| s + 1).next_multiple_of(STEP);
        if need > now || need + 2 * STEP <= now { need } else { now }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::math::IVec3;

    #[test]
    fn slots_are_used_again_from_the_lowest_and_the_room_follows() {
        let key = |x| NodeKey { level: 0, index: IVec3::new(x, 0, 0) };
        let mut slots = Slots::default();
        for x in 0..100 {
            assert_eq!(slots.take(key(x)), x as u32);
        }
        assert_eq!((slots.take(key(7)), slots.room(0)), (7, 128));
        for x in (10..100).chain([3, 5]) {
            slots.give_back(key(x));
        }
        assert_eq!((slots.get(key(3)), slots.room(128)), (None, 32));
        assert_eq!([slots.take(key(200)), slots.take(key(201)), slots.take(key(202))], [3, 5, 10]);
        assert_eq!((slots.room(64), slots.room(32)), (64, 32));
        slots.hold(true);
        slots.give_back(key(200));
        slots.give_back(key(201));
        assert_eq!((slots.get(key(200)), slots.take(key(201)), slots.take(key(300))), (Some(3), 5, 11), "kept while held");
        slots.hold(false);
        assert_eq!((slots.get(key(200)), slots.get(key(201))), (None, Some(5)), "one came back");
        slots.give_back(key(300));
        (0..=202).for_each(|x| slots.give_back(key(x)));
        assert_eq!((slots.room(32), slots.room(64)), (32, 0));
    }
}
