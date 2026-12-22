//! Lines of sight to the openings (`docs/culling.md`, "Openings in sight").
//!
//! The sight walk ([`crate::sight`]) knows which way an opening lies, not
//! what stands before it: the bulge of the slope the eye stands on, a hill
//! inside a node. So in hills it went into every cave mouth on the far side of
//! the ground. Here a few lines are drawn from the eye to an opening, through the
//! nodes' own solid samples: one no line reaches is shut, and nothing is seen
//! through it.
//!
//! **It cheats**, though little: lines sample an opening, so one of which a
//! sliver shows between them is shut wrongly. Against that they fall elsewhere
//! in it each time, and an opening once in sight stays open for
//! [`Openings::KEEP`] passes: a sliver missed is soon found, and then kept. The
//! other way it errs freely: lines step a sample at a time, and pass a wall
//! thinner than that.

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_mesh::Masks;
use atlas_voxel::APRON;
use atlas_world::{lod::NodeKey, terrain::STRIDE};

use crate::{
    far::FAR_LEVEL,
    occlusion::{CullData, Tree},
};

/// What a line passes in a node.
enum Fill<'a> {
    Air,
    Rock,
    Samples(&'a Masks),
}

/// The near nodes' solid samples, found by place: a grid of level-0 chunks,
/// each with the node over it.
pub struct Solids<'a> {
    first: IVec3,
    size: IVec3,
    /// Per chunk, its node in `nodes`, or [`NOWHERE`].
    grid: Vec<u16>,
    nodes: Vec<(NodeKey, Fill<'a>)>,
}

const NOWHERE: u16 = u16::MAX;

/// Chunks a side of the grid at most, round the eye: past that lines go free.
const GRID: i32 = 32;

impl<'a> Solids<'a> {
    pub fn new(tree: &Tree, data: &'a HashMap<NodeKey, CullData>, eye: Vec3) -> Solids<'a> {
        let size = IVec3::splat(GRID);
        let first = NodeKey::holding(eye.floor().as_ivec3(), 0).index - size / 2;
        let mut out = Solids { first, size, grid: vec![NOWHERE; (GRID * GRID * GRID) as usize], nodes: Vec::new() };
        for &key in tree.leaves.iter().filter(|k| k.level < FAR_LEVEL) {
            let Some(d) = data.get(&key) else { continue };
            let side = 1 << key.level;
            let (lo, hi) = ((key.index * side - first).max(IVec3::ZERO), (key.index * side - first + side).min(size));
            if lo.cmpge(hi).any() {
                continue;
            }
            let fill = match &d.solid {
                Some(m) => Fill::Samples(m),
                None if d.occlusion.spaces.is_empty() => Fill::Rock,
                None => Fill::Air,
            };
            let n = out.nodes.len() as u16;
            out.nodes.push((key, fill));
            for z in lo.z..hi.z {
                for y in lo.y..hi.y {
                    for x in lo.x..hi.x {
                        out.grid[(x + size.x * (y + size.y * z)) as usize] = n;
                    }
                }
            }
        }
        out
    }

    /// Whether a line from `a` gets to `b`, or within `short` of it.
    pub fn clear(&self, a: Vec3, b: Vec3, short: f32) -> bool {
        let length = a.distance(b) - short;
        if length <= 0.0 {
            return true;
        }
        let way = (b - a).normalize();
        // Places as distances from the grid's corner, so chunks are found by
        // cutting off the fraction.
        let corner = (self.first * STRIDE as i32 + APRON as i32).as_vec3();
        let from = a - corner;
        let end = (self.size * STRIDE as i32).as_vec3();
        let mut at = 0.0f32;
        while at < length {
            let p = from + way * at;
            if !(p.cmpge(Vec3::ZERO).all() && p.cmplt(end).all()) {
                return true;
            }
            let c = (p / STRIDE as f32).as_ivec3();
            let n = self.grid[(c.x + self.size.x * (c.y + self.size.y * c.z)) as usize];
            // How far the line stays in the node over this chunk.
            let side = if n == NOWHERE { 1 } else { 1 << self.nodes[n as usize].0.level };
            let lo = if n == NOWHERE { c } else { self.nodes[n as usize].0.index * side - self.first };
            let (lo, hi) = ((lo * STRIDE as i32).as_vec3(), ((lo + side) * STRIDE as i32).as_vec3());
            let out = Vec3::select(way.cmpgt(Vec3::ZERO), hi - from, lo - from) / way;
            let out = Vec3::select(way.cmpeq(Vec3::ZERO), Vec3::INFINITY, out).min_element().max(at) + 1e-2;
            if n != NOWHERE {
                match &self.nodes[n as usize].1 {
                    Fill::Air => {}
                    Fill::Rock => return false,
                    Fill::Samples(masks) => {
                        let step = side as f32;
                        // The nearest sample to each point, a step apart.
                        let (mut q, dq) = ((p - lo) / step + APRON as f32 + 0.5, way);
                        let steps = ((out.min(length) - at) / step).ceil() as usize;
                        for _ in 0..steps {
                            let i = q.as_uvec3();
                            if masks.row(i.y as usize & 63, i.z as usize & 63) >> (i.x & 63) & 1 != 0 {
                                return false;
                            }
                            q += dq;
                        }
                    }
                }
            }
            at = out;
        }
        true
    }
}

/// Which openings are in sight, kept from pass to pass.
#[derive(Default)]
pub struct Openings {
    /// By opening: the pass it was last found in sight, or shut.
    known: HashMap<(IVec3, IVec3), (u32, bool)>,
    pass: u32,
    pub stats: LineStats,
}

/// What a pass asked.
#[derive(Clone, Copy, Debug, Default)]
pub struct LineStats {
    pub asked: usize,
    pub lines: usize,
    pub shut: usize,
}

impl Openings {
    /// Passes an opening found in sight stays open, and up to as many more, so
    /// they aren't all asked again at once.
    const KEEP: u32 = 24;

