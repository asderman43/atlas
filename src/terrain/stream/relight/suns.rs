//! The sun over the borders of chunks (`docs/plans/graphics/lighting.md`, task 5d): which chunks have
//! shade from rock in others that their builds didn't see ([`Rims`]), levels 0 and 1. The graphics
//! card writes it into their vertices, by the pass that relights after an edit, in the frame a chunk
//! is put in place. Nothing is meshed.
//!
//! A chunk is asked again when one whose shade reaches it arrives or changes; one that only goes
//! changes nothing. Where the shade that comes in is as it was, nothing is sent.
//!
//! **With edits in reach** what is written has to know of edited rock too, which a plan says
//! ([`super::Relight::again`]). Until it is made, a new chunk only gets darker than its build, which
//! saw the edits: so it is never too bright.

use std::{sync::Arc, time::{Duration, Instant}};

use atlas_world::{edits::EditStore, land::{beyond::{reaches, Boxes, Rims}, edited::light_box, relight::packed_land, rim::{Planes, Rim}, LandShadow}, lod::NodeKey};
use bevy::{platform::collections::{HashMap, HashSet}, prelude::*};

use super::{kept::SunKept, Relight, What};
use crate::render::relight::Job;

/// Time a frame for chunks that were there before; new ones are always seen to.
const A_FRAME: Duration = Duration::from_micros(100);

/// The land's shadow over a chunk.
enum Land {
    /// As built: mostly shared with the builds' cache.
    Built(Arc<LandShadow>),
    /// As the card takes it.
    Packed(Arc<[u32]>),
}

struct Lit {
    rim: Arc<Rim>,
    land: Land,
    /// There were edits its build could see; and the edits so far then.
    edits: bool,
    stamp: u64,
    /// The shade that comes in.
    beyond: Option<Arc<Planes>>,
    /// Caps made since, a bit a face: they have the light of the build.
    caps: u8,
}

#[derive(Default)]
pub(crate) struct Suns {
    rims: Rims,
    chunks: HashMap<NodeKey, Lit>,
    fresh: Vec<NodeKey>,
    dirty: HashSet<NodeKey>,
    /// Chunks put in place, those of them others shade, and chunks written again.
    pub(crate) built: usize,
    pub(crate) lit_new: usize,
    pub(crate) lit_again: usize,
}

impl Suns {
    pub(super) fn built(&mut self, key: NodeKey, SunKept { rim, land, edits }: SunKept, stamp: u64) {
        self.built += 1;
        let news = self.rims.insert(key, rim.clone());
        self.changed(key, news);
        self.dirty.remove(&key);
        self.fresh.push(key);
        self.chunks.insert(key, Lit { rim, land: Land::Built(land), edits, stamp, beyond: None, caps: 0 });
    }

    /// A chunk without a surface is put in place.
    pub(super) fn plain(&mut self, key: NodeKey) {
        let news = self.rims.plain(key);
        self.changed(key, news);
    }

    /// A chunk goes, or is built again.
    pub(super) fn gone(&mut self, key: NodeKey) {
        self.chunks.remove(&key);
        self.dirty.remove(&key);
        self.rims.gone(key);
    }

    pub(super) fn edited(&mut self, lo: IVec3, hi: IVec3) {
        self.rims.edited(lo, hi);
    }

    /// All samples are another world's: each chunk is built again.
    pub(super) fn load_over(&mut self) {
        self.rims.clear();
        self.chunks.clear();
        self.fresh.clear();
        self.dirty.clear();
    }

    pub(super) fn cap_made(&mut self, key: NodeKey, face: usize) {
        if let Some(chunk) = self.chunks.get_mut(&key).filter(|c| c.beyond.is_some()) {
            chunk.caps |= 1 << face;
            self.dirty.insert(key);
        }
    }

    fn changed(&mut self, key: NodeKey, news: Boxes) {
        if !news.is_empty() {
            self.dirty.extend(self.chunks.keys().filter(|k| **k != key && news.iter().any(|rock| reaches(*rock, **k))));
        }
    }

