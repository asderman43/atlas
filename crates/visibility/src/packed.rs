//! Packed spaces (`docs/occluder/packed-spaces.md`): the cave walk's spaces
//! in 16 or 32 bytes, on flat arrays.
//!
//! - **Tiles.** Each face's 60 × 60 squares are cut into T × T tiles, a tile
//!   set when any square in it is ([`tiles`]). OR only adds overlap between
//!   neighbours, so the walk reaches the same spaces or more: it hides
//!   less, never wrongly.
//! - **Spaces.** [`PackedSpace16`] (4 × 4 tiles, a `u128`) and
//!   [`PackedSpace32`] (6 × 6, `[u64; 4]`): six faces' tiles, the pieces,
//!   and whether the space touches one face only (a dead end).
//! - **The walk** ([`FlatSpaces`]): every leaf's spaces in one array, the
//!   leaves along a Z-order curve, each leaf's neighbours across each face
//!   worked out once, and bitsets for what is entered. No hashing, no tree
//!   descent and no allocation per step.
//!
//! Across a change of level, tiles nest: for T dividing 60, a fine tile is
//! `60 / T` fine cells, a coarse one `60 / T · 2^gap` of them, and a fine
//! face starts a multiple of 60 fine cells into the coarse one. So each
//! fine tile lies in exactly one coarse tile, at every gap, and a table per
//! neighbour maps one side's tiles onto the other's.
//!
//! The flat walk reaches exactly what [`crate::occlusion::cave_walk`]
//! reaches on masks expanded back from the tiles ([`coarsened`]): same
//! order, same first arrivals. The tests check it.

use std::collections::VecDeque;

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_world::lod::{NodeKey, LEVELS};

use crate::{
    occlusion::{beyond, face_axes, opposite, CullData, Face, Reached, Space, Tree, CELLS, FACES},
    pieces::PieceSet,
};

/// A 60 × 60 face mask (`Face`) as `t × t` tiles, bit `t·i + j` for the
/// tile `i` along the face's rows and `j` along its bits; set where any
/// square in the tile is.
pub fn tiles(face: &Face, t: usize) -> u64 {
    debug_assert!(CELLS.is_multiple_of(t) && t * t <= 64);
    let w = CELLS / t;
    let run = (1u64 << w) - 1;
    let mut out = 0;
    for i in 0..t {
        let m = face[w * i..w * (i + 1)].iter().fold(0, |a, r| a | r);
        if m == 0 {
            continue;
        }
        for j in 0..t {
            if m >> (w * j) & run != 0 {
                out |= 1 << (t * i + j);
            }
        }
    }
    out
}

/// Tiles back to a face mask: every square of a set tile.
pub fn expand(bits: u64, t: usize) -> Face {
    let w = CELLS / t;
    let run = (1u64 << w) - 1;
    let mut face = [0u64; CELLS];
    for i in 0..t {
        let row = (0..t).filter(|j| bits >> (t * i + j) & 1 != 0).fold(0, |a, j| a | run << (w * j));
        face[w * i..w * (i + 1)].iter_mut().for_each(|r| *r = row);
    }
    face
}

/// A space with its faces rounded up to `t × t` tiles: what a packed space
/// knows of it, as masks today's walk reads.
pub fn coarsened(space: &Space, t: usize) -> Space {
    Space { faces: std::array::from_fn(|f| expand(tiles(&space.faces[f], t), t)), pieces: space.pieces }
}

/// A space packed into a few bytes: its faces' tiles, pieces and whether it
/// is a dead end.
pub trait PackedSpace: Copy + PartialEq + Send + Sync + 'static {
    /// Tiles per side of a face.
    const T: usize;
    fn pack(space: &Space) -> Self;
    /// Face `f`'s tiles (bit `T·i + j`).
    fn face(&self, f: usize) -> u64;
    fn pieces(&self) -> PieceSet;
    /// It touches one face only: entered through it, the walk goes no
    /// further.
    fn dead_end(&self) -> bool;
}

