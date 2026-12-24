//! What the harness asks of a method, and the baseline as one.

use std::time::{Duration, Instant};

use bevy::{math::{IVec3, Vec3}, platform::collections::{HashMap, HashSet}};
use atlas_visibility::{far::{FarSight, Heights, FAR_LEVEL, OVER}, seen::Seen, solids::{Chunk, Fill, Solids}};
use atlas_world::{lod::{NodeKey, Window}, terrain::CHUNK};

use super::world::{Known, Source, World};

/// A frame: the chunks wanted, the eye, how it moves, and the time.
pub struct Look<'a> {
    pub world: &'a World,
    pub leaves: &'a [NodeKey],
    pub eye: Vec3,
    pub velocity: Vec3,
    pub now: f32,
}

pub trait Method {
    fn name(&self) -> String;
    /// Before the first frame: what the game would have at the end of loading.
    fn start(&mut self, look: &Look);
    /// A frame's work; what of it is off the frame, in the background.
    fn frame(&mut self, look: &Look) -> Duration;
    /// Chunks to build, the most pressing first.
    fn wants(&mut self, look: &Look) -> Vec<NodeKey>;
    /// A chunk was built: how long its metadata took.
    fn built(&mut self, key: NodeKey, known: &Known) -> Duration;
    /// Whether it has a chunk's mesh, and draws it.
    fn holds(&self, key: NodeKey) -> bool;
    fn draws(&self, key: NodeKey) -> bool;
    /// Bytes of all chunks' metadata; of tables and working memory.
    fn bytes(&self) -> (usize, usize);
    fn lines(&self) -> usize;
    /// Builds at once, as the game has it.
    fn at_once(&self) -> usize {
        16
    }
    /// What it knows of a chunk, for `why=1`.
    fn why(&self, _key: NodeKey) -> String {
        String::new()
    }
}

const MASKS: usize = 64 * 64 * 8;

/// Lines of sight through the samples (`c43e93b`), as `src/visibility/mod.rs` runs it.
#[derive(Default)]
pub struct Lines {
    chunks: HashMap<NodeKey, Chunk>,
    seen: Seen,
    solids: Option<Solids>,
    heights: Heights,
    far: FarSight,
    /// The eye the horizon was last walked for, and where it was going.
    walked: Option<[Vec3; 2]>,
    /// When a far chunk was last touched.
    touched: HashMap<NodeKey, f32>,
    stand_ins: HashSet<NodeKey>,
    warm: HashSet<NodeKey>,
    home: Option<NodeKey>,
    turn: u32,
}

fn chunk(known: &Known) -> Chunk {
    match known {
        Ok(n) => Chunk { fill: Fill::Samples(n.masks.clone()), bounds: Some(n.bounds) },
        Err(solid) => Chunk::uniform(*solid),
    }
}

fn near(w: Window, k: NodeKey) -> bool {
    let l = k.index - w.origin;
    k.level == 0 && l.cmpge(IVec3::NEG_ONE).all() && l.cmple(w.chunks.as_ivec3()).all()
}

impl Lines {
    fn walk(&mut self, look: &Look) {
        let ahead = (look.velocity * 2.0).clamp_length_max(300.0);
        let to = look.eye + ahead;
        let far = |a: Vec3, b: Vec3, by: f32| ((a - b).abs() / Vec3::new(16.0, 4.0, 16.0)).max_element() > by;
        if self.walked.is_some_and(|[e, t]| !far(e, look.eye, 1.0) && !far(t, to, 2.0)) {
            return;
        }
        self.walked = Some([look.eye, to]);
        let eyes = [look.eye, look.eye + ahead * 0.5, to];
        self.far = FarSight::new(look.world, &self.heights, if ahead.length() > 1.0 { &eyes } else { &eyes[..1] }, OVER);
    }
}

impl Method for Lines {
    fn name(&self) -> String {
        "baseline".into()
    }