    /// A plan has other land for a chunk. The shade that comes into it, which its job needs too.
    pub(super) fn planned(&mut self, key: NodeKey, land: &Arc<[u32]>) -> Option<Arc<Planes>> {
        let chunk = self.chunks.get_mut(&key)?;
        chunk.land = Land::Packed(land.clone());
        chunk.beyond.clone()
    }

    /// Chunks that have shade from others.
    pub(super) fn shaded(&self) -> impl Iterator<Item = NodeKey> + '_ {
        self.chunks.iter().filter(|c| c.1.beyond.is_some()).map(|c| *c.0)
    }

    #[cfg(test)]
    pub(super) fn idle(&self) -> bool {
        self.fresh.is_empty() && self.dirty.is_empty()
    }

    /// Every chunk whose rock counts.
    #[cfg(test)]
    pub(crate) fn sources(&self) -> HashSet<NodeKey> {
        self.rims.keys().collect()
    }

    /// What of a chunk is to be written now, if anything.
    fn ask(&mut self, key: NodeKey) -> Option<What> {
        let chunk = self.chunks.get_mut(&key)?;
        let beyond = self.rims.beyond(key, &chunk.rim);
        let caps = std::mem::take(&mut chunk.caps);
        if beyond != chunk.beyond {
            chunk.beyond = beyond;
            return Some(What::All);
        }
        (caps != 0).then_some(What::Caps(caps))
    }
}

impl Lit {
    fn packed(&mut self) -> Arc<[u32]> {
        if let Land::Built(land) = &self.land {
            self.land = Land::Packed(packed_land(land.casters()));
        }
        let Land::Packed(land) = &self.land else { unreachable!("packed above") };
        land.clone()
    }
}

impl Relight {
    /// Each frame, once the terrain is streamed: the chunks to be written for shade from others.
    pub(super) fn light_suns(&mut self, edits: &EditStore) {
        if self.suns.fresh.is_empty() && self.suns.dirty.is_empty() {
            return;
        }
        let started = Instant::now();
        let fresh = std::mem::take(&mut self.suns.fresh);
        let (news, mut again) = (fresh.len(), 0);
        for key in fresh {
            self.suns.lit_new += self.shade(key, edits, true) as usize;
        }
        let new_ones = started.elapsed();
        let mut dirty: Vec<NodeKey> = self.suns.dirty.iter().copied().collect();
        dirty.sort_unstable_by_key(|k| (k.level, k.index.to_array()));
        for key in dirty {
            if started.elapsed() > new_ones + A_FRAME {
                break;
            }
            self.suns.dirty.remove(&key);
            self.suns.lit_again += self.shade(key, edits, false) as usize;
            again += 1;
        }
        if crate::dev::exp("relightlog") {
            let s = &self.suns;
            info!("sun: {news} new chunks in {:.0} us, {again} asked again in {:.0} us, {} wait; {} known, {} KB; so far {} built, {} of them shaded by others, {} again", new_ones.as_secs_f64() * 1e6, (started.elapsed() - new_ones).as_secs_f64() * 1e6, s.dirty.len(), s.rims.keys().count(), s.rims.bytes() / 1024, s.built, s.lit_new, s.lit_again);
        }
    }

    /// Whether there is anything to write of a chunk.
    fn shade(&mut self, key: NodeKey, edits: &EditStore, first: bool) -> bool {
        let Some(what) = self.suns.ask(key) else { return false };
        let (Some(chunk), Some(lit)) = (self.chunks.get(&key), self.suns.chunks.get_mut(&key)) else { return false };
        let (lo, hi) = light_box(key);
        let edited = lit.edits || edits.edited_in_since(lo, hi, lit.stamp);
        if !edited || first || what != What::All {
            let (land, beyond) = (lit.packed(), lit.beyond.clone());
            self.out.jobs.extend(Self::meshes(chunk, what).map(|(mesh, across)| Job { key, mesh, across, land: land.clone(), rock: None, beyond: beyond.clone(), lowers: edited, first }));
        }
        if edited {
            self.relight_again(key, what);
        }
        true
    }
}