    /// Known openings kept before starting over.
    const LIMIT: usize = 20_000;

    /// A pass begins.
    pub fn begin(&mut self) {
        self.pass = self.pass.wrapping_add(1);
        self.stats = LineStats::default();
        if self.known.len() > Self::LIMIT {
            self.known.clear();
        }
    }

    /// What is known of an opening: in sight or shut.
    pub fn known(&self, lo: Vec3, hi: Vec3) -> Option<bool> {
        self.known.get(&(lo.as_ivec3(), hi.as_ivec3())).map(|k| k.1)
    }

    /// Whether a line from one of `eyes` gets to the opening `lo..hi` (a box,
    /// flat for one on a face).
    pub fn in_sight(&mut self, solids: &Solids, eyes: &[Vec3], lo: Vec3, hi: Vec3) -> bool {
        let id = (lo.as_ivec3(), hi.as_ivec3());
        let spread = (id.0.x ^ id.0.y.rotate_left(7) ^ id.0.z.rotate_left(13) ^ id.1.x.rotate_left(3)) as u32;
        // One shut a moment ago gets one line more, elsewhere in it.
        let mut again = false;
        if let Some(&(pass, open)) = self.known.get(&id) {
            let ago = self.pass.wrapping_sub(pass);
            again = !open && ago < Self::KEEP;
            if ago == 0 || (open && ago < Self::KEEP + spread % Self::KEEP) {
                return open;
            }
        }
        self.stats.asked += 1;
        let open = self.look(solids, eyes, lo, hi, spread, again);
        self.stats.shut += !open as usize;
        self.known.insert(id, (self.pass, open));
        open
    }

