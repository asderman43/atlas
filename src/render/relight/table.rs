//! Finding an edited brick's bits from the shader: a hash table with open places, the same here
//! and in `relight.wesl` (`find`). Bricks only come, until all go.

use bevy::{math::IVec3, platform::collections::HashMap};

/// A place in the table as the shader has it: the brick, and which bits are its.
type Entry = [i32; 4];
pub(super) const EMPTY: Entry = [0, 0, 0, -1];

#[derive(Default)]
pub(super) struct Table {
    entries: Vec<Entry>,
    of: HashMap<IVec3, u32>,
}

/// Where the search for a brick starts, before the mask.
fn hash(b: IVec3) -> u32 {
    let h = (b.x as u32).wrapping_mul(0x9E37_79B1) ^ (b.y as u32).wrapping_mul(0x85EB_CA77) ^ (b.z as u32).wrapping_mul(0xC2B2_AE3D);
    h ^ h >> 15
}

impl Table {
    /// The number of brick `b`'s bits, new or not, and the place of the table written for it;
    /// `None` for the place if it was there, or if all of the table is another now.
    pub(super) fn put(&mut self, b: IVec3) -> (u32, Option<usize>) {
        if let Some(&slot) = self.of.get(&b) {
            return (slot, None);
        }
        let slot = self.of.len() as u32;
        self.of.insert(b, slot);
        // At most half full: a search is short, and ends.
        if 2 * self.of.len() > self.entries.len() {
            self.entries = vec![EMPTY; (4 * self.of.len()).next_power_of_two().max(256)];
            let all: Vec<(IVec3, u32)> = self.of.iter().map(|(b, s)| (*b, *s)).collect();
            all.into_iter().for_each(|(b, slot)| _ = self.enter(b, slot));
            return (slot, None);
        }
        (slot, Some(self.enter(b, slot)))
    }

    fn enter(&mut self, b: IVec3, slot: u32) -> usize {
        let mask = self.entries.len() - 1;
        let mut at = hash(b) as usize & mask;
        while self.entries[at] != EMPTY {
            at = (at + 1) & mask;
        }
        self.entries[at] = [b.x, b.y, b.z, slot as i32];
        at
    }

    pub(super) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(super) fn len(&self) -> usize {
        self.of.len()
    }
}

/// The bytes of whole numbers, as the card reads them.
pub(super) fn bytes(entries: &[Entry]) -> Vec<u8> {
    entries.iter().flatten().flat_map(|v| v.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_brick_is_found_as_the_shader_looks() {
        let mut table = Table::default();
        let bricks: Vec<IVec3> = (0..1000).map(|i| IVec3::new(i % 10 - 5, i / 10 % 10 - 5, i / 100 - 300)).collect();
        for (i, b) in bricks.iter().enumerate() {
            assert_eq!(table.put(*b).0, i as u32);
        }
        assert_eq!((table.put(bricks[3]), table.len()), ((3, None), 1000));
        let mask = table.entries().len() - 1;
        let mut longest = 0;
        for (i, b) in bricks.iter().chain([&IVec3::new(77, 0, 0)]).enumerate() {
            let mut at = hash(*b) as usize & mask;
            let mut steps = 0;
            let found = loop {
                let e = table.entries()[at];
                if e[3] < 0 {
                    break None;
                }
                if IVec3::new(e[0], e[1], e[2]) == *b {
                    break Some(e[3] as usize);
                }
                (at, steps) = ((at + 1) & mask, steps + 1);
            };
            longest = longest.max(steps);
            assert_eq!(found, (i < 1000).then_some(i), "{b}");
        }
        assert!(longest < 40, "{longest} steps to find one");
    }
}
