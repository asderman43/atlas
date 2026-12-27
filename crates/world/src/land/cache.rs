//! Recent footprints' shadows, shared by the nodes stacked over one.
//!
//! Untouched land only: there is no way to give it dug tops. A footprint with a dug column
//! sunward is worked out afresh ([`LandShadow::new`]).

use std::sync::{Arc, Mutex, OnceLock};

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use super::{edited::dug_top, known::{Heights, Known}, sweep, Footprint, KeptShadow, LandShadow};
use crate::{edits::bits::EditBits, generator::{ColumnCache, WorldGen}};

/// Seed, window (its bits: the shape depends on its centre) and footprint.
type Key = (u32, [u32; 2], Footprint);

/// A slot is filled outside the map's lock, and waited for, not filled twice.
type Slot = Arc<OnceLock<Arc<LandShadow>>>;

#[derive(Default)]
struct Map {
    blocks: HashMap<Key, (Slot, u64)>,
    /// The clock for least recently used.
    clock: u64,
}

/// Thread-safe; clones share the cache.
#[derive(Clone, Default)]
pub struct LandCache {
    map: Arc<Mutex<Map>>,
    heights: Heights,
}

impl LandCache {
    /// Footprints kept, least recently asked going first: a node's is 15 KB (twice that from
    /// level 3), so about 8 MB.
    pub const LIMIT: usize = 512;

    /// Takes what heights it can from `columns`.
    pub fn new(columns: ColumnCache) -> Self {
        LandCache { heights: Heights::new(columns), ..Default::default() }
    }

    fn shadow_of(&self, gen: &WorldGen, footprint: Footprint, edits: Option<&EditBits>) -> LandShadow {
        let dug = |column: IVec2, height: f32| dug_top(edits.expect("asked only with edits"), column, height);
        sweep::shadow(&|at, out| gen.heights_at(at, out), footprint, edits.map(|_| &dug as _), Some(&Known { heights: &self.heights, gen }))
    }

    /// The shadow with these edits' dug tops, worked out afresh but for the heights.
    pub fn dug(&self, gen: &WorldGen, footprint: Footprint, edits: &EditBits) -> LandShadow {
        self.shadow_of(gen, footprint, Some(edits))
    }

    /// As [`KeptShadow::new`].
    pub fn kept(&self, gen: &WorldGen, footprint: Footprint, edits: &EditBits) -> KeptShadow {
        KeptShadow::over(&|at, out| gen.heights_at(at, out), footprint, edits, Some(&Known { heights: &self.heights, gen }))
    }

    /// `LandShadow::new(gen, footprint, None)`, from the cache if there.
    pub fn shadow(&self, gen: &WorldGen, footprint: Footprint) -> Arc<LandShadow> {
        let key = (gen.seed, gen.window.to_array().map(f32::to_bits), footprint);
        let slot = {
            let Ok(mut map) = self.map.lock() else {
                return Arc::new(self.shadow_of(gen, footprint, None));
            };
            map.clock += 1;
            let clock = map.clock;
            if let Some((slot, used)) = map.blocks.get_mut(&key) {
                *used = clock;
                slot.clone()
            } else {
                if map.blocks.len() >= Self::LIMIT {
                    let oldest = map.blocks.iter().min_by_key(|(_, (_, used))| *used).map(|(k, _)| *k);
                    if let Some(oldest) = oldest {
                        map.blocks.remove(&oldest);
                    }
                }
                let slot = Slot::default();
                map.blocks.insert(key, (slot.clone(), clock));
                slot
            }
        };
        slot.get_or_init(|| Arc::new(self.shadow_of(gen, footprint, None))).clone()
    }
}