const PIECE_BITS: usize = 27;
const _: () = assert!(crate::pieces::ALL_PIECES == (1 << PIECE_BITS) - 1);

fn touched_faces(space: &Space) -> u32 {
    (0..FACES).filter(|&f| space.touches(f)).count() as u32
}

/// Four × four tiles a face, one `u128`: faces at bits `16f..16f + 16`,
/// pieces at 96–122, dead end at 123.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PackedSpace16(u128);

impl PackedSpace for PackedSpace16 {
    const T: usize = 4;

    fn pack(space: &Space) -> Self {
        let mut s = 0u128;
        for f in 0..FACES {
            s |= (tiles(&space.faces[f], Self::T) as u128) << (16 * f);
        }
        s |= (space.pieces as u128) << 96;
        s |= ((touched_faces(space) == 1) as u128) << 123;
        PackedSpace16(s)
    }

    #[inline]
    fn face(&self, f: usize) -> u64 {
        (self.0 >> (16 * f)) as u16 as u64
    }

    fn pieces(&self) -> PieceSet {
        (self.0 >> 96) as PieceSet & ((1 << PIECE_BITS) - 1)
    }

    #[inline]
    fn dead_end(&self) -> bool {
        self.0 >> 123 & 1 != 0
    }
}

/// Six × six tiles a face, four `u64` (32-aligned: two to a cache line):
/// faces at bits `36f..36f + 36`, pieces at 216–242, dead end at 243.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(align(32))]
pub struct PackedSpace32([u64; 4]);

impl PackedSpace32 {
    fn get(&self, at: usize, len: usize) -> u64 {
        let (w, s) = (at / 64, at % 64);
        let mut v = self.0[w] >> s;
        if s + len > 64 {
            v |= self.0[w + 1] << (64 - s);
        }
        v & ((1u64 << len) - 1)
    }

    fn set(&mut self, at: usize, value: u64) {
        let (w, s) = (at / 64, at % 64);
        self.0[w] |= value << s;
        if s > 0 && w + 1 < 4 {
            self.0[w + 1] |= value >> (64 - s);
        }
    }
}

impl PackedSpace for PackedSpace32 {
    const T: usize = 6;

    fn pack(space: &Space) -> Self {
        let mut s = PackedSpace32::default();
        for f in 0..FACES {
            s.set(36 * f, tiles(&space.faces[f], Self::T));
        }
        s.set(216, space.pieces as u64);
        s.set(243, (touched_faces(space) == 1) as u64);
        s
    }

    #[inline]
    fn face(&self, f: usize) -> u64 {
        self.get(36 * f, 36)
    }

    fn pieces(&self) -> PieceSet {
        self.get(216, PIECE_BITS) as PieceSet
    }

    #[inline]
    fn dead_end(&self) -> bool {
        self.0[3] >> (243 - 192) & 1 != 0
    }
}

/// A leaf's neighbour across one of its faces.
#[derive(Clone, Copy)]
struct Adj {
    node: u32,
    /// Into [`FlatSpaces::maps`]: the leaf's tiles on that face onto the
    /// neighbour's; [`SAME`] for a neighbour of the same level (the same
    /// tiles).
    map: u32,
}

const SAME: u32 = u32::MAX;

/// Where the walk starts in the queue, in place of a space index.
const START: u32 = u32::MAX;

/// Every leaf's spaces, packed, on flat arrays, with each leaf's
/// neighbours: the cave walk's data ([`mod@self`]).
pub struct FlatSpaces<P> {
    /// The leaves, along a Z-order curve.
    keys: Vec<NodeKey>,
    index: HashMap<NodeKey, u32>,
    /// Leaf `n`'s spaces are `spaces[first[n]..first[n + 1]]`.
    first: Vec<u32>,
    spaces: Vec<P>,
    /// Leaf `n`'s neighbours across face `f` are
    /// `adj[adj_first[6n + f]..adj_first[6n + f + 1]]`, in the order
    /// [`Tree::leaves_in`] gives them.
    adj_first: Vec<u32>,
    adj: Vec<Adj>,
    /// Per source tile, the target tiles it lies on or holds.
    maps: Vec<[u64; 36]>,
    /// Leaves the sky walk starts from (no surface, open everywhere).
    sky: Vec<u32>,
}

