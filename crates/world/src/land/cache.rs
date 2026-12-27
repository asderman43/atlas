//! Recent footprints' shadows, shared by the nodes stacked over one.
//!
//! Untouched land only: there is no way to give it dug tops. A footprint with a dug column
//! sunward is worked out afresh ([`LandShadow::new`]).

use std::sync::{Arc, Mutex, OnceLock};

use bevy_platform::collections::HashMap;

use super::{Footprint, LandShadow};
use crate::generator::WorldGen;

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
pub struct LandCache(Arc<Mutex<Map>>);

impl LandCache {
    /// Footprints kept, least recently asked going first: a node's is 15 KB (twice that from
    /// level 3), so about 8 MB.
    pub const LIMIT: usize = 512;

    /// `LandShadow::new(gen, footprint, None)`, from the cache if there.
    pub fn shadow(&self, gen: &WorldGen, footprint: Footprint) -> Arc<LandShadow> {
        let key = (gen.seed, gen.window.to_array().map(f32::to_bits), footprint);
        let slot = {
            let Ok(mut map) = self.0.lock() else {
                return Arc::new(LandShadow::new(gen, footprint, None));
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
        slot.get_or_init(|| Arc::new(LandShadow::new(gen, footprint, None))).clone()
    }
}
