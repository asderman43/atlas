//! In place of a pass of lines: one walk through the chunks, near to far, with all the
//! lines at once ([`super::super::cube`]).

use bevy_math::prelude::*;
use bevy_platform::collections::{HashMap, HashSet};

use atlas_world::{lod::{ancestor, NodeKey, LEVELS}, terrain::STRIDE};

use super::{super::{cube::Cube, Meta}, Eyes, Fan, For, Here};

/// The chunks as the tree they are leaves of, kept until they change.
#[derive(Default)]
pub(super) struct Tree {
    ids: HashMap<NodeKey, usize>,
    inner: HashSet<NodeKey>,
    roots: Vec<NodeKey>,
}

impl Tree {
    pub(super) fn new(keys: &[NodeKey]) -> Tree {
        let ids = keys.iter().enumerate().map(|(i, k)| (*k, i)).collect();
        let mut inner: HashSet<NodeKey> = HashSet::default();
        for k in keys {
            for l in (k.level + 1..LEVELS).map(|l| ancestor(*k, l)) {
                if !inner.insert(l) {
                    break;
                }
            }
        }
        let roots: HashSet<NodeKey> = keys.iter().map(|k| ancestor(*k, LEVELS - 1)).collect();
        Tree { ids, inner, roots: roots.into_iter().collect() }
    }
}

/// The chunks so that none comes before one that can hide it: the nearer half first along
/// each way.
pub(super) fn near_to_far(tree: &Tree, eye: Vec3) -> Vec<usize> {
    let Tree { ids, inner, roots } = tree;
    let home = NodeKey::holding(eye.floor().as_ivec3(), LEVELS - 1).index;
    let mut stack = roots.clone();
    stack.sort_unstable_by_key(|k| (-(k.index - home).abs().element_sum(), k.index.to_array()));
    let mut out = Vec::with_capacity(ids.len());
    while let Some(k) = stack.pop() {
        if let Some(id) = ids.get(&k) {
            out.push(*id);
        } else if inner.contains(&k) {
            let near = eye.cmpge((k.min() + k.size() / 2).as_vec3()).bitmask() as usize;
            let children = k.children();
            stack.extend((0..8).rev().map(|i| children[near ^ i]));
        }
    }
    out
}

impl<M: Meta> Fan<M> {
    /// A pass by a walk with a cube of `side` bits: from the eye, but each third from a place
    /// near it or on its way; `by_face`, a face of the cube at a time. And `aimed` lines as [`Fan::look`] sends them.
    pub fn walk(&mut self, eyes: Eyes, now: f32, aimed: usize, side: usize, by_face: bool) {
        // Keeps the books, and sends the lines at chunks not met.
        self.look(eyes, now, aimed);
        if self.in_rock(eyes.now) {
            return;
        }
        let face = by_face.then_some(self.walks % 6);
        self.walks += 1;
        if self.turn % 3 != 0 {
            self.walk_from(eyes.now, now, For::Sight, side, face);
            return;
        }
        let way = self.place(eyes);
        if self.line(eyes.now, way.normalize_or(Vec3::Y), way.length() + 1.0, now, For::Way) {
            self.walk_from(eyes.now + way, now, For::Near, side, face);
        }
    }

    /// The way to a place near the eye, or that it is going to.
    pub(super) fn place(&mut self, eyes: Eyes) -> Vec3 {
        if eyes.velocity != Vec3::ZERO && self.turn % 2 == 0 {
            (eyes.velocity * Eyes::AHEAD.0 * self.random()).clamp_length_max(Eyes::AHEAD.1)
        } else if self.turn % 4 == 1 {
            Vec3::Y * Eyes::UP * self.random()
        } else {
            (self.scatter() * 2.0 * Eyes::ROUND).clamp_length_max(Eyes::ROUND)
        }
    }

    fn walk_from(&mut self, eye: Vec3, now: f32, what: For, side: usize, face: Option<usize>) {
        // Other lines each pass.
        let mut cube = Cube::new(side, Vec2::new(self.random() - 0.5, self.random() - 0.5));
        if let Some(f) = face {
            cube.only(f);
        }
        if self.tree.is_none() {
            self.tree = Some(Tree::new(&self.keys));
        }
        for id in near_to_far(self.tree.as_ref().unwrap(), eye) {
            let key = self.keys[id];
            if matches!(self.here[id], Here::Air) {
                continue;
            }
            let (lo, size) = (key.min().as_vec3() - eye, key.size() as f32);
            if !cube.meets(lo, lo + size, false) {
                continue;
            }
            let met = match &self.here[id] {
                Here::Surface(m, ..) => m.shade(&mut cube, lo, size / STRIDE as f32).unwrap_or(false),
                Here::Rock => {
                    cube.meets(lo, lo + size, true);
                    false
                }
                Here::Unknown => {
                    self.asked.insert(key, now);
                    cube.meets(lo, lo + size, true);
                    false
                }
                Here::Air => false,
            };
            if met {
                let to = lo + size * 0.5;
                self.meet(id, eye + to, to.normalize_or(Vec3::Y), now, what);
            }
            if cube.dark() {
                break;
            }
        }
        self.tests = cube.tests;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No chunk comes before one that lies between it and the eye.
    #[test]
    fn nearer_chunks_come_first() {
        let eye = Vec3::new(70.0, 100.0, 200.0);
        let mut keys: Vec<NodeKey> = Vec::new();
        for i in 0..8 * 8 * 8 {
            let k = NodeKey { level: 1, index: IVec3::new(i % 8, i / 8 % 8, i / 64) - 4 };
            if k.distance(eye) < 100.0 { keys.extend(k.children()) } else { keys.push(k) }
        }
        let ids: HashMap<NodeKey, usize> = keys.iter().enumerate().map(|(i, k)| (*k, i)).collect();
        let order = near_to_far(&Tree::new(&keys), eye);
        assert_eq!(order.len(), keys.len());
        let mut place = vec![0; keys.len()];
        order.iter().enumerate().for_each(|(n, id)| place[*id] = n);
        for i in 0..4000 {
            let r = |k: u32| ((i as f32 + 0.5) * 0.618_034 * k as f32).fract() - 0.5;
            let d = Vec3::new(r(1), r(2), r(5)).normalize();
            let mut last = 0;
            for step in 0..400 {
                let p = (eye + d * step as f32).floor().as_ivec3();
                if let Some(id) = (0..2).find_map(|l| ids.get(&NodeKey::holding(p, l))) {
                    assert!(place[*id] >= last, "{:?} before one nearer", keys[*id]);
                    last = place[*id];
                }
            }
        }
    }
}