/// What a flat walk entered: bitsets over leaves and spaces.
#[derive(Clone, Debug)]
pub struct FlatReach {
    nodes: Vec<u64>,
    spaces: Vec<u64>,
}

fn has(bits: &[u64], i: u32) -> bool {
    bits[i as usize / 64] >> (i % 64) & 1 != 0
}

/// Sets bit `i`; whether it was clear.
fn insert(bits: &mut [u64], i: u32) -> bool {
    let (w, b) = (i as usize / 64, 1u64 << (i % 64));
    let new = bits[w] & b == 0;
    bits[w] |= b;
    new
}

/// A node's place on a Z-order curve: its lowest cell in level-0 nodes,
/// 21 bits an axis interleaved, then its level.
pub(crate) fn morton(key: NodeKey) -> (u64, u8) {
    let spread = |v: i32| {
        let mut x = ((v.div_euclid(CELLS as i32) + (1 << 20)) as u64) & ((1 << 21) - 1);
        x = (x | x << 32) & 0x1f_0000_0000_ffff;
        x = (x | x << 16) & 0x1f_0000_ff00_00ff;
        x = (x | x << 8) & 0x100f_00f0_0f00_f00f;
        x = (x | x << 4) & 0x10c3_0c30_c30c_30c3;
        (x | x << 2) & 0x1249_2492_4924_9249
    };
    let m = key.min();
    (spread(m.x) | spread(m.y) << 1 | spread(m.z) << 2, key.level)
}

impl<P: PackedSpace> FlatSpaces<P> {
    /// From the tree as selected and its leaves' data, which must be of spaces
    /// unsplit ([`crate::regions::SampleSpaces::unsplit`]: this walk knows no
    /// mouths). Leaves without data
    /// (still building) are one space open everywhere, as in the walk.
    pub fn new(tree: &Tree, data: &HashMap<NodeKey, CullData>) -> Self {
        let mut keys: Vec<NodeKey> = tree.leaves.iter().copied().collect();
        keys.sort_unstable_by_key(|&k| morton(k));
        let index: HashMap<NodeKey, u32> = keys.iter().enumerate().map(|(i, k)| (*k, i as u32)).collect();
        let (mut first, mut spaces, mut sky) = (Vec::with_capacity(keys.len() + 1), Vec::new(), Vec::new());
        let all = P::pack(&Space::ALL);
        for (n, k) in keys.iter().enumerate() {
            first.push(spaces.len() as u32);
            match data.get(k) {
                Some(d) => {
                    spaces.extend((0..d.occlusion.spaces.len()).map(|s| P::pack(&d.occlusion.spaces.space(s))));
                    if d.bounds.is_none() && d.occlusion.spaces.is_open() {
                        sky.push(n as u32);
                    }
                }
                None => spaces.push(all),
            }
        }
        first.push(spaces.len() as u32);
        let (mut adj_first, mut adj, mut maps) = (Vec::with_capacity(6 * keys.len() + 1), Vec::new(), Vec::new());
        let mut near = Vec::new();
        for &k in &keys {
            for f in 0..FACES {
                adj_first.push(adj.len() as u32);
                let (lo, hi) = beyond(k, f);
                near.clear();
                tree.leaves_in(lo, hi, &mut near);
                for &m in &near {
                    let map = if m.level == k.level {
                        SAME
                    } else {
                        maps.push(tile_map(k, m, f, P::T));
                        maps.len() as u32 - 1
                    };
                    adj.push(Adj { node: index[&m], map });
                }
            }
        }
        adj_first.push(adj.len() as u32);
        FlatSpaces { keys, index, first, spaces, adj_first, adj, maps, sky }
    }

    /// Bytes of the arrays the walk reads (not the key index).
    pub fn bytes(&self) -> usize {
        use std::mem::size_of;
        self.keys.len() * size_of::<NodeKey>() + self.first.len() * 4 + self.spaces.len() * size_of::<P>() + self.adj_first.len() * 4 + self.adj.len() * size_of::<Adj>() + self.maps.len() * size_of::<[u64; 36]>()
    }

