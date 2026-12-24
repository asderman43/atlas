//! A line: what it meets from chunk to chunk, and where it ends.

use bevy_math::prelude::*;

use super::{super::{canopy::OVER, grid::Found, Meta, CELLS}, Fan, For, Here, Met, HOLD, LEADS};

impl<M: Meta> Fan<M> {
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
    fn brush(&mut self, c: Found, eye: Vec3, d: Vec3, t: f32, end: f32, now: f32, what: For) {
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
    fn beside(&mut self, c: Found, p: Vec3, d: Vec3, now: f32, what: For) {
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
                Here::Surface(m, fine, needed, _) => {
                    if self.tiers {
                        *needed = now;
                    }
                    if m.cut_by((q - b.lo) * (CELLS as f32 / b.size), fine.as_deref()) == Some(true) {
                        self.meet(b.id, q + origin, d, now, what);
                    }
                }
                _ => {}
            }
        }
    }

    /// A line from an eye in rock: rock isn't drawn from behind, so what is in sight is what
    /// the line meets once it is out in the air.
    pub(super) fn from_rock(&mut self, eye: Vec3, d: Vec3, now: f32) {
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
    pub(super) fn line(&mut self, eye: Vec3, d: Vec3, limit: f32, now: f32, what: For) -> bool {
        self.lines += 1;
        let o = eye - self.grid.origin.as_vec3();
        let mut t = 0.0f32;
        let mut level = 0;
        let mut before: Option<(usize, u8, f32)> = None;
        let inverse = d.recip();
        let mut entered = false;
        for _ in 0..256 {
            let Some(c) = self.grid.find(o + d * (t + 2e-3), level) else {
                // Out of the world; or, from over it, not in it yet.
                if entered || d.y >= 0.0 || t >= limit {
                    return true;
                }
                t += CELLS as f32 * 0.5;
                continue;
            };
            entered = true;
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
                    if pass.stops && pass.at > 0.0 && matches!(what, For::Sight | For::Near | For::Close) {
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
