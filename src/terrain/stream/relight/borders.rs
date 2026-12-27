//! Light that crosses the borders of chunks, and torches' (`docs/plans/graphics/lighting.md`,
//! "Light across chunk borders, and torches"): which chunks the graphics card is to light anew,
//! levels 0 and 1. It spreads the light; here is only said from what ([`Around`]).
//!
//! A chunk is lit as built, by its own samples, until something asks for more: light may come in
//! through a border, or its columns don't have open sky over them, or a torch is near. So open
//! land costs nothing. Then it is asked again whenever a chunk it depends on arrives or changes,
//! whatever the order; one that only goes changes nothing. A new chunk is seen to in the frame it
//! is put in place, before it is drawn.

use std::{collections::VecDeque, sync::Arc, time::{Duration, Instant}};

use atlas_world::{around::{as_built, comes_in, halves_of, Around, Ground, Known, Shape, What, LEVEL, REACH}, lod::NodeKey, terrain::CHUNK};
use bevy::{platform::collections::{HashMap, HashSet}, prelude::*};

use super::{super::make::occlusion_of, Change, Relight, Support, What as Meshes};
use crate::render::{light::torches::flame, relight::{Light, LightJob}};

/// Chunks out of sight whose samples stay on the card, 32 KB each: those with dark places. When
/// they, or those beside them, are built again their light is right at once.
const REMEMBERED: usize = 64;

/// Time a frame for chunks that were there before; new ones are always seen to.
const A_FRAME: Duration = Duration::from_micros(300);

/// A chunk's light, as far as it is known here.
struct Lit {
    shape: Arc<Shape>,
    /// The chunks its light was worked out from, and what each was; `None`: not asked yet.
    saw: Option<Vec<(NodeKey, u64)>>,
    /// The halves its light depends on ([`Around::of`]).
    minds: u64,
    /// What the sky light the card wrote came from ([`comes_in`]); `None`: it has its build's.
    sky: Option<u64>,
    /// The torches near it, as the sample cells their flames are in. The card wrote theirs.
    torches: Vec<IVec3>,
    /// Caps made since, a bit a face: they have the light of the build.
    caps: u8,
}

impl Lit {
    /// Nothing but cover over it can change its light.
    fn is_open_land(&self) -> bool {
        self.shape.takes == 0 && !self.is_written()
    }