    pub fn space_count(&self) -> usize {
        self.spaces.len()
    }

    /// The leaf holding sample-space point `p`.
    fn leaf_at(&self, p: IVec3) -> Option<u32> {
        (0..LEVELS).find_map(|l| self.index.get(&NodeKey::holding(p, l)).copied())
    }

    fn range(&self, n: u32) -> std::ops::Range<u32> {
        self.first[n as usize]..self.first[n as usize + 1]
    }

    /// [`crate::occlusion::cave_walk`] on the packed spaces: from the eye's
    /// space (`None`: every face of its leaf), never back against a
    /// direction taken. With `every_arrival`, a space entered again with
    /// directions that allow an exit its earlier arrivals didn't is walked
    /// from again (today's walk takes the first arrival only).
    pub fn cave_walk(&self, eye: Vec3, start: Option<Space>, every_arrival: bool) -> Option<FlatReach> {
        let first = self.leaf_at(eye.floor().as_ivec3())?;
        let start = P::pack(&start.unwrap_or(Space::ALL));
        let mut reach = self.empty_reach();
        let mut seeded = false;
        for s in self.range(first) {
            if self.spaces[s as usize] == start {
                insert(&mut reach.spaces, s);
                seeded = true;
            }
        }
        // None matches (data older than the eye's samples): all of them.
        if !seeded {
            for s in self.range(first) {
                insert(&mut reach.spaces, s);
            }
        }
        self.walk(&mut reach, vec![(START, first, 0)], &start, true, every_arrival);
        Some(reach)
    }

    /// [`crate::occlusion::sky_spaces`] on the packed spaces: every space
    /// joined to the open leaves over the land, any way round.
    pub fn sky_walk(&self) -> FlatReach {
        let mut reach = self.empty_reach();
        let mut starts = Vec::new();
        for &n in &self.sky {
            let s = self.first[n as usize];
            insert(&mut reach.spaces, s);
            starts.push((s, n, 0));
        }
        self.walk(&mut reach, starts, &P::pack(&Space::ALL), false, false);
        reach
    }

    fn empty_reach(&self) -> FlatReach {
        FlatReach { nodes: vec![0; self.keys.len().div_ceil(64)], spaces: vec![0; self.spaces.len().div_ceil(64)] }
    }

    fn walk(&self, reach: &mut FlatReach, starts: Vec<(u32, u32, u8)>, start: &P, directional: bool, every_arrival: bool) {
        let mut queue: VecDeque<(u32, u32, u8)> = starts.into();
        // With every arrival: per space, the direction sets it was entered
        // with (a bit per set of six).
        let mut arrivals: HashMap<u32, u64> = HashMap::default();
        if every_arrival {
            for &(s, _, d) in &queue {
                arrivals.insert(s, 1 << d);
            }
            for s in self.spaces_in(reach) {
                arrivals.entry(s).or_insert(1);
            }
        }
        while let Some((s, n, directions)) = queue.pop_front() {
            insert(&mut reach.nodes, n);
            let space = if s == START { start } else { &self.spaces[s as usize] };
            for f in 0..FACES {
                let face = space.face(f);
                if directions & (1 << opposite(f)) != 0 || face == 0 {
                    continue;
                }
                let next_directions = if directional { directions | 1 << f } else { 0 };
                let back = opposite(f);
                let (a, b) = (self.adj_first[6 * n as usize + f], self.adj_first[6 * n as usize + f + 1]);
                for adj in &self.adj[a as usize..b as usize] {
                    let ours = if adj.map == SAME { face } else { onto(face, &self.maps[adj.map as usize]) };
                    for t in self.range(adj.node) {
                        let theirs = &self.spaces[t as usize];
                        if ours & theirs.face(back) == 0 {
                            continue;
                        }
                        let new = if every_arrival {
                            let seen = arrivals.entry(t).or_insert(0);
                            // A set entered before that is a subset of
                            // this one allows every exit this one does.
                            let mut sets = *seen;
                            let mut dominated = false;
                            while sets != 0 {
                                let d = sets.trailing_zeros() as u8;
                                sets &= sets - 1;
                                dominated |= d & !next_directions == 0;
                            }
                            if !dominated {
                                *seen |= 1 << next_directions;
                            }
                            insert(&mut reach.spaces, t);
                            !dominated
                        } else {
                            insert(&mut reach.spaces, t)
                        };
                        if !new {
                            continue;
                        }
                        // Entered through its only face, a dead end leads
                        // nowhere: its leaf is reached, nothing more.
                        if directional && theirs.dead_end() {
                            insert(&mut reach.nodes, adj.node);
                        } else {
                            queue.push_back((t, adj.node, next_directions));
                        }
                    }
                }
            }
        }
    }

