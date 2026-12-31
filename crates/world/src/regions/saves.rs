use std::{
    collections::VecDeque,
    sync::Arc,
};

use bevy_math::prelude::*;
use bevy_platform::collections::{HashMap, HashSet};

use crate::edits::EditStore;
use super::Blob;

/// Which chunks a save must hold, and which of them each slot already has
/// as they are now.
#[cfg_attr(feature = "ecs", derive(bevy_ecs::prelude::Resource))]
#[derive(Default, Debug)]
pub struct ChunkSaves {
    /// Every chunk the window has held.
    pub visited: HashSet<IVec3>,
    /// Per slot (index slot − 1): the chunks it holds as they are now, or
    /// `None` if this session hasn't saved or loaded it (it is then written
    /// whole).
    pub synced: Vec<Option<HashSet<IVec3>>>,
    /// Chunks compressed ahead of a save (as the window left them), not
    /// yet written: each with the edit stamp it was taken at
    /// ([`EditStore::stamp`]); one edited since is stale.
    ready: HashMap<IVec3, (u64, Arc<Blob>)>,
    /// `ready`'s chunks oldest first, to drop past [`READY_BYTES`] (stale
    /// entries are skipped).
    ready_order: VecDeque<(IVec3, u64)>,
    ready_bytes: usize,
    /// Counts loads: compressions begun in another world are dropped.
    pub world: u64,
}

/// At most this much compressed ahead of a save (about 14 000 chunks);
/// past it the oldest are dropped, and the save compresses them again.
pub const READY_BYTES: usize = 256 << 20;

impl ChunkSaves {
    pub fn new(slots: usize) -> Self {
        ChunkSaves { synced: vec![None; slots], ..Default::default() }
    }

    /// Bytes of chunks compressed ahead and kept (at most [`READY_BYTES`]).
    pub fn ready_bytes(&self) -> usize {
        self.ready_bytes
    }

    /// Chunk `c` compressed as it is now, if it was compressed ahead.
    pub fn ready(&self, c: IVec3, edits: &EditStore) -> Option<Arc<Blob>> {
        self.ready.get(&c).filter(|(stamp, _)| !edits.edited_since(c, *stamp)).map(|(_, b)| b.clone())
    }

    /// Keeps chunks compressed at edit stamp `stamp` in world `world`.
    pub fn keep_ready(&mut self, world: u64, stamp: u64, blobs: Vec<(IVec3, Arc<Blob>)>) {
        if world != self.world {
            return;
        }
        for (c, blob) in blobs {
            self.ready_bytes += blob.bytes.len();
            if let Some((_, old)) = self.ready.insert(c, (stamp, blob)) {
                self.ready_bytes -= old.bytes.len();
            }
            self.ready_order.push_back((c, stamp));
        }
        while self.ready_bytes > READY_BYTES {
            let Some((c, stamp)) = self.ready_order.pop_front() else { break };
            if self.ready.get(&c).is_some_and(|(s, _)| *s == stamp) {
                self.forget(c);
            }
        }
    }

    /// Chunks written: no longer kept ready.
    pub fn written(&mut self, chunks: &[IVec3]) {
        for &c in chunks {
            self.forget(c);
        }
        if self.ready.is_empty() {
            self.ready_order.clear();
        }
    }

    fn forget(&mut self, c: IVec3) {
        if let Some((_, b)) = self.ready.remove(&c) {
            self.ready_bytes -= b.bytes.len();
        }
    }

    /// Another world was loaded: nothing compressed so far is its.
    pub fn new_world(&mut self) {
        self.world += 1;
        self.ready.clear();
        self.ready_order.clear();
        self.ready_bytes = 0;
    }

    /// Chunks were edited: no slot holds them as they are now.
    pub fn edited(&mut self, chunks: impl IntoIterator<Item = IVec3>) {
        for c in chunks {
            for s in self.synced.iter_mut().flatten() {
                s.remove(&c);
            }
        }
    }

    /// What saving to `slot` must write, and whether it starts over.
    pub fn to_write(&self, slot: usize, edited: impl IntoIterator<Item = IVec3>) -> (Vec<IVec3>, bool) {
        let mut all: HashSet<IVec3> = self.visited.clone();
        all.extend(edited);
        match &self.synced[slot] {
            Some(have) => (all.difference(have).copied().collect(), false),
            None => (all.into_iter().collect(), true),
        }
    }
}
