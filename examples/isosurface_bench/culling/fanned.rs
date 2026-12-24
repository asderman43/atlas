//! A fan of lines through one metadata, as the game would run it: only what lines
//! meet holds a mesh.

use std::time::{Duration, Instant};

use bevy::platform::collections::{HashMap, HashSet};
use atlas_visibility::meta::{fan::{back::Back, Eyes, Fan, Known as Fill, HOLD}, Meta};
use atlas_world::lod::NodeKey;

use super::{method::{Look, Method}, world::Known};

/// How long a mesh is kept after its chunk was last met.
const KEEP: f32 = 3.0;

pub struct Fanned<M> {
    name: String,
    fan: Fan<M>,
    lines: usize,
    /// By one walk in place of the lines, but for those aimed ([`Fan::walk`]): its cube's bits a side, and whether a face at a time.
    walks: Option<(usize, bool)>,
    /// By a walk that looks back ([`Fan::walk_back`]).
    pub back: Option<Back>,
    /// The same a row at a time ([`Fan::walk_swift`]), by turns or to the nearest sample.
    pub swift: bool,
    /// Meshes held, and since when.
    meshes: HashMap<NodeKey, f32>,
    now: f32,
    /// What the last pass said to draw: in the game an answer comes a frame later.
    said: HashSet<NodeKey>,
    says: HashSet<NodeKey>,
    home: Option<NodeKey>,
}

impl<M: Meta> Fanned<M> {
    pub fn new(name: &str, lines: usize, tiers: Option<f32>, walks: Option<(usize, bool)>) -> Self {
        let mut fan = Fan::default();
        fan.tiers = tiers.is_some();
        fan.meets = tiers.unwrap_or(fan.meets);
        Fanned { name: name.into(), fan, lines, walks, back: None, swift: false, meshes: HashMap::default(), now: 0.0, said: HashSet::default(), says: HashSet::default(), home: None }
    }
}

impl<M: Meta> Method for Fanned<M> {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn start(&mut self, look: &Look) {
        self.fan.set_chunks(look.leaves.iter().copied(), look.eye);
    }

    fn frame(&mut self, look: &Look) -> Duration {
        self.now = look.now;
        self.home = look.leaves.iter().copied().find(|k| k.contains(NodeKey::holding(look.eye.floor().as_ivec3(), 0)));
        self.said = std::mem::take(&mut self.says);
        let eyes = Eyes { now: look.eye, velocity: look.velocity, facing: None };
        if self.swift {
            self.fan.walk_swift(eyes, look.now, self.lines, self.back == Some(Back::Nearest));
        } else if let Some(form) = self.back {
            self.fan.walk_back(eyes, look.now, form);
        } else if let Some((side, by_face)) = self.walks {
            self.fan.walk(eyes, look.now, self.lines, side, by_face);
        } else {
            self.fan.look(eyes, look.now, self.lines);
        }
        self.says = self.fan.met.keys().filter(|k| self.fan.draws(**k, look.now)).copied().collect();
        self.fan.drop_fine(look.now, KEEP);
        let (fan, now, home) = (&self.fan, look.now, self.home);
        self.meshes.retain(|k, since| now - *since < KEEP || fan.near_within(*k, now, KEEP) || home == Some(*k));
        Duration::ZERO
    }

    fn wants(&mut self, look: &Look) -> Vec<NodeKey> {
        let met = self.fan.met.iter().map(|m| *m.0).filter(|k| self.fan.near_within(*k, look.now, HOLD));
        let mut out: Vec<NodeKey> = met.chain(self.home).filter(|k| !self.meshes.contains_key(k) && matches!(self.fan.known.get(k), Some(Fill::Surface(..)))).collect();
        // As the game: one that has its mesh only when its samples are gone.
        let lacks = |k: &NodeKey| !self.meshes.contains_key(k) || (self.fan.tiers && !self.fan.fine.contains_key(k));
        out.extend(self.fan.asked.iter().filter(|a| look.now - a.1 <= HOLD && lacks(a.0)).map(|a| *a.0));
        out.sort_by(|a, b| a.distance(look.eye).total_cmp(&b.distance(look.eye)));
        out
    }

    fn built(&mut self, key: NodeKey, known: &Known) -> Duration {
        let started = Instant::now();
        let fresh = !self.fan.known.contains_key(&key);
        if fresh {
            self.fan.learn(key, known.as_ref().map(|n| &*n.masks).map_err(|s| *s));
        }
        let took = started.elapsed();
        if let Ok(n) = known {
            self.fan.lend(key, n.masks.clone(), self.now);
        }
        self.fan.asked.remove(&key);
        if known.is_ok() {
            // One built only to know it goes again soon if nothing meets it.
            self.meshes.insert(key, if fresh { self.now - KEEP + 0.5 } else { self.now });
        }
        if fresh && known.is_ok() { took } else { Duration::ZERO }
    }

    fn holds(&self, key: NodeKey) -> bool {
        self.meshes.contains_key(&key)
    }

    fn draws(&self, key: NodeKey) -> bool {
        self.holds(key) && (self.said.contains(&key) || self.home == Some(key))
    }

    fn bytes(&self) -> (usize, usize) {
        // The grid; what is met, a key and 24 bytes; a byte and a key a chunk.
        (self.fan.bytes(), 16 * 16 * 16 * 7 * 2 + self.fan.met.len() * 40 + self.fan.known.len() * 24)
    }

    fn at_once(&self) -> usize {
        6
    }

    fn why(&self, key: NodeKey) -> String {
        let ago = |t: Option<f32>| t.map_or("never".into(), |t| format!("{:.2} s ago", self.now - t));
        let met = self.fan.met.get(&key);
        format!("known {}, asked {}, seen {}, near {}", self.fan.known.contains_key(&key), ago(self.fan.asked.get(&key).copied()), ago(met.map(|m| m.at)), ago(met.map(|m| m.near)))
    }

    fn lines(&self) -> usize {
        if self.walks.is_some() { self.fan.tests } else { self.fan.lines }
    }
}
