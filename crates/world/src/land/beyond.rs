//! Rock in other chunks that keeps the sun off a chunk (`docs/plans/graphics/lighting.md`, task 5d):
//! overhangs the generator's height, and so the land's shadow, doesn't know. A build sees its own
//! chunk's rock alone; [`Rims`] knows of the others by what their builds left ([`Rim`]), and says
//! by which samples shade comes into a chunk. The graphics card then writes it. Pure.
//!
//! - **By place alone:** a chunk's shade comes of the chunks known, in whatever order they came. A
//!   place no chunk is known for is open. Rock farther than [`EDIT_REACH`] from the chunk doesn't
//!   count, as edited rock doesn't.
//! - **Known** are those there, and of those that went the last [`REMEMBERED`] with a ray: rock
//!   doesn't change by going out of sight. An edit makes them unknown.
//! - **A chunk speaks for its own rock** as far as open samples come after it. Where rock of the next
//!   chunk does, that one has to be known.
//! - **Levels 0 and 1.** Where both are known, a chunk goes by its own. A line of level 1 stands
//!   for the four of level 0 that round down to it.

#[cfg(test)]
mod tests;

use std::{collections::VecDeque, sync::Arc};

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use super::{rim::{place, Planes, Rim}, EDIT_REACH};
use crate::{lod::NodeKey, terrain::CHUNK};
use atlas_voxel::APRON;

/// Chunks that went and are still counted, those with rays: some KB each.
pub const REMEMBERED: usize = 256;

struct Known {
    rim: Arc<Rim>,
    /// It is there; else remembered.
    there: bool,
}

#[derive(Default)]
pub struct Rims {
    of: HashMap<NodeKey, Known>,
    remembered: VecDeque<NodeKey>,
}

/// World boxes `lo..=hi` of rock.
pub type Boxes = Vec<(IVec3, IVec3)>;

impl Rims {
    /// A chunk is put in place. The rock that stops other rays now than before, if any: what it
    /// [`reaches`] may have other shade.
    pub fn insert(&mut self, key: NodeKey, rim: Arc<Rim>) -> Boxes {
        self.remembered.retain(|k| *k != key);
        let had = self.of.insert(key, Known { rim: rim.clone(), there: true });
        if had.as_ref().is_some_and(|had| had.rim.rays == rim.rays) {
            return Boxes::new();
        }
        // It also counts instead of one of the other level.
        let hidden = self.of.iter().filter(|(k, _)| k.level != key.level && k.overlaps(key)).filter_map(|(k, o)| rock(*k, &o.rim));
        hidden.chain(rock(key, &rim)).chain(had.and_then(|had| rock(key, &had.rim))).collect()
    }

    /// One that had a surface has none now.
    pub fn plain(&mut self, key: NodeKey) -> Boxes {
        self.remembered.retain(|k| *k != key);
        self.of.remove(&key).and_then(|had| rock(key, &had.rim)).into_iter().collect()
    }

    /// A chunk goes: that changes no shade.
    pub fn gone(&mut self, key: NodeKey) {
        let Some(known) = self.of.get_mut(&key) else { return };
        if known.rim.rays.is_empty() {
            self.of.remove(&key);
        } else if std::mem::replace(&mut known.there, false) {
            self.remembered.push_back(key);
            if self.remembered.len() > REMEMBERED {
                let oldest = self.remembered.pop_front().expect("more than none");
                self.of.remove(&oldest);
            }
        }
    }

    /// The samples `lo..=hi` changed: of chunks that aren't there nothing is known any more.
    pub fn edited(&mut self, lo: IVec3, hi: IVec3) {
        let of = &mut self.of;
        self.remembered.retain(|k| {
            let from = k.sample_origin();
            let reads = from.cmple(hi).all() && (from + CHUNK as i32 * k.step()).cmpgt(lo).all();
            if reads {
                of.remove(k);
            }
            !reads
        });
    }

    pub fn clear(&mut self) {
        *self = Rims::default();
    }

