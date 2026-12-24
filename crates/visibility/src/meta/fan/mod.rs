//! Lines sent out from the eye all round: which chunks are in sight.
//!
//! A frame sends a few hundred, in directions not tried before, half of them beside
//! the last that found something new. A line goes from chunk to chunk, asks each
//! one's metadata, and ends at rock or at a chunk not known yet, which is asked for. A
//! chunk met is in sight; it keeps the point it was met at, and is looked at again there
//! before its time is up. So what is out of sight costs nothing, and nothing has to
//! be worked out when chunks come, go or are dug.

mod line;
mod look;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_mesh::Masks;
use atlas_world::lod::NodeKey;

use super::{canopy::Canopy, crests::Crests, grid::Grid, Meta, CELLS};

/// What is known of a chunk.
#[derive(PartialEq, Eq)]
pub enum Known<M> {
    Air,
    Rock,
    Surface(Arc<M>, Crests),
}

impl<M: Meta> Known<M> {
    pub fn of(masks: Result<&Masks, bool>) -> Self {
        match masks {
            Ok(m) => Known::Surface(Arc::new(M::of(m)), Crests::of(m)),
            Err(true) => Known::Rock,
            Err(false) => Known::Air,
        }
    }
}

/// When, and where, a chunk was last met.
#[derive(Clone, Copy, Debug)]
pub struct Met {
    /// From where the eye is, or is about to be.
    pub at: f32,
    /// From anywhere near it, or where it is going: worth having.
    pub near: f32,
    /// From where the eye may be in a moment: drawn already, while it moves.
    pub close: f32,
    pub point: Vec3,
    /// When its point was last looked at in vain, how often.
    tries: u8,
}

/// How long a chunk is in sight after a line met it, and how long before it is
/// looked at again (seconds).
pub const HOLD: f32 = 1.0;
const AGAIN: f32 = 0.25;

/// How long one met from close by is drawn, while the eye moves.
const SOON: f32 = 0.8;

/// Setting off from rest, much comes into sight before lines from the eye can say so: for
/// this long all that is near is drawn.
const SET_OFF: f32 = 0.6;

/// Of the lines a frame, one in so many goes to a chunk known and not met: to a place where
/// it has surface, by chance. A crest that only just stands into a chunk is a sliver
/// few lines hit unaimed.
const AIMED: usize = 4;

/// The eyes of a frame.
#[derive(Clone, Copy, Debug)]
pub struct Eyes {
    pub now: Vec3,
    /// Units a second.
    pub velocity: Vec3,
    /// Where it looks, and how far to each side (the tangent of the angle): half the
    /// lines go there. All round otherwise.
    pub facing: Option<(Vec3, f32)>,
}

impl Eyes {
    /// What is in sight from here in this many seconds is drawn already.
    const SOON: f32 = 0.15;
    /// The eye may be anywhere on its way within this many seconds, or this far off it.
    const CLOSE: (f32, f32) = (0.6, 3.0);
    /// What is in sight from the way ahead, this many seconds on and at most so many
    /// units, and from this far round the eye, is kept or built.
    const AHEAD: (f32, f32) = (2.0, 200.0);
    pub const ROUND: f32 = 16.0;
    /// And this far up: from higher most comes into sight at once.
    const UP: f32 = 40.0;
    /// While the eye rests, chunks not known are asked for from this far round it: what is
    /// known is built when it comes into view, not one after another as each is seen past.
    const WIDER: f32 = 90.0;
}

/// What a line is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum For {
    /// What is in sight.
    Sight,
    /// What is in sight in a moment.
    Close,
    /// What may be soon.
    Near,
    /// What lies about: chunks not known are asked for, nothing is met.
    Know,
    /// Whether the way is free.
    Way,
}

/// Directions that found something new, kept to look beside.
const LEADS: usize = 64;

/// What a line finds at a chunk of the grid.
enum Here<M> {
    Unknown,
    Air,
    Rock,
    Surface(Arc<M>, Option<Arc<Masks>>, f32, Crests),
}

pub struct Fan<M> {
    pub known: HashMap<NodeKey, Known<M>>,
    pub met: HashMap<NodeKey, Met>,
    /// Chunks a line got to that aren't known, and when.
    pub asked: HashMap<NodeKey, f32>,
    /// Samples of the chunks lines pass close to the surface of, and when one last did:
    /// the second tier. Without [`Fan::tiers`] none are kept.
    pub fine: HashMap<NodeKey, (Arc<Masks>, f32)>,
    /// What stands on the ground of chunks that have trees or grass.
    pub canopies: HashMap<NodeKey, Arc<Canopy>>,
    pub tiers: bool,
    pub meets: f32,
    keys: Vec<NodeKey>,
    /// Per chunk of `keys`: what lines find there; brought up to date when changed.
    here: Vec<Here<M>>,
    tall: Vec<Option<Arc<Canopy>>>,
    stale: bool,
    grid: Grid,
    leads: Vec<Vec3>,
    lead: usize,
    aim: usize,
    /// Where the eye is, and since when: what was seen from here is in sight as long as
    /// it stays and nothing changes.
    eye: Vec3,
    still: f32,
    /// When it last set off after a rest.
    set_off: f32,
    count: u32,
    turn: u32,
    random: u32,
    pub lines: usize,
}