    /// Whether the card gave it other light than its build did.
    fn is_written(&self) -> bool {
        self.sky.is_some() || !self.torches.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct Borders {
    known: Known,
    chunks: HashMap<NodeKey, Lit>,
    remembered: VecDeque<NodeKey>,
    fresh: Vec<NodeKey>,
    dirty: HashSet<NodeKey>,
    torches: Vec<Vec3>,
    /// Chunks put in place, those of them that needed the card, and chunks asked again.
    pub(crate) built: usize,
    pub(crate) lit_new: usize,
    pub(crate) lit_again: usize,
}

/// The sample cell of a chunk's buffer a torch's flame is in, if its light may reach the chunk.
fn cell(key: NodeKey, torch: Vec3) -> Option<IVec3> {
    let c = (flame(torch).floor().as_ivec3() - key.sample_origin()).div_euclid(IVec3::splat(key.step()));
    (c.cmpgt(IVec3::splat(-REACH)).all() && c.cmplt(IVec3::splat(CHUNK as i32 - 2 + REACH)).all()).then_some(c)
}

impl Borders {
    /// A chunk with a surface is put in place.
    pub(super) fn built(&mut self, key: NodeKey, shape: Arc<Shape>, solid: Box<[u64]>, out: &mut Vec<Change>) {
        self.built += 1;
        self.remembered.retain(|k| *k != key);
        if self.known.insert(key, What::Shape(shape.clone())) {
            out.push(Change::Solid(key, solid));
            self.changed(key);
        }
        self.dirty.remove(&key);
        self.fresh.push(key);
        self.chunks.insert(key, Lit { shape, saw: None, minds: u64::MAX, sky: None, torches: Vec::new(), caps: 0 });
    }

    /// A chunk without a surface is put in place. It need be known only if it is `news`, that is,
    /// other than the generator's height has it, or if it had a surface that others were lit by.
    fn plain(&mut self, key: NodeKey, solid: bool, news: bool, out: &mut Vec<Change>) {
        self.remembered.retain(|k| *k != key);
        self.forget(key, out);
        let was_seen = || self.chunks.values().any(|c| c.saw.iter().flatten().any(|s| s.0 == key));
        if (news || was_seen()) && self.known.insert(key, What::All(solid)) {
            self.changed(key);
        }
    }

    /// A chunk goes, or is built again.
    pub(super) fn gone(&mut self, key: NodeKey, out: &mut Vec<Change>) {
        self.chunks.remove(&key);
        self.dirty.remove(&key);
        match self.known.get(key) {
            Some(What::Shape(shape)) if shape.takes != 0 => {
                self.remembered.retain(|k| *k != key);
                self.remembered.push_back(key);
                if self.remembered.len() > REMEMBERED {
                    let oldest = self.remembered.pop_front().expect("more than none");
                    self.forget(oldest, out);
                }
            }
            Some(_) => self.forget(key, out),
            None => {}
        }
    }

    fn forget(&mut self, key: NodeKey, out: &mut Vec<Change>) {
        if let Some(What::Shape(_)) = self.known.remove(key) {
            out.push(Change::Gone(key));
        }
    }

    /// The samples `lo..=hi` changed: of chunks that aren't there nothing is known any more.
    pub(super) fn edited(&mut self, lo: IVec3, hi: IVec3, out: &mut Vec<Change>) {
        let read = |k: &NodeKey| {
            let from = k.sample_origin();
            from.cmple(hi).all() && (from + CHUNK as i32 * k.step()).cmpgt(lo).all()
        };
        let (old, kept): (VecDeque<NodeKey>, _) = std::mem::take(&mut self.remembered).into_iter().partition(read);
        self.remembered = kept;
        old.into_iter().for_each(|k| self.forget(k, out));
    }

    /// All samples are another world's: each chunk is built again.
    pub(super) fn load_over(&mut self, out: &mut Vec<Change>) {
        std::mem::take(&mut self.remembered).into_iter().for_each(|k| self.forget(k, out));
        self.known = Known::default();
        self.chunks.clear();
        self.fresh.clear();
        self.dirty.clear();
    }

    pub(super) fn cap_made(&mut self, key: NodeKey, face: usize) {
        if let Some(chunk) = self.chunks.get_mut(&key).filter(|c| c.is_written()) {
            chunk.caps |= 1 << face;
            self.dirty.insert(key);
        }
    }

    /// Chunks the card gave other light than their builds.
    pub(super) fn written(&self) -> impl Iterator<Item = NodeKey> + '_ {
        self.chunks.iter().filter(|c| c.1.is_written()).map(|c| *c.0)
    }

    #[cfg(test)]
    pub(super) fn idle(&self) -> bool {
        self.fresh.is_empty() && self.dirty.is_empty()
    }

    /// Every chunk known, or that was when one that is there was lit.
    #[cfg(test)]
    pub(super) fn sources(&self) -> HashSet<NodeKey> {
        let saw = self.chunks.values().flat_map(|c| c.saw.iter().flatten().map(|s| s.0));
        self.known.keys().chain(saw).collect()
    }

    #[cfg(test)]
    pub(super) fn sources_of(&self, key: NodeKey) -> Vec<NodeKey> {
        let saw = self.chunks[&key].saw.iter().flatten().map(|s| s.0);
        self.known.keys().chain(saw).collect::<HashSet<_>>().into_iter().collect()
    }

    /// Another chunk is known, or known as another: those whose light may depend on it are asked
    /// again. That is all below it, as it may cover them.
    fn changed(&mut self, key: NodeKey) {
        let (lo, hi) = (key.min(), key.max());
        for (&k, chunk) in self.chunks.iter().filter(|c| *c.0 != key) {
            // It may cover the chunk, or lie where light may come from.
            let (from, to) = (k.sample_origin(), k.sample_origin() + CHUNK as i32 * k.step());
            let over = hi.y >= to.y && lo.xz().cmplt(to.xz()).all() && hi.xz().cmpgt(from.xz()).all();
            let minds = if chunk.is_open_land() { 0 } else { chunk.minds };
            let near = || {
                let (from, to) = (from - REACH * k.step(), to + REACH * k.step());
                minds != 0 && hi.cmpgt(from).all() && lo.xz().cmplt(to.xz()).all() && (hi.y > to.y || halves_of(k, key) & minds != 0)
            };
            if over || near() {
                self.dirty.insert(k);
            }
        }
    }

    /// The torches there are now: those that came or went since.
    fn set_torches(&mut self, torches: &[Vec3]) -> Vec<Vec3> {
        if self.torches == torches {
            return Vec::new();
        }
        let old = std::mem::replace(&mut self.torches, torches.to_vec());
        torches.iter().filter(|t| !old.contains(t)).chain(old.iter().filter(|t| !torches.contains(t))).copied().collect()
    }

    /// What the card is to do for a chunk now: sky light, torch light, from what is round it.
    fn ask(&mut self, key: NodeKey, ground: &Ground) -> Option<([bool; 2], Arc<Around>)> {
        let chunk = self.chunks.get_mut(&key)?;
        let torches: Vec<IVec3> = self.torches.iter().filter_map(|t| cell(key, *t)).collect();
        let caps = std::mem::take(&mut chunk.caps) != 0;
        let covered = !as_built(key, &chunk.shape, &self.known, ground);
        let (through, near) = comes_in(key, &chunk.shape, &mut self.known, ground);
        // Whose samples can matter: torch light comes in anywhere, sky light where there is little.
        chunk.minds = if covered || !torches.is_empty() { u64::MAX } else { chunk.shape.takes };
        if !covered && through.is_none() && torches.is_empty() && !chunk.is_written() {
            chunk.saw = Some(near);
            return None;
        }
        let around = Around::of(key, &self.known, ground, chunk.minds);
        // One that went is no news: its light is still right.
        let news = chunk.saw.as_ref().is_none_or(|saw| around.saw.iter().any(|s| !saw.contains(s)));
        if !news && !caps && torches == chunk.torches {
            return None;
        }
        let sky = if covered { Some(around.saw.iter().fold(around.sky_number(), |h, s| h.wrapping_add(s.1))) } else { through.map(|t| t ^ around.sky_number()) };
        let wants = [sky != chunk.sky || caps && sky.is_some(), torches != chunk.torches || (news || caps) && !torches.is_empty()];
        (chunk.saw, chunk.sky, chunk.torches) = (Some(around.saw.clone()), sky, torches);
        (wants != [false; 2]).then(|| (wants, Arc::new(around)))
    }
}

impl Relight {
    pub(in crate::terrain::stream) fn plain(&mut self, key: NodeKey, solid: bool, news: bool) {
        if self.support == Support::Card {
            self.borders.plain(key, solid, news, &mut self.out.changes);
            self.suns.plain(key);
        }
    }