    /// Every chunk counted.
    pub fn keys(&self) -> impl Iterator<Item = NodeKey> + '_ {
        self.of.keys().copied()
    }

    pub fn bytes(&self) -> usize {
        self.of.values().map(|k| k.rim.bytes()).sum()
    }

    /// Where shade comes into a chunk from rock in others, as far as it meets a vertex; `None`: nowhere.
    pub fn beyond(&self, key: NodeKey, rim: &Rim) -> Option<Arc<Planes>> {
        let mut out = [[0u64; CHUNK]; 3];
        for (&other, known) in &self.of {
            if other == key || rock(other, &known.rim).is_none_or(|rock| !reaches(rock, key)) {
                continue;
            }
            // Of one of the other level only what lies where no chunk of this one's is known.
            let hidden = |p: IVec3| other.level != key.level && self.of.contains_key(&NodeKey::holding(p, key.level));
            if other.level < key.level && hidden(other.min()) {
                continue;
            }
            for ray in &known.rim.rays {
                let p = other.sample_origin() + IVec3::from(ray.map(i32::from)) * other.step();
                if other.level > key.level && hidden(p) {
                    continue;
                }
                for p in lines(p, other.level, key).into_iter().flatten() {
                    if let Some(e) = way_in(p, key, other.level) {
                        let (plane, row, bit) = place(e);
                        out[plane][row] |= 1 << bit;
                    }
                }
            }
        }
        let mut any = 0;
        for (out, takes) in out.iter_mut().flatten().zip(rim.takes.iter().flatten()) {
            *out &= takes;
            any |= *out;
        }
        (any != 0).then(|| Arc::new(out))
    }
}

/// The world box round the rock of a chunk whose shade goes on into others.
fn rock(key: NodeKey, rim: &Rim) -> Option<(IVec3, IVec3)> {
    let (o, (lo, hi)) = (key.sample_origin(), rim.bounds);
    (!rim.rays.is_empty()).then(|| (o + lo * key.step(), o + (hi + 1) * key.step() - 1))
}

/// Whether the shade of rock in a world box `lo..=hi` may come into a chunk.
pub fn reaches((lo, hi): (IVec3, IVec3), key: NodeKey) -> bool {
    let from = key.sample_origin();
    let to = from + CHUNK as i32 * key.step() - 1;
    // From how many steps on, and up to how many, the chunk moved toward the sun meets the rock.
    let first = (from.x - hi.x).max(lo.y - to.y).max(lo.z - to.z);
    let last = (to.x - lo.x).min(hi.y - from.y).min(hi.z - from.z);
    // (Or none: rock in its apron, where that is of the other level.)
    first.max(-key.step()) <= last.min(EDIT_REACH as i32)
}

/// A sample at world `p` of `level`, as those of a chunk's samples (numbers in its buffer) that lie on
/// its lines toward the sun.
fn lines(p: IVec3, level: u8, key: NodeKey) -> [Option<IVec3>; 4] {
    let p = p - key.sample_origin();
    match (level, key.level) {
        (1, 0) => [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(y, z)| Some(p + IVec3::new(0, y, z))),
        (0, 1) => {
            // On one of its lines, or between them; there by a step on, maybe.
            let on = (p.x + p.y) & 1 == 0 && (p.x + p.z) & 1 == 0;
            let p = p + (p.x & 1) * IVec3::new(1, -1, -1);
            [on.then_some(p >> 1), None, None, None]
        }
        _ => [Some(p >> level as i32), None, None, None],
    }
}

/// Where the shade of rock at `p` of a chunk of `level` first comes into a chunk's buffer. In its aprons
/// lies rock of others: of its own level it has that itself, of the other level it may be otherwise.
fn way_in(p: IVec3, key: NodeKey, level: u8) -> Option<IVec3> {
    let last = CHUNK as i32 - 1;
    let k = (-p.x).max(p.y - last).max(p.z - last);
    let e = p + k * IVec3::new(1, -1, -1);
    let least = if level == key.level { 1 } else { 1 - APRON as i32 };
    (k >= least && k * key.step() <= EDIT_REACH as i32 && e.x <= last && e.y >= 0 && e.z >= 0).then_some(e)
}