    fn look(&mut self, solids: &Solids, eyes: &[Vec3], lo: Vec3, hi: Vec3, spread: u32, again: bool) -> bool {
        let size = hi - lo;
        // Round the eye itself.
        if eyes.iter().any(|e| e.clamp(lo, hi).distance_squared(*e) < 16.0) {
            return true;
        }
        // A line per 6 units of it, 4 a side at most (3 of a mouth's box).
        let most = if size.min_element() == 0.0 { 4.0 } else { 3.0 };
        let n = (size / 6.0).ceil().clamp(Vec3::ONE, Vec3::splat(most));
        let count = n.as_uvec3();
        // Where in its cell each falls, other every pass.
        let mut seed = spread ^ self.pass.wrapping_mul(0x9e37_79b9);
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        if again {
            // One, from the eyes in turn.
            let p = lo + size * Vec3::new(next(), next(), next());
            self.stats.lines += 1;
            return solids.clear(eyes[self.pass as usize % eyes.len()], p, 1.0);
        }
        for z in 0..count.z {
            for y in 0..count.y {
                for x in 0..count.x {
                    let in_cell = 0.1 + 0.8 * Vec3::new(next(), next(), next());
                    let p = lo + size * (Vec3::new(x as f32, y as f32, z as f32) + in_cell) / n;
                    for &e in eyes {
                        self.stats.lines += 1;
                        if solids.clear(e, p, 1.0) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::occlusion::tests::{buffer, flat};
    use atlas_voxel::VoxelBuffer;

    /// Leaves of level 0 with these buffers' samples.
    fn data(nodes: &[(NodeKey, VoxelBuffer)]) -> HashMap<NodeKey, CullData> {
        nodes.iter().map(|(k, b)| (*k, CullData::of_node(*k, b, &atlas_mesh::flying_edges::mesh_chunk(b)))).collect()
    }

    /// A wall across the second of three chunks with a window in it: lines
    /// through the window get by, others don't.
    #[test]
    fn lines_pass_windows_and_not_walls() {
        let key = |x| NodeKey { level: 0, index: IVec3::new(x, 0, 0) };
        let air = buffer(|_, _, _| false);
        let wall = buffer(|x, y, z| x == 30 && !((20..30).contains(&y) && (20..30).contains(&z)));
        let data = data(&[(key(0), air.clone()), (key(1), wall), (key(2), air)]);
        let (split, leaves) = flat(IVec3::ZERO, IVec3::new(3, 1, 1));
        let tree = Tree { split: &split, leaves: &leaves };
        let eye = Vec3::new(10.0, 25.0, 25.0);
        let solids = Solids::new(&tree, &data, eye);
        // The window is at world x = 90, y and z 20..30.
        for (to, want) in [(Vec3::new(170.0, 25.0, 25.0), true), (Vec3::new(170.0, 24.0, 27.0), true), (Vec3::new(170.0, 50.0, 25.0), false), (Vec3::new(85.0, 50.0, 25.0), true), (Vec3::new(170.0, 25.0, 55.0), false)] {
            assert_eq!(solids.clear(eye, to, 1.0), want, "{to}");
            assert_eq!(solids.clear(to, eye, 1.0), want, "{to}, back");
        }
        let mut open = Openings::default();
        open.begin();
        assert!(open.in_sight(&solids, &[eye], Vec3::new(122.0, 10.0, 10.0), Vec3::new(122.0, 40.0, 40.0)));
        assert!(!open.in_sight(&solids, &[eye], Vec3::new(122.0, 45.0, 10.0), Vec3::new(122.0, 60.0, 50.0)));
        // Asked again in the pass: known.
        let asked = open.stats.asked;
        assert!(!open.in_sight(&solids, &[eye], Vec3::new(122.0, 45.0, 10.0), Vec3::new(122.0, 60.0, 50.0)));
        assert_eq!(open.stats.asked, asked);
    }

    /// Against a line walked finely over the samples (the nearest one), over
    /// noise and across levels: nothing is called blocked that isn't within a
    /// step of rock, and most of what is blocked is found.
    #[test]
    fn lines_agree_with_the_samples() {
        let mut seed = 3u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 40) as f32 / (1u32 << 24) as f32
        };
        let balls: Vec<(Vec3, f32)> = (0..50).map(|_| (Vec3::new(next(), next(), next()) * Vec3::new(240.0, 120.0, 120.0), 4.0 + 8.0 * next())).collect();
        let solid = |p: Vec3| balls.iter().any(|(c, r)| c.distance(p) < *r);
        // Two level-1 nodes' worth: one node of level 1, eight of level 0.
        let coarse = NodeKey { level: 1, index: IVec3::ZERO };
        let mut leaves: bevy_platform::collections::HashSet<NodeKey> = NodeKey { level: 1, index: IVec3::X }.children().into_iter().collect();
        leaves.insert(coarse);
        let split = Default::default();
        let tree = Tree { split: &split, leaves: &leaves };
        let nodes: Vec<(NodeKey, VoxelBuffer)> = leaves.iter().map(|&k| (k, buffer(|x, y, z| solid(k.to_world(Vec3::new(x as f32, y as f32, z as f32)))))).collect();
        let data = data(&nodes);
        let solids = Solids::new(&tree, &data, Vec3::new(120.0, 60.0, 60.0));
        let (mut blocked, mut found) = (0, 0);
        for _ in 0..4000 {
            let mut p = || Vec3::new(next(), next(), next()) * Vec3::new(230.0, 110.0, 110.0) + 5.0;
            let (a, b) = (p(), p());
            let n = (a.distance(b) * 8.0) as usize + 1;
            let line = |grown: f32| (0..=n).any(|i| {
                let q = a.lerp(b, i as f32 / n as f32);
                balls.iter().any(|(c, r)| c.distance(q) < *r + grown)
            });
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