    fn start(&mut self, look: &Look) {
        self.walk(look);
        let window = look.world.window(look.eye);
        for &k in look.leaves {
            let lo = k.sample_origin();
            let edited = matches!(&look.world.source, Source::Generated(e) if e.any_in(lo, lo + CHUNK as i32));
            if k.level == 0 && !near(window, k) && look.world.cache.buried(k) && !edited {
                self.stand_ins.insert(k);
                self.chunks.insert(k, Chunk::uniform(true));
            } else if k.level < FAR_LEVEL || self.far.touches(k) {
                self.chunks.insert(k, chunk(&look.world.nodes[&k]));
            }
        }
    }

    fn frame(&mut self, look: &Look) -> Duration {
        let started = Instant::now();
        self.walk(look);
        let off = started.elapsed();
        for k in look.leaves.iter().filter(|k| k.level >= FAR_LEVEL && self.far.touches(**k)) {
            self.touched.insert(*k, look.now);
        }
        let gone: Vec<NodeKey> = self.chunks.keys().filter(|k| k.level >= FAR_LEVEL && !self.far.touches(**k) && self.touched.get(*k).is_none_or(|t| look.now - t > 3.0)).copied().collect();
        for k in gone {
            self.chunks.remove(&k);
            self.seen.forget(k);
            self.solids = None;
        }
        self.home = Some(NodeKey::holding(look.eye.floor().as_ivec3(), 0));
        let solids = self.solids.take().filter(|s| s.covers(look.eye)).unwrap_or_else(|| Solids::new(&self.chunks, look.eye));
        let ahead = (look.velocity * 0.4).clamp_length_max(60.0);
        let eyes = [look.eye, look.eye + ahead];
        self.seen.look(&solids, if ahead.length() > 1.0 { &eyes } else { &eyes[..1] }, self.chunks.iter().map(|(k, c)| (*k, c)));
        for &key in &self.stand_ins {
            for _ in 0..4 {
                self.turn = self.turn.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let t = self.turn;
                let (face, u, v) = (t >> 29, (t >> 8 & 1023) as f32 / 1024.0, (t >> 18 & 1023) as f32 / 1024.0);
                let axis = (face % 3) as usize;
                let mut at = Vec3::ZERO;
                at[axis] = if face < 4 { -0.01 } else { 1.01 };
                (at[(axis + 1) % 3], at[(axis + 2) % 3]) = (u, v);
                let at = key.min().as_vec3() + at * key.size() as f32;
                if solids.holds(at) && solids.clear(look.eye, at, 0.0) {
                    self.warm.insert(key);
                    break;
                }
            }
        }
        self.solids = Some(solids);
        off
    }

    fn wants(&mut self, look: &Look) -> Vec<NodeKey> {
        let mut out: Vec<NodeKey> = look.leaves.iter().filter(|k| if self.stand_ins.contains(*k) { self.warm.contains(*k) } else { !self.chunks.contains_key(*k) && self.far.touches(**k) }).copied().collect();
        out.sort_by(|a, b| a.distance(look.eye).total_cmp(&b.distance(look.eye)));
        out
    }

    fn built(&mut self, key: NodeKey, known: &Known) -> Duration {
        self.stand_ins.remove(&key);
        self.chunks.insert(key, chunk(known));
        self.solids = None;
        Duration::ZERO
    }

    fn holds(&self, key: NodeKey) -> bool {
        self.chunks.get(&key).is_some_and(|c| matches!(c.fill, Fill::Samples(_)))
    }

    fn draws(&self, key: NodeKey) -> bool {
        self.holds(key) && (self.seen.sees(key) || self.home.is_some_and(|h| key.contains(h)))
    }

    fn bytes(&self) -> (usize, usize) {
        let masks = self.chunks.values().filter(|c| matches!(c.fill, Fill::Samples(_))).count();
        // The grid; a look a chunk; the horizon's heights, 1 KB a tile of 512 units.
        (masks * (MASKS + 40), 32 * 32 * 32 * 2 + self.chunks.len() * 64 + 220 * 1024)
    }

    fn lines(&self) -> usize {
        self.seen.lines
    }
}
