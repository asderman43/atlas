//! The light the card is to give a chunk, worked out the plain way: sample by sample through the
//! joined world of all chunks there, and the generator's ground where there is none. Slow; it
//! shares no code with what it checks but the mesher's.

use std::collections::VecDeque;

use atlas_mesh::{Masks, Packed};
use atlas_world::{generator::WorldGen, lod::NodeKey};
use bevy::{math::{IVec2, IVec3, Vec3, Vec3Swizzles as _}, platform::collections::HashMap};

/// Samples from a chunk's own first to the region's, and all along it.
const OUT: i32 = 16;
const SIDE: i32 = 96;

/// All chunks' samples as they are now; `None`: all rock or all air.
pub(super) type World = HashMap<NodeKey, Result<Masks, bool>>;

pub(super) struct Lighting<'a> {
    pub(super) gen: &'a WorldGen,
    pub(super) world: &'a World,
    /// The feet of the torches.
    pub(super) torches: &'a [Vec3],
}

/// The levels of light round a chunk.
pub(super) struct Levels {
    solid: Vec<bool>,
    pub(super) sky: Vec<u8>,
    pub(super) torch: Vec<u8>,
}

fn index(p: IVec3) -> Option<usize> {
    let r = p + OUT;
    (r.cmpge(IVec3::ZERO).all() && r.cmplt(IVec3::splat(SIDE)).all()).then(|| (r.x + SIDE * (r.y + SIDE * r.z)) as usize)
}

impl Lighting<'_> {
    /// Whether world sample `p` is rock to a chunk of `level` that may read `there`, and the chunk
    /// that says so. If none does, the ground is, from `under` its height on.
    fn solid(&self, p: IVec3, under: i32, level: u8, there: &[NodeKey], ground: &mut HashMap<(IVec2, i32), i32>) -> (bool, NodeKey) {
        for level in [level, 1 - level] {
            let key = NodeKey::holding(p, level);
            if there.contains(&key) {
                return match &self.world[&key] {
                    Ok(masks) => {
                        let at = (p - key.sample_origin()).div_euclid(IVec3::splat(key.step()));
                        (masks.row(at.y as usize, at.z as usize) >> at.x & 1 == 1, key)
                    }
                    Err(solid) => (*solid, key),
                };
            }
        }
        // Straight between columns 4 samples apart, in 16ths.
        let apart = 4 << level;
        let c = p.xz().div_euclid(IVec2::splat(apart));
        let t = p.xz() - c * apart;
        let mut h = |x: i32, z: i32| {
            let at = (c + IVec2::new(x, z)) * apart;
            *ground.entry((at, apart)).or_insert_with(|| (self.gen.shape(at.x as f32, at.y as f32).height * 16.0).floor() as i32) as i64
        };
        let (tx, tz, a) = (t.x as i64, t.y as i64, apart as i64);
        let sum = (h(0, 0) * (a - tx) + h(1, 0) * tx) * (a - tz) + (h(0, 1) * (a - tx) + h(1, 1) * tx) * tz;
        ((p.y + under) as i64 * 16 * a * a <= sum, NodeKey::holding(p, 0))
    }

    /// `there`: the chunks its light was worked out from, or is to be.
    pub(super) fn levels(&self, key: NodeKey, there: &[NodeKey]) -> Levels {
        let near: Vec<NodeKey> = there.iter().filter(|k| k.min().xz().cmple(key.max().xz() + 40).all() && k.max().xz().cmpge(key.min().xz() - 40).all()).copied().collect();
        let own = self.world[&key].as_ref().expect("a chunk with a surface");
        let mut ground = HashMap::default();
        let (origin, step) = (key.sample_origin(), key.step());
        let all = || (0..SIDE * SIDE * SIDE).map(|i| IVec3::new(i % SIDE, i / SIDE % SIDE, i / SIDE / SIDE) - OUT);
        let mut solid = vec![false; (SIDE * SIDE * SIDE) as usize];
        for (p, solid) in all().zip(&mut solid) {
            *solid = if p.cmpge(IVec3::ZERO).all() && p.cmplt(IVec3::splat(64)).all() {
                own.row(p.y as usize, p.z as usize) >> p.x & 1 == 1
            } else {
                self.solid(origin + p * step, 0, key.level, &near, &mut ground).0
            };
        }
        let top = near.iter().map(|k| k.max().y).max().unwrap_or(0).max(720);
        let mut sky = vec![0u8; solid.len()];
        for z in 0..SIDE {
            for x in 0..SIDE {
                let mut at = origin + IVec3::new(x - OUT, SIDE - OUT, z - OUT) * step;
                at.y -= step - 1;
                let mut covered = false;
                while at.y <= top && !covered {
                    let (rock, by) = self.solid(at, 3, key.level, &near, &mut ground);
                    covered = rock;
                    // All of one kind up to its end, or a sample at a time.
                    at.y = if matches!(self.world.get(&by), Some(Err(_))) && near.contains(&by) { by.max().y } else { at.y + 1 };
                }
                for y in (0..SIDE).rev() {
                    let i = (x + SIDE * (y + SIDE * z)) as usize;
                    covered |= solid[i];
                    sky[i] = if covered { 0 } else { 15 };
                }
            }
        }
        let mut torch = vec![0u8; solid.len()];
        for foot in self.torches {
            let cell = ((*foot + Vec3::Y * 0.92).floor().as_ivec3() - origin).div_euclid(IVec3::splat(step));
            let corners = |up: i32| (0..8).map(move |i| cell + IVec3::new(i & 1, (i >> 1 & 1) + up, i >> 2)).filter_map(index);
            let open = |i: &usize| !solid[*i];
            if let Some(up) = [0, -1, 1, -2, 2].into_iter().find(|up| corners(*up).any(|i| open(&i))) {
                corners(up).filter(open).for_each(|i| torch[i] = 15);
            }
        }
        let loss = if key.level == 1 { 2 } else { 1 };
        for light in [&mut sky, &mut torch] {
            let mut queue: VecDeque<IVec3> = all().zip(&*light).filter(|(_, l)| **l > 0).map(|(p, _)| p).collect();
            while let Some(p) = queue.pop_front() {
                let level = light[index(p).unwrap()];
                for to in [IVec3::X, IVec3::Y, IVec3::Z].into_iter().flat_map(|d| [p + d, p - d]) {
                    if let Some(i) = index(to).filter(|i| !solid[*i] && level > loss && light[*i] < level - loss) {
                        light[i] = level - loss;
                        queue.push_back(to);
                    }
                }
            }
        }
        Levels { solid, sky, torch }
    }
}