    /// The chunks near a torch that came or went since the last call, by those there are now.
    pub(super) fn torches_changed(&mut self, torches: &[Vec3]) -> Vec<NodeKey> {
        let other = self.borders.set_torches(torches);
        self.chunks.keys().filter(|k| other.iter().any(|t| cell(**k, *t).is_some())).copied().collect()
    }

    /// The flames a build is to give the light of: none but where the card can't.
    pub(in crate::terrain::stream) fn torches_to_build(&self, key: NodeKey) -> Vec<IVec3> {
        let build = self.support == Support::Rebuild && key.level <= LEVEL;
        self.borders.torches.iter().filter(|_| build).filter_map(|t| cell(key, *t)).collect()
    }

    /// Each frame, once the terrain is streamed: what the card is to spread. Those `near` a torch
    /// that came or went are asked again.
    pub(super) fn light_borders(&mut self, ground: &Ground, near: Vec<NodeKey>) {
        self.borders.dirty.extend(near);
        if self.borders.fresh.is_empty() && self.borders.dirty.is_empty() {
            return;
        }
        let started = Instant::now();
        let fresh = std::mem::take(&mut self.borders.fresh);
        let (news, mut again) = (fresh.len(), 0);
        for key in fresh {
            self.light(key, ground, true);
        }
        let new_ones = started.elapsed();
        let mut dirty: Vec<NodeKey> = self.borders.dirty.iter().copied().collect();
        dirty.sort_unstable_by_key(|k| (k.level, k.index.to_array()));
        for key in dirty {
            if started.elapsed() > new_ones + A_FRAME {
                break;
            }
            self.borders.dirty.remove(&key);
            self.light(key, ground, false);
            again += 1;
        }
        if crate::dev::exp("relightlog") {
            let b = &self.borders;
            info!("light: {news} new chunks in {:.0} us, {again} asked again in {:.0} us, {} wait; {} known, {} remembered; so far {} built, {} of them lit by the card, {} again", new_ones.as_secs_f64() * 1e6, (started.elapsed() - new_ones).as_secs_f64() * 1e6, b.dirty.len(), b.known.len(), b.remembered.len(), b.built, b.lit_new, b.lit_again);
        }
    }

    fn light(&mut self, key: NodeKey, ground: &Ground, first: bool) {
        let Some((wants, around)) = self.borders.ask(key, ground) else { return };
        let (Some(chunk), Some(lit)) = (self.chunks.get(&key), self.borders.chunks.get(&key)) else { return };
        let meshes: Arc<[_]> = Self::meshes(chunk, Meshes::All).collect();
        for (kind, _) in [Light::Sky, Light::Torch].into_iter().zip(wants).filter(|(_, wants)| *wants) {
            let torches = if kind == Light::Torch { lit.torches.clone() } else { Vec::new() };
            self.out.lights.push(LightJob { key, kind, meshes: meshes.clone(), around: around.clone(), torches, occlusion: occlusion_of(key.level), first });
        }
        if first { self.borders.lit_new += 1 } else { self.borders.lit_again += 1 }
    }
}
