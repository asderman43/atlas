//! In place of a pass of lines: one walk through the chunks, near to far, sample by sample,
//! each looking back to the one before it on the way to the eye.
//!
//! A sample is reached if the one a step back was and it isn't rock. The step back is one
//! sample along the way the line runs most, and ends between samples: [`Back`] says which
//! of them count. This is the plain form, to see what the rounding does; it is slow.

use bevy_math::prelude::*;

use atlas_voxel::APRON;

use super::{super::{Meta, CELLS}, walk::{near_to_far, Tree}, Eyes, Fan, For, Here};

/// Which samples a step back ends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back {
    /// The nearest one.
    Nearest,
    /// Any of the up to four it ends between.
    Any,
    /// One of them, by turns, as often as the step ends near it: over many steps the way
    /// keeps to the line. Whose turn it is hangs on how deep the sample lies alone.
    Turns,
}

/// Where a step back ends that `Nearest` or `Turns` takes, `q` in samples: `depth` is the
/// sample's place along the way the line runs most, in samples of its level.
fn one_of(q: Vec3, form: Back, depth: i32, off: f32) -> IVec3 {
    if form == Back::Nearest {
        return q.round().as_ivec3();
    }
    // Two spreads that never fall in step, one for each way across.
    let turn = |k: f32| (depth as f32 * k + off).rem_euclid(1.0);
    let t = Vec3::new(turn(0.754_877_7), turn(0.569_840_3), turn(0.618_034));
    (q + 1.0 - t.max(Vec3::splat(1e-3)).min(Vec3::splat(1.0 - 1e-3))).floor().as_ivec3()
}

/// The samples of a chunk that are reached.
enum Reached {
    None,
    All,
    Some(Box<[u64]>),
}

impl Reached {
    fn at(&self, s: UVec3) -> bool {
        match self {
            Reached::None => false,
            Reached::All => true,
            Reached::Some(rows) => rows[(s.y + CELLS as u32 * s.z) as usize] >> s.x & 1 != 0,
        }
    }
}

const N: i32 = CELLS as i32;
const FULL: u64 = (1 << CELLS) - 1;

impl<M: Meta> Fan<M> {
    /// A pass by a walk that looks back, from the eye, and each third from a place near it.
    /// At rest only when a chunk was learned, or for another place, now and then.
    pub fn walk_back(&mut self, eyes: Eyes, now: f32, form: Back) {
        // Not each time while many are learned, but in the end.
        self.owed |= self.stale;
        self.look(eyes, now, 0);
        if self.in_rock(eyes.now) {
            return;
        }
        let moving = eyes.velocity != Vec3::ZERO;
        self.walks += 1;
        if self.walks % 3 != 0 && (moving || (self.owed && self.walks % 10 == 1)) {
            self.owed = false;
            self.back_from(eyes.now, now, For::Sight, form);
        }
        if self.walks % 3 == 0 && (moving || self.walks % 60 == 0) {
            let way = self.place(eyes);
            if self.line(eyes.now, way.normalize_or(Vec3::Y), way.length() + 1.0, now, For::Way) {
                self.back_from(eyes.now + way, now, For::Near, form);
            }
        }
    }

    fn back_from(&mut self, eye: Vec3, now: f32, what: For, form: Back) {
        if self.tree.is_none() {
            self.tree = Some(Tree::new(&self.keys));
        }
        // Other turns each pass.
        self.turned = self.random();
        let mut reached: Vec<Reached> = self.keys.iter().map(|_| Reached::None).collect();
        let mut met = vec![false; self.keys.len()];
        let mut asked = vec![false; self.keys.len()];
        for id in near_to_far(self.tree.as_ref().unwrap(), eye) {
            reached[id] = self.back_through(id, eye, form, &reached, &mut met, &mut asked);
        }
        for id in 0..self.keys.len() {
            let key = self.keys[id];
            if asked[id] {
                self.asked.insert(key, now);
            }
            if met[id] && matches!(self.here[id], Here::Surface(..)) {
                let to = (key.min() + key.size() / 2).as_vec3();
                self.meet(id, to, (to - eye).normalize_or(Vec3::Y), now, what);
            }
        }
    }

