//! A line: what it meets from chunk to chunk, and where it ends.
//!
//! Following lines changes nothing: it says what they found ([`Event`]), and
//! [`Fan::follow`] writes that down after all have been followed.

use bevy_math::prelude::*;

use atlas_world::lod::NodeKey;

use crate::{grid::Found, Pass, CELLS};

use super::{Fan, For, Here, Met, HAIR, HOLD, LEADS};

/// A line to follow.
#[derive(Clone, Copy)]
pub(super) struct Ray {
    pub from: Vec3,
    pub d: Vec3,
    pub limit: f32,
    pub what: For,
    /// A chunk that is met at the end if the way there is free, and what for.
    pub free: Option<(u32, For)>,
}

impl Ray {
    /// On until something stops it.
    pub fn on(from: Vec3, d: Vec3, what: For) -> Ray {
        Ray { from, d, limit: f32::INFINITY, what, free: None }
    }

    /// Whether the way is free to `to`, where chunk `id` is met then.
    pub fn to(from: Vec3, to: Vec3, id: usize, what: For) -> Ray {
        let way = to - from;
        Ray { from, d: way.normalize_or(Vec3::Y), limit: way.length(), what: For::Way, free: Some((id as u32, what)) }
    }

    /// Whether the eye sees along it: not one from round it or from its way ahead.
    fn sees(&self) -> bool {
        self.what == For::Sight || matches!(self.free, Some((_, For::Sight)))
    }