impl Levels {
    /// The mean of the open corners of a point's cell, the nearer the more.
    pub(super) fn at(&self, light: &[u8], p: Vec3) -> f32 {
        let c = p.floor().min(Vec3::splat(62.0));
        let f = p - c;
        let (mut sum, mut all) = (0.0, 0.0);
        for i in 0..8 {
            let d = IVec3::new(i & 1, i >> 1 & 1, i >> 2);
            let at = index(c.as_ivec3() + d).unwrap();
            if !self.solid[at] {
                let w = Vec3::select(d.cmpeq(IVec3::ONE), f, 1.0 - f).element_product().max(1e-4);
                sum += w * light[at] as f32;
                all += w;
            }
        }
        if all == 0.0 { 0.0 } else { sum / all }
    }

    /// Sky light as a normal's w has it, and torch light, per vertex of a cap across `axis` of a
    /// chunk with this (lit) ground; `None` for a corner with rock all round it in the face, which
    /// a build gives full light if all its air has it, and none otherwise.
    pub(super) fn cap(&self, cap: &Packed, axis: usize, ground: &Packed) -> Vec<Option<(u8, u8)>> {
        let at: HashMap<[u32; 3], u8> = ground.positions.iter().zip(&ground.normals).map(|(p, n)| (p.map(f32::to_bits), n[3].unsigned_abs())).collect();
        cap.positions.iter().map(|&p| {
            let q = Vec3::from(p);
            if q.fract() != Vec3::ZERO {
                return Some((at[&p.map(f32::to_bits)], self.at(&self.torch, q).round() as u8));
            }
            let around = || (0..3).filter(|a| *a != axis).flat_map(|a| [-1, 1].map(|s| (a, s))).map(|(a, s)| {
                let mut c = q.as_ivec3();
                c[a] += s;
                index(c).unwrap()
            });
            let beside = |light: &[u8]| around().map(|i| light[i]).max().unwrap();
            around().any(|i| !self.solid[i]).then(|| (1 + (beside(&self.sky) as f32 / 15.0 * 126.0).round() as u8, beside(&self.torch)))
        }).collect()
    }
}
