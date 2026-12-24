//! Which chunks are in sight: those a line from the eye gets to the surface of.
//!
//! Each chunk keeps one point of its surface that was in sight. While a line
//! still gets there, the chunk is in sight, and that one line is all it costs.
//! When none does, points are tried at random, a few a frame, until one is seen;
//! after [`GIVE_UP`] in vain the chunk is out of sight, and is still tried now
//! and then. So a chunk is in sight until found otherwise, and one that comes
//! into view is found in a few frames, the sooner the more of it shows.
//!
//! It can miss a sliver of a chunk for a moment; it never keeps drawing what the
//! ground hides. Nothing has to be worked out when chunks come and go.

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_mesh::Masks;
use atlas_voxel::APRON;
use atlas_world::{lod::NodeKey, terrain::STRIDE};

use crate::solids::{Chunk, Fill, Solids};

/// Points tried in vain before a chunk is out of sight.
pub const GIVE_UP: u32 = 256;

/// Points tried at once in a chunk.
const TRIES: u32 = 8;

/// A chunk whose point is in sight, and one given up, are looked at every so many
/// frames, a share of them each; one in doubt every frame.
const TURNS: u32 = 4;

/// What is known of a chunk.
#[derive(Clone, Copy, Debug, Default)]
struct Look {
    /// A point of it in sight.
    point: Option<Vec3>,
    /// The last one there was: the next is often beside it.
    last: Option<Vec3>,
    misses: u32,
}

#[derive(Debug)]
pub struct Seen {
    chunks: HashMap<NodeKey, Look>,
    random: Random,
    turn: u32,
    /// Lines drawn in the last [`Seen::look`].
    pub lines: usize,
}

impl Default for Seen {
    fn default() -> Self {
        Seen { chunks: HashMap::default(), random: Random(0x9e37_79b9), turn: 0, lines: 0 }
    }
}

#[derive(Debug)]
struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    /// An owned cell's coordinate, in buffer samples.
    fn cell(&mut self) -> usize {
        APRON + (self.next() >> 8) as usize % STRIDE
    }
}

impl Seen {
    /// Looks at every chunk once more, from `eyes`: where the eye is, and where
    /// it will be soon, so what comes into view is found before it does.
    pub fn look<'a>(&mut self, solids: &Solids, eyes: &[Vec3], chunks: impl IntoIterator<Item = (NodeKey, &'a Chunk)>) {
        self.lines = 0;
        self.turn = self.turn.wrapping_add(1);
        for (key, chunk) in chunks {
            let Fill::Samples(masks) = &chunk.fill else { continue };
            let look = self.chunks.entry(key).or_default();
            let turn = (key.index.x + 2 * key.index.y + 3 * key.index.z) as u32;
            if (look.point.is_some() || look.misses >= GIVE_UP) && (self.turn.wrapping_add(turn)) % TURNS != 0 {
                continue;
            }
            // The surface lies within a cell of the points tried.
            let short = 1.5 * key.step() as f32;
            let mut clear = |eye: Vec3, p: Vec3| {
                self.lines += 1;
                solids.clear(eye, p, short)
            };
            if let Some(p) = look.point {
                if eyes.iter().any(|&e| clear(e, p)) {
                    continue;
                }
                *look = Look { point: None, last: Some(p), misses: 0 };
            }
            for i in 0..TRIES {
                let cell = match (i % 4, look.last) {
                    (0, Some(p)) => beside(masks, &mut self.random, key, p),
                    (1 | 2, _) => ground(masks, &mut self.random),
                    _ => anywhere(masks, &mut self.random),
                };
                let eye = eyes[(self.random.next() >> 16) as usize % eyes.len()];
                if let Some(p) = cell.map(|c| key.to_world(c.as_vec3() + 0.5)).filter(|&p| clear(eye, p)) {
                    look.point = Some(p);
                    break;
                }
                look.misses = look.misses.saturating_add(1);
            }
        }
    }

    /// Whether a chunk is in sight, as far as is known.
    pub fn sees(&self, key: NodeKey) -> bool {
        self.chunks.get(&key).is_none_or(|l| l.point.is_some() || l.misses < GIVE_UP)
    }

    /// The point of a chunk in sight.
    pub fn point(&self, key: NodeKey) -> Option<Vec3> {
        self.chunks.get(&key)?.point
    }

    /// A chunk is gone.
    pub fn forget(&mut self, key: NodeKey) {
        self.chunks.remove(&key);
    }

    /// The ground changed at `key` (dug, built): it and those round it may be in
    /// sight after all.
    pub fn doubt(&mut self, key: NodeKey) {
        let (lo, hi) = (key.min() - key.size(), key.max() + key.size());
        for (k, look) in &mut self.chunks {
            if k.min().cmplt(hi).all() && k.max().cmpgt(lo).all() {
                look.misses = 0;
            }
        }
    }

    /// Points of a chunk's surface as they are tried, for tools and tests.
    pub fn points(&mut self, key: NodeKey, chunk: &Chunk, count: usize) -> Vec<Vec3> {
        let Fill::Samples(masks) = &chunk.fill else { return Vec::new() };
        (0..count).filter_map(|i| if i % 2 == 0 { ground(masks, &mut self.random) } else { anywhere(masks, &mut self.random) }).map(|c| key.to_world(c.as_vec3() + 0.5)).collect()
    }
}