    /// Whether it says so when it finds this.
    pub fn tells(&self, what: What) -> bool {
        match what {
            What::Met(_) => self.what != For::Way,
            What::Through(..) => self.sees(),
            What::Unknown | What::Free => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum What {
    /// It met the chunk, there.
    Met(Vec3),
    /// It went through the chunk, which has surface, and out of it again: from how far along
    /// to how far.
    Through(f32, f32),
    /// It got to a chunk not known.
    Unknown,
    /// It got as far as it was to go.
    Free,
}

/// What a line found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Event {
    /// Its place among the lines followed.
    pub ray: u32,
    pub id: u32,
    pub what: What,
}

/// How far a line is.
#[derive(Clone, Copy, Default)]
pub(super) struct Walk {
    pub t: f32,
    pub level: u8,
    pub entered: bool,
    /// The last chunk with surface it went through: its place, level, and how far along.
    pub before: Option<(usize, u8, f32)>,
}

impl Fan {
    pub(super) fn meet(&mut self, id: usize, point: Vec3, d: Vec3, now: f32, what: For) {
        let key = self.keys[id];
        let old = self.met.get(&key).copied();
        let met = match what {
            For::Way | For::Know => return,
            For::Sight => Met { at: now, near: now, close: now, point, tries: 0 },
            // Where it was seen from the eye is the better point.
            For::Near | For::Close => match old {
                Some(m) if now - m.at <= HOLD || m.at >= self.still => Met { near: now, close: if what == For::Close { now } else { m.close }, ..m },
                _ => {
                    let close = if what == For::Close { now } else { old.map_or(f32::NEG_INFINITY, |m| m.close) };
                    Met { at: f32::NEG_INFINITY, near: now, close, point, tries: 0 }
                }
            },
        };
        self.met.insert(key, met);
        if key.level > 0 {
            self.mark_parts(key, point, d, now);
        }
        if old.is_none_or(|m| now - m.near.max(m.at) > HOLD || (what == For::Sight && now - m.at > HOLD)) {
            if self.leads.len() < LEADS {
                self.leads.push(d);
            } else {
                let i = (self.random() * LEADS as f32) as usize % LEADS;
                self.leads[i] = d;
            }
        }
    }

    /// A line along `d` met chunk `key`, somewhere on its way through it (`point` is on that
    /// way, not where it stopped): every eighth the way goes through counts as got to.
    fn mark_parts(&mut self, key: NodeKey, point: Vec3, d: Vec3, now: f32) {
        // A little over to the next ones: a mesh goes on to its chunk's face, and the lines
        // go by samples.
        let (half, near) = (key.size() as f32 * 0.5, 2.0 * key.step() as f32);
        let from = point - (key.min().as_vec3() + half);
        // Where the line is in the chunk's box, before `point` and after it.
        let ways = [-1.0f32, 1.0].map(|way| {
            let leaves = |a: usize| if d[a] == 0.0 { f32::INFINITY } else { ((half * (way * d[a]).signum() - from[a]) / (way * d[a])).max(0.0) };
            way * leaves(0).min(leaves(1)).min(leaves(2)).min(4.0 * half)
        });
        let parts = self.parts.entry(key).or_insert([f32::NEG_INFINITY; 8]);
        // Closer together than `near` is wide.
        for i in 0..=32 {
            let p = from + d * (ways[0] + (ways[1] - ways[0]) * i as f32 / 32.0);
            for (part, at) in parts.iter_mut().enumerate() {
                if (0..3).all(|a| if part >> a & 1 != 0 { p[a] >= -near } else { p[a] <= near }) {
                    *at = now;
                }
            }
        }
    }

    /// A line stopped at `p` in `c`: beside a face, the chunk across it is met too if its
    /// surface comes that close. Samples are taken as cubes, and the mesh between them may
    /// leave open a pit just past the face that the cubes shut.
    fn beside(&self, c: Found, p: Vec3, meet: &mut impl FnMut(usize, What)) {
        let origin = self.grid.origin.as_vec3();
        let cell = c.size / CELLS as f32;
        let l = (p - origin - c.lo) / cell;
        for axis in 0..3 {
            let by = if l[axis] < 1.0 { -1.0 } else if l[axis] > CELLS as f32 - 1.0 { 1.0 } else { continue };
            let mut q = p - origin;
            q[axis] = c.lo[axis] + if by < 0.0 { -0.5 * cell } else { c.size + 0.5 * cell };
            let Some(b) = self.grid.find(q, c.level) else { continue };
            match &self.here[b.id] {
                Here::Unknown => meet(b.id, What::Unknown),
                Here::Surface(m, _) if m.cut_by((q - b.lo) * (CELLS as f32 / b.size)) => meet(b.id, What::Met(q + origin)),
                _ => {}
            }
        }
    }

    /// A line from an eye in rock: rock isn't drawn from behind, so what is in sight is what
    /// the line meets once it is out in the air: from there.
    pub(super) fn out_of_rock(&mut self, eye: Vec3, d: Vec3, now: f32) -> Option<Vec3> {
        let o = eye - self.grid.origin.as_vec3();
        let mut t = 0.0f32;
        for _ in 0..2000 {
            let p = o + d * t;
            let c = self.grid.find(p, 0)?;
            let scale = CELLS as f32 / c.size;
            match &self.here[c.id] {
                Here::Air => break,
                Here::Unknown => {
                    self.asked.insert(self.keys[c.id], now);
                    return None;
                }
                Here::Rock => {
                    // Straight to the other side.
                    let far = Vec3::select(d.cmpgt(Vec3::ZERO), c.lo + c.size, c.lo);
                    t = Vec3::select(d.cmpeq(Vec3::ZERO), Vec3::INFINITY, (far - o) / d).min_element().max(t) + 10.0 * HAIR;
                }
                Here::Surface(m, _) => {
                    if !m.solid_by((p - c.lo) * scale) {
                        break;
                    }
                    t += 1.0 / scale;
                }
            }
        }
        Some(eye + d * t)
    }

    /// Follows lines, and writes down what they found.
    pub(super) fn follow(&mut self, rays: &[Ray], now: f32) {
        self.lines += rays.len();
        let mut events = std::mem::take(&mut self.events);
        events.clear();
        self.find_out(rays, &mut events);
        for e in &events {
            let r = &rays[e.ray as usize];
            match (e.what, r.free) {
                (What::Unknown, _) => {
                    self.asked.insert(self.keys[e.id as usize], now);
                }
                (What::Met(p), _) => self.meet(e.id as usize, p, r.d, now, r.what),
                (What::Through(t, out), _) => {
                    let from = r.from.y - self.grid.origin.y as f32 - self.grid.chunk(e.id as usize).lo.y;
                    self.through.stamp(e.id as usize, now, from + (r.d.y * t).min(r.d.y * out));
                }
                (What::Free, Some((id, what))) => self.meet(id as usize, r.from + r.d * r.limit, r.d, now, what),
                (What::Free, None) => {}
            }
        }
        self.events = events;
    }

    fn find_out(&self, rays: &[Ray], events: &mut Vec<Event>) {
        #[cfg(target_arch = "x86_64")]
        if rays.len() > 1 && super::eight::able() {
            // SAFETY: it is able; and `look` brings all up to date before it follows lines.
            return unsafe { self.eight(rays, events) };
        }
        for (i, r) in rays.iter().enumerate() {
            self.line(i as u32, r, events);
        }
    }

    /// Whether nothing stands in the way for so far.
    pub(super) fn free(&mut self, from: Vec3, way: Vec3, now: f32) -> bool {
        self.follow(&[Ray { from, d: way.normalize_or(Vec3::Y), limit: way.length() + 1.0, what: For::Way, free: None }], now);
        self.events.iter().any(|e| e.what == What::Free)
    }

    /// A line leaves the chunk it is in at `out`.
    pub(super) fn leaves(c: &Found, o: Vec3, d: Vec3, inverse: Vec3, t: f32, limit: f32) -> f32 {
        let far = Vec3::select(d.cmpgt(Vec3::ZERO), c.lo + c.size, c.lo);
        Vec3::select(d.cmpeq(Vec3::ZERO), Vec3::INFINITY, (far - o) * inverse).min_element().max(t + HAIR).min(limit)
    }

    /// Follows a line to where it ends.
    pub(super) fn line(&self, ray: u32, r: &Ray, events: &mut Vec<Event>) {
        let mut tell = |id: usize, what: What| {
            if r.tells(what) {
                events.push(Event { ray, id: id as u32, what });
            }
        };
        let (d, inverse) = (r.d, r.d.recip());
        let o = r.from - self.grid.origin.as_vec3();
        let mut w = Walk::default();
        for _ in 0..256 {
            let Some(c) = self.grid.find(o + d * (w.t + 2.0 * HAIR), w.level) else {
                // Out of the world; or, from over it, not in it yet.
                if w.entered || d.y >= 0.0 || w.t >= r.limit {
                    events.push(Event { ray, id: 0, what: What::Free });
                    return;
                }
                w.t += CELLS as f32 * 0.5;
                continue;
            };
            (w.entered, w.level) = (true, c.level);
            let out = Self::leaves(&c, o, d, inverse, w.t, r.limit);
            match &self.here[c.id] {
                Here::Unknown => return tell(c.id, What::Unknown),
                Here::Air => {}
                Here::Rock => return self.at_rock(r, &w, &mut tell),
                Here::Surface(m, _) => {
                    let scale = CELLS as f32 / c.size;
                    let pass = m.pass((o + d * w.t - c.lo) * scale, d, (out - w.t) * scale, w.t == 0.0);
                    if self.passed(&c, r, &w, out, pass, &mut tell) {
                        return;
                    }
                    tell(c.id, What::Through(w.t, out));
                    w.before = Some((c.id, c.level, (w.t + out) * 0.5));
                }
            }
            w.t = out;
            if w.t >= r.limit {
                events.push(Event { ray, id: 0, what: What::Free });
                return;
            }
        }
    }

    /// A line got to a chunk all of rock: what stops it is the surface of the one before.
    pub(super) fn at_rock(&self, r: &Ray, w: &Walk, tell: &mut impl FnMut(usize, What)) {
        if let Some((id, _, t)) = w.before {
            tell(id, What::Met(r.from + r.d * t));
        }
    }

    /// What a line met in a chunk with surface, which it leaves at `out`. Whether it ends.
    pub(super) fn passed(&self, c: &Found, r: &Ray, w: &Walk, out: f32, pass: Pass, tell: &mut impl FnMut(usize, What)) -> bool {
        let (eye, d, t) = (r.from, r.d, w.t);
        // One that starts in rock says nothing.
        if t == 0.0 && pass.stops && pass.at_once {
            return true;
        }
        if pass.at_once {
            // The surface is where the line was before; of another level, the two don't
            // meet exactly.
            if let Some((id, l, t)) = w.before {
                tell(id, What::Met(eye + d * t));
                if l == c.level {
                    return true;
                }
            }
        }
        let scale = CELLS as f32 / c.size;
        if pass.stops && pass.at > 0.0 && matches!(r.what, For::Sight | For::Near | For::Close) {
            self.beside(*c, eye + d * (t + pass.at / scale), tell);
        }
        if pass.meets || pass.at_once {
            tell(c.id, What::Met(eye + d * (t + out) * 0.5));
        }
        pass.stops
    }
}
