//! Lines sent out from the eye all round: which chunks are in sight.
//!
//! A frame sends a few hundred, in directions not tried before, half of them beside
//! the last that found something new. A line goes from chunk to chunk, asks each
//! one's [`Words`], and ends at rock or at a chunk not known yet, which is asked for. A
//! chunk met is in sight; it keeps the point it was met at, and is looked at again there
//! before its time is up. So what is out of sight costs nothing, and nothing has to
//! be worked out when chunks come, go or are dug.

#[cfg(target_arch = "x86_64")]
mod eight;
mod line;
mod look;
mod through;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_mesh::Masks;
use atlas_voxel::size::PER_UNIT;
use atlas_world::lod::NodeKey;

use crate::{crests::Crests, grid::Grid, words::Words, CELLS};

/// What is known of a chunk.
#[derive(PartialEq, Eq)]
pub enum Known {
    Air,
    Rock,
    Surface(Arc<Words>, Crests),
}

impl Known {
    /// From a chunk's samples; all solid or all air without.
    pub fn of(masks: Result<&Masks, bool>) -> Self {
        match masks {
            Ok(m) => Known::Surface(Arc::new(Words::of(m)), Crests::of(m)),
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
    /// Samples a second.
    pub velocity: Vec3,
    /// Where it looks, and how far to each side (the tangent of the angle): half the
    /// lines go there. All round otherwise.
    pub facing: Option<(Vec3, f32)>,
}

impl Eyes {
    /// What is in sight from here in this many seconds is drawn already.
    const SOON: f32 = 0.15;
    /// The eye may be anywhere on its way within this many seconds, or this far off it.
    const CLOSE: (f32, f32) = (0.6, 3.0 * PER_UNIT);
    /// What is in sight from the way ahead, this many seconds on and at most so many
    /// units, and from this far round the eye, is kept or built.
    const AHEAD: (f32, f32) = (2.0, 200.0 * PER_UNIT);
    pub const ROUND: f32 = 16.0 * PER_UNIT;
    /// And this far up: from higher most comes into sight at once.
    const UP: f32 = 40.0 * PER_UNIT;
    /// While the eye rests, chunks not known are asked for from this far round it: what is
    /// known is built when it comes into view, not one after another as each is seen past.
    const WIDER: f32 = 90.0 * PER_UNIT;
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

/// How far on a line steps so as to be past a chunk's side. As much more for small voxels as places
/// far off have more samples before the point, and so fewer digits behind it.
const HAIR: f32 = 1e-3 * if PER_UNIT > 1.0 { PER_UNIT } else { 1.0 };

/// Directions that found something new, kept to look beside.
const LEADS: usize = 64;

/// How the eye lies to the rock. Rock isn't drawn from behind: an eye behind the mesh sees
/// out through it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rock {
    /// In a solid sample's cube, so behind the mesh.
    In,
    /// In air, less than a cell from a solid sample: before the mesh or behind it, which
    /// samples don't tell. Lines go both ways.
    Beside,
    Away,
}

/// What a line finds at a chunk of the grid.
enum Here {
    Unknown,
    Air,
    Rock,
    Surface(Arc<Words>, Crests),
}

pub struct Fan {
    pub known: HashMap<NodeKey, Known>,
    pub met: HashMap<NodeKey, Met>,
    /// Per chunk met, when each of its eighths last was (`x + 2 y + 4 z`): which of the chunks
    /// that are to take its place something is seen of.
    parts: HashMap<NodeKey, [f32; 8]>,
    /// The chunks with surface that lines from the eye went through.
    through: through::Through,
    /// Chunks a line got to that aren't known, and when.
    pub asked: HashMap<NodeKey, f32>,
    keys: Vec<NodeKey>,
    /// Per chunk of `keys`: what lines find there; brought up to date when changed.
    here: Vec<Here>,
    stale: bool,
    grid: Grid,
    /// `here` and `grid` as `eight.rs` reads them. The roots point into the words `here` holds:
    /// both are made anew together ([`Fan::flatten`]).
    #[cfg(target_arch = "x86_64")]
    flat: Vec<eight::Flat>,
    #[cfg(target_arch = "x86_64")]
    roots: Vec<crate::words::Root>,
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
    /// Kept from pass to pass for its room.
    events: Vec<line::Event>,
}

impl Default for Fan {
    fn default() -> Self {
        Fan { known: HashMap::default(), met: HashMap::default(), parts: HashMap::default(), through: Default::default(), asked: HashMap::default(), keys: Vec::new(), here: Vec::new(), stale: true, grid: Grid::default(), #[cfg(target_arch = "x86_64")] flat: Vec::new(), #[cfg(target_arch = "x86_64")] roots: Vec::new(), leads: Vec::new(), lead: 0, aim: 0, eye: Vec3::INFINITY, still: f32::INFINITY, set_off: f32::NEG_INFINITY, count: 0, turn: 0, random: 0x9e37_79b9, lines: 0, events: Vec::new() }
    }
}

impl Fan {
    /// The eye moved if by more than this.
    const STILL: f32 = 0.05 * PER_UNIT;

    /// The ground changed: nothing seen before counts for longer than it holds.
    pub fn changed(&mut self, now: f32) {
        self.end_rest(now);
    }

    /// The eye moved or the ground changed. What was in sight because the eye rested is so no
    /// longer; it keeps the time to be looked at again, or it would be gone at once.
    ///
    /// That time lies before `still`. At `now` it would count as met since, and one out of
    /// sight would be put off again each time the eye moves, and never go.
    fn end_rest(&mut self, now: f32) {
        for m in self.met.values_mut().filter(|m| m.at >= self.still) {
            m.at = m.at.max(now - AGAIN);
        }
        for at in self.parts.values_mut().flatten().filter(|at| **at >= self.still) {
            *at = at.max(now - AGAIN);
        }
        self.through.end_rest(self.still, now);
        self.still = now;
    }

    /// A chunk's samples are known, or known anew (dug).
    pub fn learned(&mut self, key: NodeKey, known: Known) {
        self.asked.remove(&key);
        self.known.insert(key, known);
        self.stale = true;
    }

    fn refresh(&mut self) {
        self.stale = false;
        self.here = self.keys.iter().map(|k| match self.known.get(k) {
            None => Here::Unknown,
            Some(Known::Air) => Here::Air,
            Some(Known::Rock) => Here::Rock,
            Some(Known::Surface(m, crests)) => Here::Surface(m.clone(), *crests),
        }).collect();
        self.through.keep(|i| matches!(self.here[i], Here::Surface(..)));
        #[cfg(target_arch = "x86_64")]
        self.flatten();
    }

    pub fn forget(&mut self, key: NodeKey) {
        self.known.remove(&key);
        self.met.remove(&key);
        self.parts.remove(&key);
        self.stale = true;
    }

    /// The chunks lines go through changed.
    pub fn set_chunks(&mut self, keys: impl IntoIterator<Item = NodeKey>, eye: Vec3) {
        let old = std::mem::replace(&mut self.keys, keys.into_iter().collect());
        self.through.carry(&old, &self.keys);
        self.grid = Grid::new(&self.keys, eye);
        self.stale = true;
    }

    /// Whether a line from round the eye met a chunk within `secs`.
    pub fn near_within(&self, key: NodeKey, now: f32, secs: f32) -> bool {
        self.met.get(&key).is_some_and(|m| now - m.near.max(m.at) <= secs || m.near.max(m.at) >= self.still)
    }

    /// How `p` lies to the rock, as far as is known.
    fn rock_round(&mut self, p: Vec3) -> Rock {
        if self.stale {
            self.refresh();
        }
        let Some(c) = self.grid.find(p - self.grid.origin.as_vec3(), 0) else { return Rock::Away };
        let at = (p - self.grid.origin.as_vec3() - c.lo) * (CELLS as f32 / c.size);
        match &self.here[c.id] {
            Here::Rock => Rock::In,
            Here::Surface(m, _) if m.solid_at(at) => Rock::In,
            Here::Surface(m, _) if m.solid_by(at) => Rock::Beside,
            _ => Rock::Away,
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

    /// The eighths of the chunks met that a line got to within `secs`, a bit each.
    pub fn parts(&self, now: f32, secs: f32) -> HashMap<NodeKey, u8> {
        self.parts.iter().map(|(k, at)| (*k, (0..8).fold(0, |b, i| b | ((now - at[i] <= secs || at[i] >= self.still) as u8) << i))).collect()
    }

    /// The chunks with surface that a line from the eye went through and out of again within
    /// `secs`, or while the eye rests, and how high the lowest of those lines was over the chunk's
    /// lower side: what stands as high is in sight, whether the ground is met or not. As of the
    /// last [`Fan::look`].
    pub fn seen_through(&self, now: f32, secs: f32) -> impl Iterator<Item = (NodeKey, f32)> + '_ {
        (0..self.keys.len()).filter_map(move |i| Some((self.keys[i], self.through.low(i, self.still, now, secs)?)))
    }

    pub fn bytes(&self) -> usize {
        self.known.values().map(|k| if let Known::Surface(m, _) = k { m.bytes() + size_of::<Crests>() } else { 0 }).sum::<usize>()
    }
}
