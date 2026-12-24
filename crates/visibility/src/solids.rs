//! Lines of sight through the chunks' own solid samples.

use std::sync::Arc;

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_mesh::Masks;
use atlas_voxel::APRON;
use atlas_world::{lod::NodeKey, terrain::STRIDE};

use crate::far::FAR_LEVEL;

/// What a chunk is filled with.
#[derive(Clone, Debug)]
pub enum Fill {
    Air,
    Rock,
    Samples(Arc<Masks>),
}

/// What the culling keeps of a built chunk.
#[derive(Clone, Debug)]
pub struct Chunk {
    pub fill: Fill,
    /// Its mesh's world box, if it has one.
    pub bounds: Option<(Vec3, Vec3)>,
}

impl Chunk {
    /// No surface: all rock, or all air.
    pub fn uniform(solid: bool) -> Chunk {
        Chunk { fill: if solid { Fill::Rock } else { Fill::Air }, bounds: None }
    }
}

const NOWHERE: u16 = u16::MAX;

/// Level-0 chunks a side of the grid round the eye; past it lines go free.
const GRID: i32 = 32;

/// The near chunks, found by place: a grid of level-0 chunks round the eye,
/// each with the chunk over it.
pub struct Solids {
    first: IVec3,
    grid: Vec<u16>,
    chunks: Vec<(NodeKey, Fill)>,
}

impl Solids {
    /// Where two lie over one place (one replacing the other), the finer counts.
    pub fn new(chunks: &HashMap<NodeKey, Chunk>, eye: Vec3) -> Solids {
        let first = NodeKey::holding(eye.floor().as_ivec3(), 0).index - GRID / 2;
        let mut out = Solids { first, grid: vec![NOWHERE; (GRID * GRID * GRID) as usize], chunks: Vec::new() };
        for level in (0..FAR_LEVEL).rev() {
            for (&key, chunk) in chunks.iter().filter(|(k, _)| k.level == level) {
                let side = 1 << level;
                let lo = key.index * side - first;
                let (lo, hi) = (lo.max(IVec3::ZERO), (lo + side).min(IVec3::splat(GRID)));
                if lo.cmpge(hi).any() {
                    continue;
                }
                let n = out.chunks.len() as u16;
                out.chunks.push((key, chunk.fill.clone()));
                for z in lo.z..hi.z {
                    for y in lo.y..hi.y {
                        let row = GRID * (y + GRID * z);
                        out.grid[(lo.x + row) as usize..(hi.x + row) as usize].fill(n);
                    }
                }
            }
        }
        out
    }

    /// Whether the grid still lies well round `eye`.
    pub fn covers(&self, eye: Vec3) -> bool {
        (NodeKey::holding(eye.floor().as_ivec3(), 0).index - self.first - GRID / 2).abs().max_element() <= 2
    }

    /// Whether `p` is in the grid: past it lines go free, and prove nothing.
    pub fn holds(&self, p: Vec3) -> bool {
        let l = NodeKey::holding(p.floor().as_ivec3(), 0).index - self.first;
        l.cmpge(IVec3::ZERO).all() && l.cmplt(IVec3::splat(GRID)).all()
    }

    /// The chunk over level-0 chunk `c`.
    fn over(&self, c: IVec3) -> Option<&(NodeKey, Fill)> {
        let l = c - self.first;
        if l.cmplt(IVec3::ZERO).any() || l.cmpge(IVec3::splat(GRID)).any() {
            return None;
        }
        self.chunks.get(self.grid[(l.x + GRID * (l.y + GRID * l.z)) as usize] as usize)
    }