    fn spaces_in<'a>(&'a self, reach: &'a FlatReach) -> impl Iterator<Item = u32> + 'a {
        (0..self.spaces.len() as u32).filter(|&s| has(&reach.spaces, s))
    }

    /// Whether triangles of `key` in any of `spaces` (indices into its
    /// spaces, [`crate::occlusion::NO_SPACE`] for none) may be seen.
    pub fn sees_any(&self, reach: &FlatReach, key: NodeKey, spaces: &[u16]) -> bool {
        let Some(&n) = self.index.get(&key) else { return false };
        has(&reach.nodes, n) && spaces.iter().any(|&s| s == crate::occlusion::NO_SPACE || has(&reach.spaces, self.first[n as usize] + s as u32))
    }

    /// The pieces of a leaf's spaces the walk entered.
    pub fn pieces_reached(&self, reach: &FlatReach, key: NodeKey) -> PieceSet {
        let Some(&n) = self.index.get(&key) else { return 0 };
        self.range(n).filter(|&s| has(&reach.spaces, s)).fold(0, |a, s| a | self.spaces[s as usize].pieces())
    }

    /// As the walk's own answer: the leaves and (leaf, space) entered.
    pub fn to_reached(&self, reach: &FlatReach) -> Reached {
        let mut out = Reached::default();
        for (n, &k) in self.keys.iter().enumerate() {
            if has(&reach.nodes, n as u32) {
                out.nodes.insert(k);
            }
            for s in self.range(n as u32) {
                if has(&reach.spaces, s) {
                    out.spaces.insert((k, (s - self.first[n]) as u16));
                }
            }
        }
        out
    }
}

/// Tiles of `from`'s face `f` onto the facing face of `to`, its neighbour
/// across it (of another level): per tile of `from`, the tiles of `to` it
/// lies on (finer to coarser: one) or holds (coarser to finer).
pub(crate) fn tile_map(from: NodeKey, to: NodeKey, f: usize, t: usize) -> [u64; 36] {
    let (u, v) = face_axes(f);
    let w = (CELLS / t) as i32;
    // `from`'s tile `i` along `axis`, as a range of `to`'s tiles.
    let span = |axis: usize, i: usize| {
        let a = from.min()[axis] + i as i32 * w * from.step();
        let b = a + w * from.step();
        let size = w * to.step();
        let first = (a - to.min()[axis]).div_euclid(size).max(0);
        let last = (b - 1 - to.min()[axis]).div_euclid(size).min(t as i32 - 1);
        first..=last
    };
    let mut map = [0u64; 36];
    for i in 0..t {
        for j in 0..t {
            let mut bits = 0;
            for ti in span(v, i) {
                for tj in span(u, j) {
                    bits |= 1 << (t as i32 * ti + tj);
                }
            }
            map[t * i + j] = bits;
        }
    }
    map
}

/// A face's tiles in a neighbour's tiles.
#[inline]
pub(crate) fn onto(mut face: u64, map: &[u64; 36]) -> u64 {
    let mut out = 0;
    while face != 0 {
        out |= map[face.trailing_zeros() as usize];
        face &= face - 1;
    }
    out
}

#[cfg(test)]
pub(crate) mod tests;