    /// One chunk's samples, from those before it.
    fn back_through(&self, id: usize, eye: Vec3, form: Back, before: &[Reached], met: &mut [bool], asked: &mut [bool]) -> Reached {
        let (key, here) = (self.keys[id], &self.here[id]);
        let cell = key.step() as f32;
        // The chunk's first sample from the eye, in its cells.
        let lo = (key.min().as_vec3() - eye) / cell;
        let origin = self.grid.origin.as_vec3();
        // From whole numbers: by way of the eye a border may come out just before itself.
        let from = key.min().as_vec3() - origin;
        let find = |p: Vec3| self.grid.find(from + p * cell, key.level);
        // What lies before it: outside the faces that look at the eye, and past their edges.
        let (mut none, mut all) = (true, true);
        let mut home = true;
        for axis in 0..3 {
            let out = if lo[axis] > 0.0 { -0.75 } else if lo[axis] + N as f32 <= 0.0 { N as f32 + 0.75 } else { continue };
            home = false;
            for i in 0..100 {
                let mut p = Vec3::ZERO;
                p[axis] = out;
                p[(axis + 1) % 3] = -0.75 + (i % 10) as f32 * (N as f32 + 1.5) / 9.0;
                p[(axis + 2) % 3] = -0.75 + (i / 10) as f32 * (N as f32 + 1.5) / 9.0;
                match find(p).map(|f| &before[f.id]) {
                    None | Some(Reached::All) => none = false,
                    Some(Reached::None) => all = false,
                    Some(Reached::Some(_)) => (none, all) = (false, false),
                }
            }
        }
        if !home && none {
            return Reached::None;
        }
        let rock = match here {
            Here::Air if all && !home => return Reached::All,
            Here::Air => None,
            Here::Surface(m, ..) => m.rows(),
            Here::Unknown if home => {
                asked[id] = true;
                return Reached::None;
            }
            Here::Rock | Here::Unknown => Some(vec![u64::MAX; 64 * 64].into()),
        };
        let solid = |s: IVec3| rock.as_ref().is_some_and(|r: &Box<[u64]>| r[(s.y as usize + APRON) + 64 * (s.z as usize + APRON)] >> (s.x as usize + APRON) & 1 != 0);
        let near = |axis: usize| {
            let e = (-lo[axis]).round().clamp(0.0, N as f32 - 1.0) as i32;
            let mut v: Vec<i32> = (0..N).collect();
            v.sort_by_key(|s| (s - e).abs());
            v
        };
        let (xs, ys, zs) = (near(0), near(1), near(2));
        let mut out = vec![0u64; CELLS * CELLS].into_boxed_slice();
        for &z in &zs {
            for &y in &ys {
                // The rows a step back can end in, but this one. All reached and no rock here:
                // so is this row, if its first sample is. None: only what comes in at its end.
                let toward = |v: i32, axis: usize| {
                    let d = lo[axis] + v as f32;
                    v - if d.abs() < 1e-3 { 0 } else { d.signum() as i32 }
                };
                let (y1, z1) = (toward(y, 1), toward(z, 2));
                let outside = lo.x > 0.0 || lo.x + N as f32 <= 0.0;
                let row = (y + N * z) as usize;
                let mut bare = false;
                if outside && y1 != y && z1 != z && (0..N).contains(&y1) && (0..N).contains(&z1) {
                    let rows = [(y1, z), (y, z1), (y1, z1)].map(|(y, z)| out[(y + N * z) as usize]);
                    bare = rows == [0; 3];
                    let empty = rock.as_ref().is_none_or(|r| r[(y as usize + APRON) + 64 * (z as usize + APRON)] >> APRON & FULL == 0);
                    if rows == [FULL; 3] && empty {
                        let s = IVec3::new(xs[0], y, z);
                        let d = lo + s.as_vec3();
                        if self.step_back(id, from, lo, cell, s, d / d.abs().max_element(), form, before, &out).0 {
                            out[row] = FULL;
                            if y > 0 && !met[id] {
                                met[id] = xs.iter().any(|x| solid(IVec3::new(*x, y - 1, z)));
                            }
                            continue;
                        }
                    }
                }
                for (i, &x) in xs.iter().enumerate() {
                    if bare && i > 0 && out[row] == 0 {
                        break;
                    }
                    let s = IVec3::new(x, y, z);
                    let d = lo + s.as_vec3();
                    let far = d.abs().max_element();
                    let is_rock = solid(s);
                    // Rock with rock before it, inside the chunk, is never reached.
                    let step = d / far;
                    // Beside the eye there is nothing between: a step might end past it.
                    let (lit, last) = if far <= 1.0 {
                        (true, id)
                    } else {
                        self.step_back(id, from, lo, cell, s, step, form, before, &out)
                    };
                    if !lit {
                        continue;
                    }
                    if !is_rock {
                        out[(y + N * z) as usize] |= 1 << x;
                        // The mesh stands up to a cell over a sample.
                        met[id] |= y > 0 && solid(s - IVec3::Y);
                        continue;
                    }
                    if matches!(here, Here::Unknown) {
                        asked[id] = true;
                        return Reached::None;
                    }
                    // Between two chunks of a level the surface is the one before's.
                    let same = last != id && self.keys[last].level == key.level;
                    met[id] |= !same;
                    met[last] = true;
                }
            }
        }
        if out.iter().all(|r| *r == 0) {
            Reached::None
        } else if out.iter().all(|r| *r == FULL) {
            Reached::All
        } else {
            Reached::Some(out)
        }
    }