    /// Whether a corner of the cell holding `p` is solid: an eye there may be in
    /// rock, and see through it from behind.
    pub fn in_rock(&self, p: Vec3) -> bool {
        let Some((key, fill)) = self.over(NodeKey::holding(p.floor().as_ivec3(), 0).index) else { return false };
        match fill {
            Fill::Air => false,
            Fill::Rock => true,
            Fill::Samples(m) => {
                let c = ((p - key.sample_origin().as_vec3()) / key.step() as f32).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(62)).as_uvec3();
                m.quad(c.y as usize, c.z as usize).iter().any(|r| r >> c.x & 3 != 0)
            }
        }
    }

    /// Whether a line from `a` gets to within `short` of `b`.
    pub fn clear(&self, a: Vec3, b: Vec3, short: f32) -> bool {
        self.stop(a, b, short).is_none()
    }

    /// Where a line from `a` to within `short` of `b` first meets something
    /// solid, a sample at a time: it may pass what is thinner.
    pub fn stop(&self, a: Vec3, b: Vec3, short: f32) -> Option<Vec3> {
        let length = a.distance(b) - short;
        if length <= 0.0 {
            return None;
        }
        let way = (b - a).normalize();
        // From the grid's corner, so a chunk is found by cutting the fraction.
        let from = a - (self.first * STRIDE as i32 + APRON as i32).as_vec3();
        let end = (GRID * STRIDE as i32) as f32;
        let mut at = 0.0f32;
        while at < length {
            let p = from + way * at;
            if p.min_element() < 0.0 || p.max_element() >= end {
                return None;
            }
            let c = (p / STRIDE as f32).as_ivec3();
            let n = self.grid[(c.x + GRID * (c.y + GRID * c.z)) as usize];
            let chunk = self.chunks.get(n as usize);
            // How far the line stays in the chunk.
            let side = chunk.map_or(1, |c| 1 << c.0.level);
            let lo = chunk.map_or(c, |c| c.0.index * side - self.first);
            let (lo, hi) = ((lo * STRIDE as i32).as_vec3(), ((lo + side) * STRIDE as i32).as_vec3());
            let out = Vec3::select(way.cmpgt(Vec3::ZERO), hi - from, lo - from) / way;
            let out = Vec3::select(way.cmpeq(Vec3::ZERO), Vec3::INFINITY, out).min_element().max(at) + 1e-2;
            match chunk.map(|c| &c.1) {
                None | Some(Fill::Air) => {}
                Some(Fill::Rock) => return Some(a + way * at),
                Some(Fill::Samples(masks)) => {
                    let step = side as f32;
                    let mut q = (p - lo) / step + APRON as f32 + 0.5;
                    for i in 0..((out.min(length) - at) / step).ceil() as usize {
                        let s = q.as_uvec3();
                        if masks.row(s.y as usize & 63, s.z as usize & 63) >> (s.x & 63) & 1 != 0 {
                            return Some(a + way * (at + i as f32 * step));
                        }
                        q += way;
                    }
                }
            }
            at = out;
        }
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use atlas_voxel::{Material, Sample, VoxelBuffer};

    /// A chunk solid where `solid` says (world samples).
    pub(crate) fn chunk(key: NodeKey, solid: impl Fn(Vec3) -> bool) -> Chunk {
        let b = VoxelBuffer::from_fn(64, |x, y, z| if solid(key.to_world(Vec3::new(x as f32, y as f32, z as f32))) { Sample::new(255, Material::Stone) } else { Sample::AIR });
        Chunk { fill: Fill::Samples(Arc::new(Masks::of_buffer(&b))), bounds: None }
    }

    pub(crate) fn key(x: i32, y: i32, z: i32) -> NodeKey {
        NodeKey { level: 0, index: IVec3::new(x, y, z) }
    }

    /// A wall across the second of three chunks with a window in it.
    #[test]
    fn lines_pass_windows_and_not_walls() {
        let wall = |p: Vec3| p.x == 90.0 && !((20.0..30.0).contains(&p.y) && (20.0..30.0).contains(&p.z));
        let chunks: HashMap<NodeKey, Chunk> = (0..3).map(|x| (key(x, 0, 0), chunk(key(x, 0, 0), wall))).collect();
        let eye = Vec3::new(10.0, 25.0, 25.0);
        let solids = Solids::new(&chunks, eye);
        for (to, want) in [(Vec3::new(170.0, 25.0, 25.0), true), (Vec3::new(170.0, 24.0, 27.0), true), (Vec3::new(170.0, 50.0, 25.0), false), (Vec3::new(85.0, 50.0, 25.0), true), (Vec3::new(170.0, 25.0, 55.0), false)] {
            assert_eq!(solids.clear(eye, to, 1.0), want, "{to}");
            assert_eq!(solids.clear(to, eye, 1.0), want, "{to}, back");
        }
        let stop = solids.stop(eye, Vec3::new(170.0, 50.0, 25.0), 1.0).unwrap();
        assert!((stop.x - 90.0).abs() < 1.5, "{stop}");
        assert!(solids.in_rock(Vec3::new(89.5, 50.0, 50.0)) && !solids.in_rock(eye));
        assert!(solids.covers(eye) && !solids.covers(eye + 400.0));
    }

    /// Over noise and across levels: nothing is called blocked that isn't
    /// within a step of rock, and nearly all that is blocked is found.
    #[test]
    fn lines_agree_with_the_samples() {
        let mut seed = 3u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 40) as f32 / (1u32 << 24) as f32
        };
        let balls: Vec<(Vec3, f32)> = (0..50).map(|_| (Vec3::new(next(), next(), next()) * Vec3::new(240.0, 120.0, 120.0), 4.0 + 8.0 * next())).collect();
        let near = |p: Vec3, grown: f32| balls.iter().any(|(c, r)| c.distance(p) < *r + grown);
        // One chunk of level 1, and eight of level 0 beside it.
        let keys = NodeKey { level: 1, index: IVec3::X }.children().into_iter().chain([NodeKey { level: 1, index: IVec3::ZERO }]);
        let chunks: HashMap<NodeKey, Chunk> = keys.map(|k| (k, chunk(k, |p| near(p, 0.0)))).collect();
        let solids = Solids::new(&chunks, Vec3::new(120.0, 60.0, 60.0));
        let (mut blocked, mut found) = (0, 0);
        for _ in 0..4000 {
            let mut p = || Vec3::new(next(), next(), next()) * Vec3::new(230.0, 110.0, 110.0) + 5.0;
            let (a, b) = (p(), p());
            let n = (a.distance(b) * 8.0) as usize + 1;
            let line = |grown: f32| (0..=n).any(|i| near(a.lerp(b, i as f32 / n as f32), grown));
            let clear = solids.clear(a, b, 0.0);
            assert!(clear || line(2.0), "{a} to {b} called blocked");
            if line(-2.0) {
                blocked += 1;
                found += !clear as usize;
            }
        }
        assert!(blocked > 500 && found * 100 >= blocked * 99, "{found} of {blocked} blocked lines found");
    }
}
