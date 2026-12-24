//! Lines sent out from the eye all round: which chunks are in sight.
//!
//! A frame sends a few hundred, in directions not tried before, half of them beside
//! the last that found something new. A line goes from chunk to chunk, asks each
//! one's metadata, and ends at rock or at a chunk not known yet, which is asked for. A
//! chunk met is in sight; it keeps the point it was met at, and is looked at again there
//! before its time is up. So what is out of sight costs nothing, and nothing has to
//! be worked out when chunks come, go or are dug.

use std::sync::Arc;

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_mesh::Masks;
use atlas_world::lod::NodeKey;

use super::{canopy::{Canopy, OVER}, crests::Crests, grid::Grid, Meta, CELLS};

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
    /// By a line from ground in sight to the sun: it shades what is seen.
    pub shade: f32,
    pub point: Vec3,
    /// When its point was last looked at in vain, how often.
    tries: u8,
}

/// How long a chunk is in sight after a line met it, and how long before it is
/// looked at again (seconds).
pub const HOLD: f32 = 1.0;
const AGAIN: f32 = 0.25;

/// How long one met from close by is drawn, while the eye moves.
const SOON: f32 = 0.3;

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
    /// What is in sight from the way ahead, this many seconds on and at most so many
    /// units, and from this far round the eye, is kept or built.
    const AHEAD: (f32, f32) = (2.0, 200.0);
    pub const ROUND: f32 = 16.0;
    /// While the eye rests, chunks not known are asked for from this far round it: what is
    /// known is built when it comes into view, not one after another as each is seen past.
    const WIDER: f32 = 90.0;
}

/// What a line is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum For {
    /// What is in sight.
    Sight,
    /// What may be soon.
    Near,
    /// What stands between the ground in sight and the sun.
    Shade,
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
    /// The way to the sun, and how far from the eye its shadows are drawn, for chunks of
    /// levels below the last (none coarser casts any).
    pub sun: Option<(Vec3, f32, u8)>,
    leads: Vec<Vec3>,
    lead: usize,
    aim: usize,
    /// Where the eye is, and since when: what was seen from here is in sight as long as
    /// it stays and nothing changes.
    eye: Vec3,
    still: f32,
    count: u32,
    turn: u32,
    random: u32,
    /// Where the last line stopped, just short of it.
    end: Option<Vec3>,
    pub lines: usize,
}

impl<M> Default for Fan<M> {
    fn default() -> Self {
        Fan { known: HashMap::default(), met: HashMap::default(), asked: HashMap::default(), fine: HashMap::default(), canopies: HashMap::default(), tiers: false, meets: super::fine::MEETS, keys: Vec::new(), here: Vec::new(), tall: Vec::new(), stale: true, grid: Grid::default(), sun: None, leads: Vec::new(), lead: 0, aim: 0, eye: Vec3::INFINITY, still: f32::INFINITY, count: 0, turn: 0, random: 0x9e37_79b9, end: None, lines: 0 }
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
        let kept = |k: &NodeKey| met.get(k).is_some_and(|m| now - m.near.max(m.at).max(m.shade) <= secs || m.at >= still);
        self.fine.retain(|k, f| now - f.1 <= secs || kept(k));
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
        self.met.get(&key).is_some_and(|m| now - m.near.max(m.at) <= secs || m.at >= self.still)
    }

    /// Whether a chunk's mesh is worth having: met from round the eye, or in the sun's way,
    /// within `secs`.
    pub fn keeps(&self, key: NodeKey, now: f32, secs: f32) -> bool {
        self.near_within(key, now, secs) || self.met.get(&key).is_some_and(|m| now - m.shade <= secs)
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
        self.met_within(key, now, HOLD) || (now - self.still <= HOLD && self.near_within(key, now, SOON))
    }

    /// Whether a line from the eye met a chunk within `secs`.
    pub fn met_within(&self, key: NodeKey, now: f32, secs: f32) -> bool {
        self.met.get(&key).is_some_and(|m| now - m.at <= secs || m.at >= self.still)
    }

    pub fn bytes(&self) -> usize {
        self.known.values().map(|k| if let Known::Surface(m, _) = k { m.bytes() + size_of::<Crests>() } else { 0 }).sum::<usize>() + self.fine.len() * 64 * 64 * 8 + self.canopies.len() * size_of::<Canopy>()
    }

