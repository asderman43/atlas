//! Which nodes of a set share space with a node, by looking up its ancestors instead of comparing
//! it with each. Nodes nest, so two overlap only when one is the other's ancestor: with hundreds
//! of nodes on both sides, as in a fast flight, that is a few lookups for hundreds of compares.

use bevy_platform::collections::HashSet;

use crate::lod::{ancestor, NodeKey, LEVELS};

/// A set of nodes, to ask what overlaps it.
#[derive(Default)]
pub struct Nest {
    keys: HashSet<NodeKey>,
    /// What holds one of `keys` in it: every ancestor of each.
    over: HashSet<NodeKey>,
}

impl Nest {
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The nodes of the set that `key` lies in, itself too, finest first.
    pub fn around(&self, key: NodeKey) -> impl Iterator<Item = NodeKey> + '_ {
        (key.level..LEVELS).map(move |l| ancestor(key, l)).filter(|k| self.keys.contains(k))
    }

    /// Whether a node of the set lies in `key`, finer than it.
    pub fn is_within(&self, key: NodeKey) -> bool {
        self.over.contains(&key)
    }

    /// Whether a node of the set overlaps `key` ([`NodeKey::overlaps`]).
    pub fn meets(&self, key: NodeKey) -> bool {
        self.is_within(key) || self.around(key).next().is_some()
    }
}

impl FromIterator<NodeKey> for Nest {
    fn from_iter<I: IntoIterator<Item = NodeKey>>(keys: I) -> Self {
        let keys: HashSet<NodeKey> = keys.into_iter().collect();
        let mut over = HashSet::default();
        for &key in &keys {
            // Those over an ancestor already there are there too.
            (key.level + 1..LEVELS).map(|l| ancestor(key, l)).take_while(|k| over.insert(*k)).for_each(drop);
        }
        Nest { keys, over }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_math::prelude::*;

    #[test]
    fn the_nodes_round_one_come_finest_first() {
        let key = NodeKey { level: 0, index: IVec3::new(-5, 0, 9) };
        let [fine, coarse] = [1, 3].map(|level| ancestor(key, level));
        let nest: Nest = [coarse, fine].into_iter().collect();
        assert_eq!(nest.around(key).collect::<Vec<_>>(), [fine, coarse]);
    }

    /// The same answers as comparing with every node of the set.
    #[test]
    fn a_nest_says_what_comparing_each_does() {
        // Scattered over negative and positive places, by a fixed rule.
        let mut state = 7u32;
        let mut next = |n: u32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 16) % n
        };
        let mut keys = |count: usize| -> Vec<NodeKey> {
            (0..count)
                .map(|_| {
                    let level = next(LEVELS as u32) as u8;
                    let across = 1 + (256u32 >> level);
                    NodeKey { level, index: IVec3::new(next(across) as i32, next(3) as i32, next(across) as i32) - IVec3::new(across as i32 / 2, 1, across as i32 / 2) }
                })
                .collect()
        };
        let mut met = 0;
        for size in [0, 1, 4, 30] {
            let set = keys(size);
            let nest: Nest = set.iter().copied().collect();
            assert_eq!(nest.is_empty(), size == 0);
            for key in keys(600) {
                let meets = set.iter().any(|k| k.overlaps(key));
                met += meets as usize;
                assert_eq!(nest.meets(key), meets, "{key:?} and {set:?}");
                assert_eq!(nest.is_within(key), set.iter().any(|k| k.level < key.level && key.contains(*k)), "{key:?} and {set:?}");
                let around: HashSet<NodeKey> = nest.around(key).collect();
                assert_eq!(around, set.iter().filter(|k| k.contains(key)).copied().collect(), "{key:?}");
            }
        }
        assert!(met > 100 && met < 2300, "{met} met: the sets say little");
    }
}