impl<M> Default for Fan<M> {
    fn default() -> Self {
        Fan { known: HashMap::default(), met: HashMap::default(), asked: HashMap::default(), fine: HashMap::default(), canopies: HashMap::default(), tiers: false, meets: super::fine::MEETS, keys: Vec::new(), here: Vec::new(), tall: Vec::new(), stale: true, grid: Grid::default(), leads: Vec::new(), lead: 0, aim: 0, eye: Vec3::INFINITY, still: f32::INFINITY, set_off: f32::NEG_INFINITY, count: 0, turn: 0, random: 0x9e37_79b9, lines: 0 }
    }
}

impl<M: Meta> Fan<M> {
    /// The eye moved if by more than this.
    const STILL: f32 = 0.05;

    /// The ground changed: nothing seen before counts for longer than it holds.
    pub fn changed(&mut self, now: f32) {
        self.still = now;
    }

    /// A chunk's samples are known, or known anew (dug): all solid or all air without
    /// masks.
    pub fn learn(&mut self, key: NodeKey, masks: Result<&Masks, bool>) {
        self.learned(key, Known::of(masks));
    }

    /// The same, made elsewhere ([`Known::of`]).
    pub fn learned(&mut self, key: NodeKey, known: Known<M>) {
        self.asked.remove(&key);
        self.known.insert(key, known);
        self.stale = true;
    }

    /// A chunk's samples, for as long as lines pass close to its surface.
    pub fn lend(&mut self, key: NodeKey, masks: Arc<Masks>, now: f32) {
        if self.tiers {
            self.fine.insert(key, (masks, now));
            self.stale = true;
        }
    }

    /// Drops samples no line needed for `secs`.
    pub fn drop_fine(&mut self, now: f32, secs: f32) {
        let before = self.fine.len();
        let (met, still) = (&self.met, self.still);
        // One whose mesh is kept keeps them too: it isn't built again to have them.
        let kept = |k: &NodeKey| met.get(k).is_some_and(|m| now - m.near.max(m.at) <= secs || m.near.max(m.at) >= still);
        // Nor does an eye at rest ask again and again for what a rare line passes.
        self.fine.retain(|k, f| now - f.1 <= secs || f.1 >= still || kept(k));
        self.stale |= self.fine.len() != before;
    }

    fn refresh(&mut self) {
        self.stale = false;
        self.tall = self.keys.iter().map(|k| self.canopies.get(k).cloned()).collect();
        self.here = self.keys.iter().map(|k| match self.known.get(k) {
            None => Here::Unknown,
            Some(Known::Air) => Here::Air,
            Some(Known::Rock) => Here::Rock,
            Some(Known::Surface(m, crests)) => Here::Surface(m.clone(), self.fine.get(k).map(|f| f.0.clone()), f32::NEG_INFINITY, *crests),
        }).collect();
    }

    pub fn forget(&mut self, key: NodeKey) {
        self.known.remove(&key);
        self.met.remove(&key);
        self.fine.remove(&key);
        self.canopies.remove(&key);
        self.stale = true;
    }

    /// What stands on a chunk's ground now.
    pub fn grown(&mut self, key: NodeKey, canopy: Option<Canopy>) {
        match canopy {
            Some(c) => self.canopies.insert(key, Arc::new(c)),
            None => self.canopies.remove(&key),
        };
        self.stale = true;
    }

    /// The chunks lines go through changed.
    pub fn set_chunks(&mut self, keys: impl IntoIterator<Item = NodeKey>, eye: Vec3) {
        self.keys.clear();
        self.keys.extend(keys);
        self.grid = Grid::new(&self.keys, eye);
        self.stale = true;
    }

    /// Whether a line from round the eye met a chunk within `secs`.
    pub fn near_within(&self, key: NodeKey, now: f32, secs: f32) -> bool {
        self.met.get(&key).is_some_and(|m| now - m.near.max(m.at) <= secs || m.near.max(m.at) >= self.still)
    }

    /// Whether `p` is in rock or right beside it, as far as is known: an eye there may see
    /// through the ground from behind.
    pub fn in_rock(&mut self, p: Vec3) -> bool {
        if self.stale {
            self.refresh();
        }
        let Some(c) = self.grid.find(p - self.grid.origin.as_vec3(), 0) else { return false };
        let at = (p - self.grid.origin.as_vec3() - c.lo) * (CELLS as f32 / c.size);
        match &self.here[c.id] {
            Here::Rock => true,
            Here::Surface(m, fine, ..) => m.solid_by(at, fine.as_deref()),
            _ => false,
        }
    }

    /// Whether to draw a chunk: a line from the eye met it, or, while the eye moves, one
    /// from close by did just now (it may be in sight before a line from the eye says so).
    pub fn draws(&self, key: NodeKey, now: f32) -> bool {
        self.met_within(key, now, HOLD) || (now - self.still <= HOLD && self.met.get(&key).is_some_and(|m| now - m.close <= SOON || (now - self.set_off <= SET_OFF && now - m.near <= HOLD)))
    }

    /// Whether a line from the eye met a chunk within `secs`.
    pub fn met_within(&self, key: NodeKey, now: f32, secs: f32) -> bool {
        self.met.get(&key).is_some_and(|m| now - m.at <= secs || m.at >= self.still)
    }

    pub fn bytes(&self) -> usize {
        self.known.values().map(|k| if let Known::Surface(m, _) = k { m.bytes() + size_of::<Crests>() } else { 0 }).sum::<usize>() + self.fine.len() * 64 * 64 * 8 + self.canopies.len() * size_of::<Canopy>()
    }
}