    fn random(&mut self) -> f32 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        (self.random >> 8) as f32 / (1 << 24) as f32
    }

    /// The next direction of an even spread over the sphere that never ends.
    fn next(&mut self) -> Vec3 {
        self.count = self.count.wrapping_add(1);
        let part = |step: u32| self.count.wrapping_mul(step) as f32 / u32::MAX as f32;
        // 1/g and 1/g², g the plastic number, in 32 bits.
        let (y, turn) = (1.0 - 2.0 * part(3_242_174_889), part(2_447_445_414) * std::f32::consts::TAU);
        let r = (1.0 - y * y).max(0.0).sqrt();
        Vec3::new(r * turn.cos(), y, r * turn.sin())
    }

    /// Sends a frame's lines.
    pub fn look(&mut self, eyes: Eyes, now: f32, lines: usize) {
        let eye = eyes.now;
        if !self.grid.covers(eye) {
            self.grid = Grid::new(&self.keys, eye);
        }
        if self.stale {
            self.refresh();
        }
        if self.eye.distance(eye) > Self::STILL {
            (self.eye, self.still) = (eye, now);
        }
        let still = self.still;
        self.lines = 0;
        self.turn = self.turn.wrapping_add(1);
        // Those in sight whose time is running out, and those near that may be in
        // sight by now: at the point they were met.
        let turn = self.turn;
        let due = |k: &NodeKey, m: &Met| {
            let mine = (turn.wrapping_add(k.index.dot(IVec3::new(1, 3, 5)) as u32)) % 4 == 0;
            let seen = now - m.at <= HOLD || m.at >= still;
            (seen && m.at < still && now - m.at > AGAIN && (m.tries < 8 || mine)) || (!seen && now - m.near <= HOLD && mine)
        };
        if self.in_rock(eye) {
            for _ in 0..lines {
                let d = self.next();
                self.from_rock(eye, d, now);
            }
            self.ask_for_samples(now);
            return;
        }
        let due: Vec<(NodeKey, Met)> = self.met.iter().filter(|m| due(m.0, m.1)).map(|m| (*m.0, *m.1)).collect();
        for (key, met) in due {
            let mut to = met.point;
            let random = [self.random(), self.random(), self.random(), self.random()];
            let picked = if met.tries % 2 == 1 { self.known.get(&key).and_then(|k| if let Known::Surface(m, _) = k { m.pick(random) } else { None }) } else { None };
            if let Some(p) = picked {
                to = key.min().as_vec3() + p * key.step() as f32;
            } else if met.tries > 0 {
                let off = key.size() as f32 * 0.02 * met.tries as f32;
                to += self.scatter() * off;
            }
            if let Some(m) = self.met.get_mut(&key) {
                m.tries = if m.tries < 15 { m.tries + 1 } else { 8 };
            }
            self.line(eye, (to - eye).normalize_or(Vec3::Y), f32::INFINITY, now, For::Sight);
        }
        let moving = eyes.velocity != Vec3::ZERO;
        // A few places near the eye with nothing between: on the way ahead, and round
        // about.
        let resting = now - self.still > HOLD;
        let mut places = [None; 4];
        for (i, place) in places.iter_mut().enumerate() {
            let way = if moving && i < 2 {
                (eyes.velocity * Eyes::AHEAD.0 * self.random()).clamp_length_max(Eyes::AHEAD.1)
            } else if resting && i == 0 {
                // Mostly up: from there most is seen.
                let far = self.scatter() * 2.0 * Eyes::WIDER;
                Vec3::new(far.x, far.y.abs(), far.z).clamp_length_max(Eyes::WIDER)
            } else {
                (self.scatter() * 2.0 * Eyes::ROUND).clamp_length_max(Eyes::ROUND)
            };
            if self.line(eye, way.normalize_or(Vec3::Y), way.length() + 1.0, now, For::Way) {
                *place = Some(eye + way);
            }
        }
        let soon = eyes.velocity * Eyes::SOON;
        let soon = moving && self.line(eye, soon.normalize_or(Vec3::Y), soon.length() + 1.0, now, For::Way);
        for i in 0..if self.here.is_empty() { 0 } else { lines / AIMED } {
            for _ in 0..self.here.len() {
                self.aim = (self.aim + 1) % self.here.len();
                let key = self.keys[self.aim];
                let Here::Surface(m, _, _, crests) = &self.here[self.aim] else { continue };
                if self.met.get(&key).is_some_and(|m| now - m.near.max(m.at) <= HOLD || m.at >= still) {
                    continue;
                }
                // Three times in four only what is in view.
                if let (Some((ahead, _)), true) = (eyes.facing, self.turn % 4 != 0) {
                    let middle = (key.min() + key.max()).as_vec3() * 0.5 - eye;
                    if middle.dot(ahead) < middle.length() * 0.6 - key.size() as f32 {
                        continue;
                    }
                }
                let (m, crests) = (m.clone(), *crests);
                let random = [self.random(), self.random(), self.random(), self.random()];
                // From the eye and from the places round it by turns.
                let (from, what) = places[i % 4].filter(|_| self.turn % 2 == 0 && !(resting && i % 4 == 0)).map_or((eye, For::Sight), |p| (p, For::Near));
                // Its crests and the rest of it by turns.
                let world = |p: Vec3| key.min().as_vec3() + p * key.step() as f32;
                if let Some(p) = match i % 8 {
                    0 | 1 | 4 | 5 => crests.highest((from - key.min().as_vec3()) / key.step() as f32),
                    2 | 6 => crests.pick(random[0]),
                    _ => None,
                } {
                    // The mesh stands up to a cell over its highest sample: a crest is in
                    // sight if the air just over that sample is.
                    let to = world(p + Vec3::Y * 0.8);
                    let way = to - from;
                    let d = way.normalize_or(Vec3::Y);
                    if self.line(from, d, way.length(), now, For::Way) {
                        self.meet(self.aim, to, d, now, what);
                    }
                } else if let Some(p) = m.pick(random) {
                    self.line(from, (world(p) - from).normalize_or(Vec3::Y), f32::INFINITY, now, what);
                }
                break;
            }
        }
        for i in 0..lines - lines / AIMED {
            // Half from the eye.
            let (from, what) = match i % 8 {
                0..=2 => (eye, For::Sight),
                3 if soon => (eye + eyes.velocity * Eyes::SOON, For::Sight),
                n @ 4.. => match places[n - 4] {
                    Some(p) if resting && n == 4 => (p, For::Know),
                    Some(p) => (p, For::Near),
                    None => (eye, For::Sight),
                },
                _ => (eye, For::Sight),
            };
            let d = if i / 8 % 2 == 1 && !self.leads.is_empty() {
                self.lead = (self.lead + 1) % self.leads.len();
                let near = self.leads[self.lead];
                let wide = 0.4 * self.random().powi(3);
                (near + self.scatter() * wide).normalize()
            } else if let (Some((ahead, wide)), true) = (eyes.facing, i / 8 % 4 != 0) {
                let (x, y) = (self.random() * 2.0 - 1.0, self.random() * 2.0 - 1.0);
                let side = ahead.any_orthonormal_vector();
                (ahead + (side * x + ahead.cross(side) * y) * wide).normalize()
            } else {
                self.next()
            };
            self.end = None;
            self.line(from, d, f32::INFINITY, now, what);
            // Every other line that met ground asks what shades it.
            if let (Some((sun, reach, _)), Some(p), true) = (self.sun, self.end, i % 2 == 0) {
                if p.distance_squared(eye) < reach * reach {
                    self.line(p, sun, f32::INFINITY, now, For::Shade);
                }
            }
        }
        self.ask_for_samples(now);
    }

    /// Marks the samples lines needed, and asks for those not at hand.
    fn ask_for_samples(&mut self, now: f32) {
        if self.tiers {
            for (k, h) in self.keys.iter().zip(&self.here) {
                if let Here::Surface(_, fine, at, _) = h {
                    if *at == now {
                        match self.fine.get_mut(k) {
                            Some(f) if fine.is_some() => f.1 = now,
                            // Met by its bricks alone: its samples are asked for.
                            _ => { self.asked.insert(*k, now); }
                        }
                    }
                }
            }
        }
    }

    /// A vector of a box a unit wide, by chance.
    fn scatter(&mut self) -> Vec3 {
        Vec3::new(self.random() - 0.5, self.random() - 0.5, self.random() - 0.5)
    }

    fn meet(&mut self, id: usize, point: Vec3, d: Vec3, now: f32, what: For) {
        let key = self.keys[id];
        let old = self.met.get(&key).copied();
        let met = match what {
            For::Way | For::Know => return,
            For::Shade => {
                let none = Met { at: f32::NEG_INFINITY, near: f32::NEG_INFINITY, shade: now, point, tries: 0 };
                self.met.entry(key).or_insert(none).shade = now;
                return;
            }
            For::Sight => Met { at: now, near: now, shade: old.map_or(f32::NEG_INFINITY, |m| m.shade), point, tries: 0 },
            // Where it was seen from the eye is the better point.
            For::Near => match old {
                Some(m) if now - m.at <= HOLD || m.at >= self.still => Met { near: now, ..m },
                _ => Met { at: f32::NEG_INFINITY, near: now, shade: old.map_or(f32::NEG_INFINITY, |m| m.shade), point, tries: 0 },
            },
        };
        self.met.insert(key, met);
        if old.is_none_or(|m| now - m.near.max(m.at) > HOLD || (what == For::Sight && now - m.at > HOLD)) {
            if self.leads.len() < LEADS {
                self.leads.push(d);
            } else {
                let i = (self.random() * LEADS as f32) as usize % LEADS;
                self.leads[i] = d;
            }
        }
    }

    /// A line passes through the trees of `c` between `t` and `end`, if it does.
    #[allow(clippy::too_many_arguments)]
    fn brush(&mut self, c: super::grid::Found, eye: Vec3, d: Vec3, t: f32, end: f32, now: f32, what: For) {
        let Some(canopy) = &self.tall[c.id] else { return };
        let scale = CELLS as f32 / c.size;
        let a = eye - self.grid.origin.as_vec3() + d * t - c.lo;
        if canopy.meets(a * scale, d, (end - t) * scale) {
            self.meet(c.id, eye + d * (t + end) * 0.5, d, now, what);
        }
    }

    /// A line stopped at `p` in `c`: beside a face, the chunk across it is met too if its
    /// surface comes that close. Samples are taken as cubes, and the mesh between them may
    /// leave open a pit just past the face that the cubes shut.
    fn beside(&mut self, c: super::grid::Found, p: Vec3, d: Vec3, now: f32, what: For) {
        let origin = self.grid.origin.as_vec3();
        let cell = c.size / CELLS as f32;
        let l = (p - origin - c.lo) / cell;
        for axis in 0..3 {
            let by = if l[axis] < 1.0 { -1.0 } else if l[axis] > CELLS as f32 - 1.0 { 1.0 } else { continue };
            let mut q = p - origin;
            q[axis] = c.lo[axis] + if by < 0.0 { -0.5 * cell } else { c.size + 0.5 * cell };
            let Some(b) = self.grid.find(q, c.level) else { continue };
            match &mut self.here[b.id] {
                Here::Unknown => {
                    self.asked.insert(self.keys[b.id], now);
                }
                Here::Surface(m, fine, needed, _) => match m.cut_by((q - b.lo) * (CELLS as f32 / b.size), fine.as_deref()) {
                    Some(true) => self.meet(b.id, q + origin, d, now, what),
                    Some(false) => {}
                    None => *needed = now,
                },
                _ => {}
            }
        }
    }

    /// A line from an eye in rock: rock isn't drawn from behind, so what is in sight is what
    /// the line meets once it is out in the air.
    fn from_rock(&mut self, eye: Vec3, d: Vec3, now: f32) {
        let o = eye - self.grid.origin.as_vec3();
        let mut t = 0.0f32;
        for _ in 0..2000 {
            let p = o + d * t;
            let Some(c) = self.grid.find(p, 0) else { return };
            let scale = CELLS as f32 / c.size;
            match &mut self.here[c.id] {
                Here::Air => break,
                Here::Unknown => {
                    self.asked.insert(self.keys[c.id], now);
                    return;
                }
                Here::Rock => {
                    // Straight to the other side.
                    let far = Vec3::select(d.cmpgt(Vec3::ZERO), c.lo + c.size, c.lo);
                    t = Vec3::select(d.cmpeq(Vec3::ZERO), Vec3::INFINITY, (far - o) / d).min_element().max(t) + 1e-2;
                }
                Here::Surface(m, fine, needed, _) => {
                    if self.tiers {
                        *needed = now;
                        if fine.is_none() {
                            return;
                        }
                    }
                    if !m.solid_by((p - c.lo) * scale, fine.as_deref()) {
                        break;
                    }
                    t += 1.0 / scale;
                }
            }
        }
        self.line(eye + d * t, d, f32::INFINITY, now, For::Sight);
    }

    /// Follows a line to where it ends, or for `limit`: whether it got that far.
    fn line(&mut self, eye: Vec3, d: Vec3, limit: f32, now: f32, what: For) -> bool {
        self.lines += 1;
        let o = eye - self.grid.origin.as_vec3();
        let mut t = 0.0f32;
        let mut level = 0;
        let mut before: Option<(usize, u8, f32)> = None;
        let inverse = d.recip();
        for _ in 0..256 {
            let Some(c) = self.grid.find(o + d * (t + 2e-3), level) else { return true };
            level = c.level;
            let far = Vec3::select(d.cmpgt(Vec3::ZERO), c.lo + c.size, c.lo);
            let out = Vec3::select(d.cmpeq(Vec3::ZERO), Vec3::INFINITY, (far - o) * inverse).min_element().max(t + 1e-3).min(limit);
            if what != For::Way {
                // Trees of the chunk below may stand into this one.
                let low = (o.y + d.y * t).min(o.y + d.y * out);
                if low < c.lo.y + OVER {
                    let mid = o + d * (t + out) * 0.5;
                    if let Some(b) = self.grid.find(Vec3::new(mid.x, c.lo.y - 1.0, mid.z), c.level) {
                        self.brush(b, eye, d, t, out, now, what);
                    }
                }
            }
            match &mut self.here[c.id] {
                Here::Unknown => {
                    self.asked.insert(self.keys[c.id], now);
                    return false;
                }
                Here::Air => {}
                Here::Rock => {
                    if let Some((id, _, t)) = before {
                        self.meet(id, eye + d * t, d, now, what);
                    }
                    return false;
                }
                Here::Surface(m, fine, needed, _) => {
                    let scale = CELLS as f32 / c.size;
                    let (a, length) = ((o + d * t - c.lo) * scale, (out - t) * scale);
                    let mut pass = match fine {
                        Some(f) => {
                            let (p, close) = m.pass_fine(f, a, d, length, t == 0.0, self.meets);
                            if close {
                                *needed = now;
                            }
                            p
                        }
                        None => m.pass(a, d, length, t == 0.0),
                    };
                    // One that starts in rock says nothing.
                    if t == 0.0 && pass.stops && pass.at_once {
                        return false;
                    }
                    if self.tiers && fine.is_none() && pass.meets {
                        // Its bricks can't tell: the line waits for its samples.
                        *needed = now;
                        pass.meets = false;
                        pass.stops = true;
                    }
                    if pass.at_once {
                        // The surface is where the line was before; of another level, the
                        // two don't meet exactly.
                        if let Some((id, l, t)) = before {
                            self.meet(id, eye + d * t, d, now, what);
                            if l == c.level {
                                return false;
                            }
                        }
                    }
                    if what != For::Way && self.tall[c.id].is_some() {
                        let end = if pass.stops { t + pass.at / scale } else { out };
                        self.brush(c, eye, d, t, end, now, what);
                    }
                    if what == For::Shade && self.sun.is_some_and(|s| c.level >= s.2) {
                        return false;
                    }
                    if pass.stops && matches!(what, For::Sight | For::Near) {
                        // A cell or two back along the line, where it is air.
                        self.end = Some(eye + d * (t + pass.at / scale - 1.5 / scale).max(0.0));
                    }
                    if pass.stops && pass.at > 0.0 && matches!(what, For::Sight | For::Near) {
                        self.beside(c, eye + d * (t + pass.at / scale), d, now, what);
                    }
                    if pass.meets || pass.at_once {
                        self.meet(c.id, eye + d * (t + out) * 0.5, d, now, what);
                    }
                    if pass.stops {
                        return false;
                    }
                    before = Some((c.id, c.level, (t + out) * 0.5));
                }
            }
            t = out;
            if t >= limit {
                return true;
            }
        }
        false
    }
}
