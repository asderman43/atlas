//! A pass: which lines are sent, and where.

use bevy_math::prelude::*;

use atlas_world::lod::NodeKey;

use crate::grid::Grid;

use super::{Eyes, Fan, For, Here, Known, Met, Rock, AGAIN, AIMED, HOLD};

impl Fan {
    pub(super) fn random(&mut self) -> f32 {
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
            if now - self.still > HOLD {
                self.set_off = now;
            }
            self.eye = eye;
            self.end_rest(now);
        }
        let still = self.still;
        self.lines = 0;
        // One asked for and gone from view before it was built isn't asked for any more.
        self.asked.retain(|_, at| now - *at <= HOLD);
        self.turn = self.turn.wrapping_add(1);
        let moving = eyes.velocity != Vec3::ZERO;
        // Those in sight whose time is running out, and those near that may be in
        // sight by now: at the point they were met.
        let turn = self.turn;
        let due = |k: &NodeKey, m: &Met| {
            let mine = (turn.wrapping_add(k.index.dot(IVec3::new(1, 3, 5)) as u32)) % 4 == 0;
            let seen = now - m.at <= HOLD || m.at >= still;
            (seen && m.at < still && now - m.at > AGAIN && (m.tries < 8 || mine)) || (!seen && now - m.near <= HOLD && (moving || mine))
        };
        let rock = self.rock_round(eye);
        if rock == Rock::In {
            for _ in 0..lines {
                let d = self.next();
                self.from_rock(eye, d, now);
            }
                        return;
        }
        let due: Vec<(NodeKey, Met)> = self.met.iter().filter(|m| due(m.0, m.1)).map(|m| (*m.0, *m.1)).collect();
        for (key, met) in due {
            let mut to = met.point;
            // One that may come into sight any moment: by its highest crest, every other time.
            if moving && met.at < still && now - met.at > HOLD && turn % 2 == 0 {
                let step = key.step() as f32;
                if let Some((id, p)) = self.crest(key, (eye - key.min().as_vec3()) / step) {
                    let to = key.min().as_vec3() + (p + Vec3::Y * 0.8) * step;
                    let d = (to - eye).normalize_or(Vec3::Y);
                    if self.line(eye, d, to.distance(eye), now, For::Way) {
                        self.meet(id, to, d, now, For::Sight);
                    }
                    continue;
                }
            }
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
            let d = (to - eye).normalize_or(Vec3::Y);
            // Met through the rock, or not: every other try.
            if rock == Rock::Beside && turn % 2 == 0 {
                self.from_rock(eye, d, now);
            } else {
                self.line(eye, d, f32::INFINITY, now, For::Sight);
            }
        }
        // A few places near the eye with nothing between: on the way ahead, and round
        // about.
        let resting = now - self.still > HOLD;
        let mut places = [None; 4];
        for (i, place) in places.iter_mut().enumerate() {
            let what = if moving && i == 1 { For::Close } else { For::Near };
            let way = if what == For::Close {
                eyes.velocity * Eyes::CLOSE.0 * self.random() + self.scatter() * 2.0 * Eyes::CLOSE.1
            } else if moving && i == 0 {
                (eyes.velocity * Eyes::AHEAD.0 * self.random()).clamp_length_max(Eyes::AHEAD.1)
            } else if resting && i == 0 {
                // Mostly up: from there most is seen.
                let far = self.scatter() * 2.0 * Eyes::WIDER;
                Vec3::new(far.x, far.y.abs(), far.z).clamp_length_max(Eyes::WIDER)
            } else if i == 3 {
                Vec3::Y * Eyes::UP * self.random()
            } else {
                (self.scatter() * 2.0 * Eyes::ROUND).clamp_length_max(Eyes::ROUND)
            };
            if self.line(eye, way.normalize_or(Vec3::Y), way.length() + 1.0, now, For::Way) {
                *place = Some((eye + way, what));
            }
        }
        let soon = eyes.velocity * Eyes::SOON;
        let soon = moving && self.line(eye, soon.normalize_or(Vec3::Y), soon.length() + 1.0, now, For::Way);
        // Those to aim at, looked up once: most chunks aren't, and going over them all for each
        // line took longer than the lines. In a pass they only get fewer.
        let met = |fan: &Fan, key: NodeKey| fan.met.get(&key).is_some_and(|m| now - m.near.max(m.at) <= HOLD || m.at >= still);
        let mut aims: Vec<usize> = (0..self.here.len()).filter(|&i| {
            let key = self.keys[i];
            if !matches!(self.here[i], Here::Surface(..)) {
                return false;
            }
            // Three times in four only what is in view.
            if let (Some((ahead, _)), true) = (eyes.facing, self.turn % 4 != 0) {
                let middle = (key.min() + key.max()).as_vec3() * 0.5 - eye;
                if middle.dot(ahead) < middle.length() * 0.6 - key.size() as f32 {
                    return false;
                }
            }
            !met(self, key)
        }).collect();
        // On from the last one aimed at.
        let mut next = aims.partition_point(|&i| i <= self.aim);
        for i in 0..lines / AIMED {
            while !aims.is_empty() {
                next %= aims.len();
                self.aim = aims[next];
                let key = self.keys[self.aim];
                if met(self, key) {
                    aims.remove(next);
                    continue;
                }
                next += 1;
                let Here::Surface(m, crests) = &self.here[self.aim] else { unreachable!("only surface is aimed at") };
                let (m, crests) = (m.clone(), *crests);
                let random = [self.random(), self.random(), self.random(), self.random()];
                // From the eye and from the places round it by turns.
                let (from, what) = places[i % 4].filter(|_| self.turn % 2 == 0 && !(resting && i % 4 == 0)).unwrap_or((eye, For::Sight));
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
                    Some((p, _)) if resting && n == 4 => (p, For::Know),
                    Some(p) => p,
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
            if rock == Rock::Beside && i % 2 == 0 && what == For::Sight && from == eye {
                self.from_rock(eye, d, now);
            } else {
                self.line(from, d, f32::INFINITY, now, what);
            }
        }
            }

    /// A chunk's place in the list, and its crest that stands highest from `eye` (its cells).
    fn crest(&self, key: NodeKey, eye: Vec3) -> Option<(usize, Vec3)> {
        let Known::Surface(_, crests) = self.known.get(&key)? else { return None };
        let id = self.keys.iter().position(|k| *k == key)?;
        Some((id, crests.highest(eye)?))
    }

    /// A vector of a box a unit wide, by chance.
    pub(super) fn scatter(&mut self) -> Vec3 {
        Vec3::new(self.random() - 0.5, self.random() - 0.5, self.random() - 0.5)
    }
}