    /// Whether the sample a step back from `s` is reached, and whose it is.
    #[allow(clippy::too_many_arguments)]
    fn step_back(&self, id: usize, from: Vec3, lo: Vec3, cell: f32, s: IVec3, step: Vec3, form: Back, before: &[Reached], own: &[u64]) -> (bool, usize) {
        let q = s.as_vec3() - step;
        let corners = match form {
            Back::Any => 8,
            _ => 1,
        };
        let (base, part) = (q.floor(), q - q.floor());
        let a = step.abs();
        let along = if a.x >= a.y && a.x >= a.z { 0 } else if a.y >= a.z { 1 } else { 2 };
        let depth = self.keys[id].index[along].wrapping_mul(N) + s[along];
        for i in 0..corners {
            let up = IVec3::new(i & 1, i >> 1 & 1, i >> 2);
            let c = if form != Back::Any {
                let mut c = one_of(q, form, depth, self.turned);
                // Not past the eye's own row, as far or further on its other side: what lies
                // there may not be walked yet.
                for k in 0..3 {
                    if (lo[k] + c[k] as f32).abs() >= (lo[k] + s[k] as f32).abs() {
                        c[k] = s[k];
                    }
                }
                c
            } else {
                // One the line runs through the middle of has no other beside it.
                if (0..3).any(|a| if up[a] == 1 { part[a] < 1e-3 } else { part[a] > 1.0 - 1e-3 }) {
                    continue;
                }
                base.as_ivec3() + up
            };
            if c.min_element() >= 0 && c.max_element() < N {
                if own[(c.y + N * c.z) as usize] >> c.x & 1 != 0 {
                    return (true, id);
                }
                continue;
            }
            // In the chunk before. A finer one: only as far back as its first sample.
            let level = self.keys[id].level;
            let at = |p: Vec3| self.grid.find(from + p * cell, level);
            let mut p = c.as_vec3();
            let Some(mut f) = at(p) else { return (true, id) };
            // Samples run from a chunk's first corner, so the next chunk's first is a step on
            // whatever its level, and the last of a finer one before it only a fine step back.
            if f.level < level && c[along] < 0 {
                let short = (1 << f.level) as f32 / cell;
                p = s.as_vec3() - step * short + (c.as_vec3() - q) * short;
                match at(p) {
                    Some(g) => f = g,
                    None => return (true, id),
                }
            }
            if f.id == id {
                // Rounded back into the chunk itself.
                let c = p.round().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(N - 1));
                if own[(c.y + N * c.z) as usize] >> c.x & 1 != 0 {
                    return (true, id);
                }
                continue;
            }
            let there = (from + p * cell - f.lo) * (CELLS as f32 / f.size);
            let t = there.round().clamp(Vec3::ZERO, Vec3::splat(N as f32 - 1.0)).as_uvec3();
            if before[f.id].at(t) {
                return (true, f.id);
            }
        }
        (false, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::super::words::Words;
    use atlas_mesh::Masks;
    use atlas_voxel::{Material, Sample, VoxelBuffer};
    use atlas_world::lod::NodeKey;
    use bevy_platform::collections::HashSet;

    /// The chunks a walk from `eye` meets, all of them known.
    fn met(keys: &[NodeKey], eye: Vec3, form: Back, solid: &dyn Fn(Vec3) -> bool) -> HashSet<NodeKey> {
        let mut fan = Fan::<Words>::default();
        fan.set_chunks(keys.iter().copied(), eye);
        teach(&mut fan, keys, solid);
        fan.refresh();
        fan.back_from(eye, 1.0, For::Sight, form);
        fan.met.keys().copied().collect()
    }

    fn teach(fan: &mut Fan<Words>, keys: &[NodeKey], solid: &dyn Fn(Vec3) -> bool) {
        for k in keys {
            let b = VoxelBuffer::from_fn(64, |x, y, z| if solid(k.to_world(Vec3::new(x as f32, y as f32, z as f32))) { Sample::new(255, Material::Stone) } else { Sample::AIR });
            let m = Masks::of_buffer(&b);
            let cut = (0..63).any(|z| (0..63).any(|y| m.cut(y, z) != 0));
            fan.learn(*k, if cut { Ok(&m) } else { Err(m.row(5, 5) != 0) });
        }
    }

    /// How far the way back from a sample `far` away strays from its straight line, in
    /// samples, at worst over many of them; one level, no chunks. The error builds up with
    /// `Nearest`: a step to a neighbour is straight or slanting, so a line three in ten up goes
    /// straight till it is one in two. By turns it stays by the line.
    #[test]
    fn the_nearest_step_back_strays_and_turns_do_not() {
        let strays = |form: Back, far: i32| {
            let mut worst = 0.0f32;
            for i in 0..400 {
                let from = IVec3::new(far, i % 20 * far / 20, i / 20 * far / 20);
                let (line, mut s) = (from.as_vec3().normalize(), from);
                while s.x > 1 {
                    let q = s.as_vec3() - s.as_vec3() / s.x as f32;
                    s = one_of(q, form, s.x, 0.3);
                    worst = worst.max((s.as_vec3() - line * s.as_vec3().dot(line)).length());
                }
            }
            worst
        };
        let [near, turns] = [Back::Nearest, Back::Turns].map(|f| [60, 240, 960].map(|far| strays(f, far)));
        println!("strays, 60 240 960 away: nearest {near:?}, turns {turns:?}");
        // It grows with the distance, an eighth of it and more.
        assert!(near[0] > 6.0 && near[1] > 3.5 * near[0] && near[2] > 3.5 * near[1]);
        assert!(turns[2] < 6.0, "{turns:?}");
    }

    /// The swift walk reaches the same samples, in chunks of one level over rough ground with
    /// holes and pillars, from many eyes.
    #[test]
    fn the_swift_walk_reaches_the_same() {
        use super::super::swift::Lit;
        let keys: Vec<NodeKey> = (0..27).map(|i| NodeKey { level: 0, index: IVec3::new(i % 3, i / 3 % 3, i / 9) - 1 }).collect();
        let rough = |p: Vec3| {
            let ground = 6.0 * (p.x * 0.11).sin() + 7.0 * (p.z * 0.07).cos() - 5.0;
            (p.y < ground && !(p.x.rem_euclid(17.0) < 2.0 && p.z.rem_euclid(23.0) < 2.0)) || Vec2::new(p.x.rem_euclid(40.0) - 20.0, p.z.rem_euclid(31.0) - 15.0).length() < 2.5
        };
        let mut fan = Fan::<Words>::default();
        teach(&mut fan, &keys, &rough);
        let (mut same, mut other) = (0u32, 0u32);
        for i in 0..12 {
            let r = |k: f32| ((i as f32 + 0.37) * k).fract();
            let eye = Vec3::new(r(0.754_87) * 170.0 - 56.0, 12.0 + r(0.569_84) * 90.0, r(0.618_03) * 170.0 - 56.0);
            if rough(eye.round()) {
                continue;
            }
            fan.set_chunks(keys.iter().copied(), eye);
            fan.refresh();
            fan.turned = r(0.41);
            fan.tree = Some(Tree::new(&keys));
            let mut plain: Vec<Reached> = keys.iter().map(|_| Reached::None).collect();
            let (mut a, mut b) = (vec![false; keys.len()], vec![false; keys.len()]);
            for id in near_to_far(fan.tree.as_ref().unwrap(), eye) {
                plain[id] = fan.back_through(id, eye, Back::Turns, &plain, &mut a, &mut b);
            }
            let (swift, met, _) = fan.swift(eye);
            let mut first = (f32::INFINITY, String::new());
            for id in 0..keys.len() {
                for j in 0..216_000 {
                    let s = UVec3::new(j % 60, j / 60 % 60, j / 3600);
                    let fast = match &swift[id] { Lit::None => false, Lit::All => true, Lit::Some(r) => r[(s.y + 1 + 62 * (s.z + 1)) as usize] >> (s.x + 1) & 1 != 0 };
                    if fast == plain[id].at(s) { same += 1 } else {
                        other += 1;
                        let d = (keys[id].min().as_vec3() - eye) + s.as_vec3();
                        if d.abs().max_element() < first.0 {
                            first = (d.abs().max_element(), format!("eye {eye}: {:?} {s}, {d} from it: swift {fast}", keys[id].index));
                        }
                    }
                }
            }
            println!("{}; {other} so far", first.1);
            println!("eye {i}: met {} and {}", a.iter().filter(|m| **m).count(), met.iter().filter(|m| **m).count());
        }
        println!("{same} the same, {other} not");
        // Rounding of the last digit may turn a step or two.
        assert!(other as f32 <= same as f32 * 1e-3, "{other} of {} differ", same + other);
    }

    /// Flat ground seen from over it, in chunks of three levels: all of it.
    #[test]
    fn open_ground_is_all_reached() {
        let mut keys = Vec::new();
        for i in 0..4 * 4 * 4 {
            let k = NodeKey { level: 2, index: IVec3::new(i % 4, i / 4 % 4, i / 16) - IVec3::new(2, 1, 2) };
            for k in if k.index.x < 0 { k.children().to_vec() } else { vec![k] } {
                if k.level == 1 && k.index.z == 0 { keys.extend(k.children()) } else { keys.push(k) }
            }
        }
        for form in [Back::Any, Back::Turns] {
            for eye in [Vec3::new(37.0, 90.0, 41.0), Vec3::new(-130.0, 300.0, 70.0), Vec3::new(200.0, 40.0, -200.0)] {
                let got = met(&keys, eye, form, &|p| p.y < 22.5);
                let ground: Vec<_> = keys.iter().filter(|k| k.min().y < 22 && k.max().y > 22).collect();
                let lacking: Vec<_> = ground.iter().filter(|k| !got.contains(**k)).collect();
                assert!(lacking.is_empty(), "{form:?} from {eye}: {} of {} not met: {lacking:?}", lacking.len(), ground.len());
            }
        }
    }
}