/// The top of a column's ground. Most of a chunk's surface is caves, and most of
/// what is seen of it is this.
fn ground(masks: &Masks, random: &mut Random) -> Option<UVec3> {
    let (x, z) = (random.cell(), random.cell());
    (APRON..APRON + STRIDE).rev().find(|&y| masks.row(y, z) >> x & 1 != 0).map(|y| UVec3::new(x as u32, y as u32, z as u32))
}

/// A cell of the surface.
fn anywhere(masks: &Masks, random: &mut Random) -> Option<UVec3> {
    for _ in 0..16 {
        let (y, z) = (random.cell(), random.cell());
        let mut cut = masks.cut(y, z) >> APRON & ((1 << STRIDE) - 1);
        if cut != 0 {
            for _ in 0..(random.next() >> 8) % cut.count_ones() {
                cut &= cut - 1;
            }
            return Some(UVec3::new(cut.trailing_zeros() + APRON as u32, y as u32, z as u32));
        }
    }
    None
}

/// A cell of the surface within a few of `p`.
fn beside(masks: &Masks, random: &mut Random, key: NodeKey, p: Vec3) -> Option<UVec3> {
    let c = ((p - key.sample_origin().as_vec3()) / key.step() as f32).as_ivec3();
    let mut off = || (random.next() >> 8) as i32 % 13 - 6;
    let (lo, hi) = (APRON as i32, (APRON + STRIDE) as i32 - 1);
    let (x, z, y) = ((c.x + off()).clamp(lo, hi), (c.z + off()).clamp(lo, hi), c.y + off());
    let cut = |y: i32| (lo..=hi).contains(&y) && masks.cut(y as usize, z as usize) >> x & 1 != 0;
    (0..8).flat_map(|d| [y + d, y - d]).find(|&y| cut(y)).map(|y| IVec3::new(x, y, z).as_uvec3())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solids::tests::{chunk, key};

    type Chunks = HashMap<NodeKey, Chunk>;

    /// Chunks `lo..hi` of level 0, solid where `solid` says.
    fn land(lo: IVec3, hi: IVec3, solid: impl Fn(Vec3) -> bool) -> Chunks {
        let mut out = Chunks::default();
        for z in lo.z..hi.z {
            for y in lo.y..hi.y {
                for x in lo.x..hi.x {
                    out.insert(key(x, y, z), chunk(key(x, y, z), &solid));
                }
            }
        }
        out
    }

    fn looked(seen: &mut Seen, chunks: &Chunks, eye: Vec3, times: usize) {
        let solids = Solids::new(chunks, eye);
        for _ in 0..times {
            seen.look(&solids, &[eye], chunks.iter().map(|(k, c)| (*k, c)));
        }
    }

    /// Ground at 40 with a wall to 110 between: what is before the wall is in
    /// sight, what is behind it isn't, until the eye rises over it.
    #[test]
    fn a_ridge_hides_what_is_behind_it() {
        let chunks = land(IVec3::ZERO, IVec3::new(5, 2, 1), |p| p.y < if (125.0..135.0).contains(&p.x) { 110.0 } else { 40.0 });
        let mut seen = Seen::default();
        let low = Vec3::new(20.0, 50.0, 30.0);
        // Nothing is hidden before it was tried enough.
        looked(&mut seen, &chunks, low, 8);
        assert!(chunks.keys().all(|k| seen.sees(*k)));
        looked(&mut seen, &chunks, low, 400);
        let sees = |seen: &Seen| (0..5).map(|x| seen.sees(key(x, 0, 0))).collect::<Vec<_>>();
        assert_eq!(sees(&seen), [true, true, true, false, false]);
        // Then a frame costs a quarter of a line a chunk in sight, two for others.
        assert!(seen.lines <= 2 * chunks.len() + 8, "{} lines", seen.lines);
        looked(&mut seen, &chunks, Vec3::new(20.0, 300.0, 30.0), 400);
        assert_eq!(sees(&seen), [true, true, true, true, true]);
        looked(&mut seen, &chunks, low, 400);
        assert_eq!(sees(&seen), [true, true, true, false, false]);
    }

    /// A cave under the ground: hidden from above, joined to the air by a shaft
    /// aside or not; seen from inside it.
    #[test]
    fn caves_are_hidden_from_above_whatever_joins_them() {
        let cave = |p: Vec3| (10.0..230.0).contains(&p.x) && (20.0..30.0).contains(&p.y) && (20.0..40.0).contains(&p.z);
        let shaft = |p: Vec3| (200.0..206.0).contains(&p.x) && (28.0..34.0).contains(&p.z) && p.y > 25.0;
        let chunks = land(IVec3::ZERO, IVec3::new(4, 3, 1), |p| p.y < 130.0 && !cave(p) && !shaft(p));
        let mut seen = Seen::default();
        looked(&mut seen, &chunks, Vec3::new(20.0, 140.0, 30.0), 400);
        for x in 0..4 {
            assert!(!seen.sees(key(x, 0, 0)) && seen.sees(key(x, 2, 0)), "{x}");
        }
        looked(&mut seen, &chunks, Vec3::new(20.0, 25.0, 30.0), 400);
        for x in 0..4 {
            assert!(seen.sees(key(x, 0, 0)) && !seen.sees(key(x, 2, 0)), "{x}, from inside");
        }
    }

    /// Dug open, a chunk given up is found again; gone, nothing is known of it.
    #[test]
    fn digging_shows_what_was_hidden() {
        let wall = |p: Vec3| (70.0..80.0).contains(&p.x) || p.y < 10.0;
        let mut chunks = land(IVec3::ZERO, IVec3::new(3, 1, 1), wall);
        let mut seen = Seen::default();
        let eye = Vec3::new(20.0, 30.0, 30.0);
        looked(&mut seen, &chunks, eye, 400);
        assert!(!seen.sees(key(2, 0, 0)));
        chunks.insert(key(1, 0, 0), chunk(key(1, 0, 0), |p| wall(p) && Vec2::new(p.y - 30.0, p.z - 30.0).length() > 12.0));
        seen.doubt(key(1, 0, 0));
        assert!(seen.sees(key(2, 0, 0)), "doubted: in sight until found otherwise");
        looked(&mut seen, &chunks, eye, 400);
        assert!(seen.sees(key(2, 0, 0)) && seen.point(key(2, 0, 0)).is_some());
        seen.forget(key(2, 0, 0));
        assert!(seen.point(key(2, 0, 0)).is_none());
    }
}
