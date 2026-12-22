//! The cave walk as a graph (`docs/occluder/packed-spaces.md`): which spaces
//! meet across each face, worked out once from exact masks, so a walk reads
//! no masks at all.
//!
//! - **Links.** Two spaces of neighbouring leaves meet when their face masks
//!   overlap ([`crate::occlusion::cave_walk`]'s `masks_meet`). That changes
//!   only when one of the two leaves is rebuilt or the tree changes, so it
//!   is worked out then: per space and face, the spaces it meets, in the
//!   order today's walk would try them (neighbours as [`Tree::leaves_in`]
//!   gives them, then by index). The walk follows them in that order, so it
//!   takes the same first arrivals and reaches exactly what today's walk
//!   reaches.
//! - **What the walk reads** (hot): per space a 16-byte record (where its
//!   links start, and where each face's end), the links (`u32`, a dead end
//!   flagged in the top bit), a bitset of what is entered, and a queue of
//!   `u32` (space · 64 + directions). A leaf is reached when any of its
//!   spaces is entered, so leaves aren't tracked.
//! - **What linking reads** (cold, per leaf): each space's touched faces
//!   only, each face's rows from its first set one to its last, and its
//!   6 × 6 tiles ([`crate::packed::tiles`]) to rule pairs out before reading
//!   rows. Across a change of level the finer face is put on the coarser
//!   one's cells by bit operations (pairs of bits ORed, then gathered).
//! - **Updates** ([`SpaceGraph::update`]): a leaf that is new or rebuilt
//!   gets a new block of records, and it and the leaves round it (and those
//!   round a leaf gone) new blocks of links, appended. The rest stays, and
//!   so does a leaf rebuilt with the same spaces (most rebuilds). Once
//!   dead blocks outweigh live ones, the arrays are written again densely,
//!   leaves along a Z-order curve.
//!
//! The eye's space isn't one of its leaf's (spaces by samples merge the
//! spaces of the eye cell's corners), so its links are worked out exactly
//! on each walk: one leaf's faces.

use std::sync::Arc;

use bevy_math::prelude::*;
use bevy_platform::collections::{HashMap, HashSet};

use atlas_world::lod::{NodeKey, LEVELS};

use crate::{
    occlusion::{beyond, face_axes, opposite, CullData, Dense, Reached, Space, Tree, CELLS, FACES, FULL_ROW, NO_SPACE},
    packed::{morton, onto, tile_map, tiles},
    pieces::PieceSet,
};

/// Tiles a side for ruling out pairs.
pub(crate) const T: usize = 6;

/// A link's top bit: the space it leads to touches one face only.
pub(crate) const DEAD: u32 = 1 << 31;

/// Space ids in all: a queue entry holds one and six direction bits.
const MAX_SPACES: usize = 1 << 26;

/// Dead records and links allowed past the live ones before compacting
/// (small in tests, so they compact).
const COMPACT_SLACK: usize = if cfg!(test) { 64 } else { 4096 };

/// Leaves to relink at once before it is spread over threads.
const PARALLEL_FROM: usize = 64;

/// Per space, where its links are: from `start`, face `f`'s up to
/// `start + end[f]` (from the previous face's end).
#[derive(Clone, Copy, Default)]
#[repr(C, align(16))]
pub(crate) struct Rec {
    pub(crate) start: u32,
    pub(crate) end: [u16; FACES],
}

/// Where two spaces meet on a face, for the sight walk
/// ([`crate::sight`]): the bounding rectangle of their face masks' AND,
/// in world units on the face plane (`face_axes`' u and v, `[lo, hi]`),
/// in the coarser leaf's cells when the levels differ. One per link, in
/// the same order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Portal {
    pub plane: i32,
    pub u: [i32; 2],
    pub v: [i32; 2],
}

impl Portal {
    /// From leaf `k`'s face `f` and the AND's rectangle `[u0, u1, v0, v1]`
    /// (cells, inclusive) in the cells of `frame`.
    fn new(k: NodeKey, f: usize, frame: NodeKey, [u0, u1, v0, v1]: [u8; 4]) -> Portal {
        let axis = f / 2;
        let (u, v) = face_axes(f);
        let (min, step) = (frame.min(), frame.step());
        Portal {
            plane: if f.is_multiple_of(2) { k.min()[axis] } else { k.max()[axis] },
            u: [min[u] + u0 as i32 * step, min[u] + (u0.max(u1) as i32 + 1) * step],
            v: [min[v] + v0 as i32 * step, min[v] + (v0.max(v1) as i32 + 1) * step],
        }
    }

    /// As a world box (flat along face `f`'s axis).
    pub fn to_box(self, f: usize) -> (IVec3, IVec3) {
        let axis = f / 2;
        let (u, v) = face_axes(f);
        let (mut lo, mut hi) = (IVec3::ZERO, IVec3::ZERO);
        (lo[axis], hi[axis]) = (self.plane, self.plane);
        (lo[u], hi[u]) = (self.u[0], self.u[1]);
        (lo[v], hi[v]) = (self.v[0], self.v[1]);
        (lo, hi)
    }
}

/// A mouth inside a leaf (`mouths.rs`): the two spaces it joins, and the box of
/// its cells (first, one past the last).
pub type Mouth = (u16, u16, UVec3, UVec3);

/// A mouth as a walk passes it: the space it leads to, and its world box.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Way {
    pub(crate) to: u32,
    pub(crate) lo: Vec3,
    pub(crate) hi: Vec3,
}

/// A way from one space into another, for tools: a link's portal or a mouth, as
/// a world box (flat for a portal).
#[derive(Clone, Copy, Debug)]
pub struct Passage {
    pub from: (NodeKey, u16),
    pub to: (NodeKey, u16),
    pub lo: Vec3,
    pub hi: Vec3,
}

/// How the AND of linked spaces' face masks lies (`SpaceGraph::portal_census`):
/// in how many separate patches, and how much of its rectangle it fills.
#[derive(Clone, Copy, Debug, Default)]
pub struct PortalCensus {
    pub links: usize,
    /// Links whose AND is more than one patch (squares joined by edges or
    /// corners).
    pub several: usize,
    /// Squares: in the ANDs, in their rectangles, and in the rectangles of
    /// their patches (one each).
    pub and_area: u64,
    pub rect_area: u64,
    pub patch_rect_area: u64,
    /// The same three over the links with several patches only.
    pub several_and_area: u64,
    pub several_rect_area: u64,
    pub several_patch_rect_area: u64,
}

impl PortalCensus {
    pub(crate) fn add(&mut self, and: &[u64; CELLS], r0: usize, r1: usize, rect: [u8; 4]) {
        let area: u64 = and[r0..r1].iter().map(|r| r.count_ones() as u64).sum();
        let rect_area = (rect[1] - rect[0] + 1) as u64 * (rect[3] - rect[2] + 1) as u64;
        // Patches, by growing each from its first square within the AND.
        let mut left = *and;
        let (mut patches, mut patch_rects) = (0, 0u64);
        while let Some(start) = (r0..r1).find(|&r| left[r] != 0) {
            let mut patch = [0u64; CELLS];
            patch[start] = left[start] & left[start].wrapping_neg();
            loop {
                let mut grown = false;
                for r in r0..r1 {
                    let mut near = patch[r];
                    if r > r0 {
                        near |= patch[r - 1];
                    }
                    if r + 1 < r1 {
                        near |= patch[r + 1];
                    }
                    let g = (near | near << 1 | near >> 1) & left[r];
                    if g != patch[r] {
                        patch[r] = g;
                        grown = true;
                    }
                }
                if !grown {
                    break;
                }
            }
            let rows: Vec<usize> = (r0..r1).filter(|&r| patch[r] != 0).collect();
            let bits = rows.iter().fold(0u64, |a, &r| a | patch[r]);
            patch_rects += (rows[rows.len() - 1] - rows[0] + 1) as u64 * (64 - bits.leading_zeros() - bits.trailing_zeros()) as u64;
            for r in r0..r1 {
                left[r] &= !patch[r];
            }
            patches += 1;
        }
        self.links += 1;
        self.and_area += area;
        self.rect_area += rect_area;
        self.patch_rect_area += patch_rects;
        if patches > 1 {
            self.several += 1;
            self.several_and_area += area;
            self.several_rect_area += rect_area;
            self.several_patch_rect_area += patch_rects;
        }
    }
}

/// One face a space touches: its tiles, and its rows `r0..r1` at `at` in
/// its leaf's rows.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ColdFace {
    tiles: u64,
    at: u32,
    r0: u8,
    r1: u8,
}

/// A space's exact data, for linking.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Cold {
    pieces: PieceSet,
    /// The faces it touches (a bit per face; [`MOUTHED`] set too if it has a
    /// mouth), and the first of their [`ColdFace`]s, in face order.
    faces: u8,
    first: u32,
}

/// In [`Cold::faces`]: it has a mouth, so it is no dead end.
const MOUTHED: u8 = 1 << FACES;

/// A leaf's open spaces, exactly and sparsely: per space its pieces and the
/// faces it touches; per face touched, its rows from the first set one to
/// the last, and its 6 × 6 tiles. What the culling keeps of a node's spaces
/// ([`crate::occlusion::Occlusion::spaces`]), and what links are worked out
/// from.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Spaces {
    spaces: Vec<Cold>,
    faces: Vec<ColdFace>,
    rows: Vec<u64>,
    mouths: Vec<Mouth>,
}

impl std::fmt::Debug for Spaces {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Spaces({}, {} B)", self.spaces.len(), self.bytes())
    }
}

static OPEN: std::sync::LazyLock<Arc<Spaces>> = std::sync::LazyLock::new(|| Arc::new(Spaces::pack(&[Space::ALL])));
static NONE: std::sync::LazyLock<Arc<Spaces>> = std::sync::LazyLock::new(|| Arc::new(Spaces::default()));
/// Rows of a face from row `r0`.
#[derive(Clone, Copy)]
pub(crate) struct Rows<'a> {
    pub(crate) r0: usize,
    pub(crate) rows: &'a [u64],
}

impl Rows<'_> {
    #[cfg(test)]
    pub(crate) fn meets(self, other: Rows) -> bool {
        let lo = self.r0.max(other.r0);
        let hi = (self.r0 + self.rows.len()).min(other.r0 + other.rows.len());
        (lo..hi).any(|r| self.rows[r - self.r0] & other.rows[r - other.r0] != 0)
    }

    /// The rectangle of the AND of two faces' rows, `[u0, u1, v0, v1]`
    /// (cells, inclusive), if they meet.
    fn meet_rect(self, other: Rows) -> Option<[u8; 4]> {
        let lo = self.r0.max(other.r0);
        let hi = (self.r0 + self.rows.len()).min(other.r0 + other.rows.len());
        let (mut v0, mut v1, mut bits) = (usize::MAX, 0, 0u64);
        for r in lo..hi {
            let and = self.rows[r - self.r0] & other.rows[r - other.r0];
            if and != 0 {
                v0 = v0.min(r);
                v1 = r;
                bits |= and;
            }
        }
        (bits != 0).then(|| [bits.trailing_zeros() as u8, 63 - bits.leading_zeros() as u8, v0 as u8, v1 as u8])
    }

    /// The AND of two faces' rows into `out` (cleared over the overlap),
    /// and the rows it covers.
    fn and_into(self, other: Rows, out: &mut [u64; CELLS]) -> (usize, usize) {
        let lo = self.r0.max(other.r0);
        let hi = (self.r0 + self.rows.len()).min(other.r0 + other.rows.len()).max(lo);
        for (r, o) in out.iter_mut().enumerate().take(hi).skip(lo) {
            *o = self.rows[r - self.r0] & other.rows[r - other.r0];
        }
        (lo, hi)
    }
}

impl Spaces {
    pub fn pack(spaces: &[Space]) -> Spaces {
        let mut out = Spaces::default();
        for s in spaces {
            let mut cold = Cold { pieces: s.pieces, faces: 0, first: out.faces.len() as u32 };
            for f in 0..FACES {
                let face = &s.faces[f];
                let Some(r0) = face.iter().position(|&r| r != 0) else { continue };
                let r1 = CELLS - face.iter().rev().position(|&r| r != 0).expect("a row");
                cold.faces |= 1 << f;
                out.faces.push(ColdFace { tiles: tiles(face, T), at: out.rows.len() as u32, r0: r0 as u8, r1: r1 as u8 });
                out.rows.extend_from_slice(&face[r0..r1]);
            }
            out.spaces.push(cold);
        }
        out
    }

    /// The same, with the mouths between them.
    pub fn with_mouths(mut self, mouths: &[Mouth]) -> Spaces {
        for m in mouths {
            self.spaces[m.0 as usize].faces |= MOUTHED;
            self.spaces[m.1 as usize].faces |= MOUTHED;
        }
        self.mouths = mouths.to_vec();
        self
    }

    /// One space open across every face: empty space.
    pub fn open() -> Arc<Spaces> {
        OPEN.clone()
    }

    /// No space: solid rock.
    pub fn none() -> Arc<Spaces> {
        NONE.clone()
    }

    pub fn len(&self) -> usize {
        self.spaces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.spaces.is_empty()
    }

    /// Space `s`'s pieces ([`crate::pieces`]).
    pub fn pieces(&self, s: usize) -> PieceSet {
        self.spaces[s].pieces
    }

    pub fn touches(&self, s: usize, f: usize) -> bool {
        self.spaces[s].faces >> f & 1 != 0
    }

    /// Where space `s` touches face `f` (`Face`'s layout): its first row
    /// set and the rows from there to the last set one.
    pub fn rows(&self, s: usize, f: usize) -> Option<(usize, &[u64])> {
        self.face(s as u32, f).map(|(_, r)| (r.r0, r.rows))
    }

    /// Space `s` as a dense [`Space`].
    pub fn space(&self, s: usize) -> Space {
        let mut out = Space { faces: [[0; CELLS]; FACES], pieces: self.pieces(s) };
        for (f, face) in out.faces.iter_mut().enumerate() {
            if let Some((r0, rows)) = self.rows(s, f) {
                face[r0..r0 + rows.len()].copy_from_slice(rows);
            }
        }
        out
    }

    /// Every space, dense (for the reference walk and tools).
    pub fn dense(&self) -> Dense {
        Dense { spaces: (0..self.len()).map(|s| self.space(s)).collect(), mouths: self.mouths.iter().map(|m| (m.0, m.1)).collect() }
    }

    /// One space, open across every face (the sky, or no data).
    pub fn is_open(&self) -> bool {
        self.len() == 1
            && self.spaces[0].pieces == Space::ALL.pieces
            && self.spaces[0].faces == (1 << FACES) - 1
            && self.faces.iter().all(|f| f.r0 == 0 && f.r1 as usize == CELLS)
            && self.rows.iter().all(|&r| r == FULL_ROW)
    }

    fn cold_face(&self, s: u32, f: usize) -> Option<&ColdFace> {
        let c = &self.spaces[s as usize];
        (c.faces >> f & 1 != 0).then(|| &self.faces[(c.first + (c.faces & ((1 << f) - 1)).count_ones()) as usize])
    }

    /// Space `s`'s face `f`, if it touches it: tiles and rows.
    fn face(&self, s: u32, f: usize) -> Option<(u64, Rows<'_>)> {
        self.cold_face(s, f).map(|face| (face.tiles, Rows { r0: face.r0 as usize, rows: &self.rows[face.at as usize..face.at as usize + (face.r1 - face.r0) as usize] }))
    }

    pub fn bytes(&self) -> usize {
        use std::mem::size_of;
        self.spaces.len() * size_of::<Cold>() + self.faces.len() * size_of::<ColdFace>() + self.rows.len() * 8
    }
}

/// A leaf of the graph.
struct Slot {
    key: NodeKey,
    /// Its spaces' ids (records): `first..first + cold.spaces.len()`.
    first: u32,
    /// Its links' block.
    links: std::ops::Range<u32>,
    /// What its spaces came from (the `Arc`'s pointer; 0 without data).
    source: usize,
    /// No surface and open everywhere: the sky walk starts here.
    sky: bool,
    cold: Arc<Spaces>,
    /// Its neighbours (slots) across face `f`: `adj[adj_end[f - 1]..adj_end[f]]`.
    adj: Vec<u32>,
    adj_end: [u16; FACES],
}

impl Slot {
    fn count(&self) -> u32 {
        self.cold.spaces.len() as u32
    }

    fn ids(&self) -> std::ops::Range<u32> {
        self.first..self.first + self.count()
    }

    fn neighbours(&self, f: usize) -> &[u32] {
        let lo = if f == 0 { 0 } else { self.adj_end[f - 1] as usize };
        &self.adj[lo..self.adj_end[f] as usize]
    }
}

/// The open spaces of every leaf and which meet which: the cave walk's
/// data ([`mod@self`]).
#[derive(Default)]
pub struct SpaceGraph {
    pub(crate) recs: Vec<Rec>,
    pub(crate) links: Vec<u32>,
    /// Each link's portal, at the same index.
    pub(crate) portals: Vec<Portal>,
    slots: Vec<Option<Slot>>,
    free: Vec<u32>,
    pub(crate) index: HashMap<NodeKey, u32>,
    /// The mouths' ways, by space: space `s`'s are
    /// `ways[way_first[s]..way_first[s + 1]]`.
    ways: Vec<Way>,
    way_first: Vec<u32>,
    /// Records and links in use (the rest are dead blocks).
    live_recs: usize,
    live_links: usize,
    /// A rule broken on purpose, to show a test catches it.
    #[cfg(test)]
    pub(crate) brk: crate::sight::Break,
}

/// What an update did.
#[derive(Clone, Copy, Debug, Default)]
pub struct UpdateStats {
    /// Leaves new or rebuilt, gone, and relinked (those and the leaves
    /// round them).
    pub packed: usize,
    /// Leaves rebuilt with the spaces they had: nothing to do.
    pub same: usize,
    pub removed: usize,
    pub relinked: usize,
    pub compacted: bool,
}

/// What a walk entered.
#[derive(Clone, Debug)]
pub struct GraphReach {
    pub(crate) first: Option<u32>,
    pub(crate) entered: Vec<u64>,
}

pub(crate) fn has(bits: &[u64], i: u32) -> bool {
    bits[i as usize / 64] >> (i % 64) & 1 != 0
}

#[inline]
pub(crate) fn insert(bits: &mut [u64], i: u32) -> bool {
    let (w, b) = (i as usize / 64, 1u64 << (i % 64));
    let new = bits[w] & b == 0;
    bits[w] |= b;
    new
}

/// Even bits gathered into the low half (bit `2k` to bit `k`).
fn unzip(mut x: u128) -> u128 {
    const M: [u128; 7] = [
        0x5555_5555_5555_5555_5555_5555_5555_5555,
        0x3333_3333_3333_3333_3333_3333_3333_3333,
        0x0f0f_0f0f_0f0f_0f0f_0f0f_0f0f_0f0f_0f0f,
        0x00ff_00ff_00ff_00ff_00ff_00ff_00ff_00ff,
        0x0000_ffff_0000_ffff_0000_ffff_0000_ffff,
        0x0000_0000_ffff_ffff_0000_0000_ffff_ffff,
        0x0000_0000_0000_0000_ffff_ffff_ffff_ffff,
    ];
    x &= M[0];
    for (s, m) in [1, 2, 4, 8, 16, 32].into_iter().zip(&M[1..]) {
        x = (x | x >> s) & m;
    }
    x
}

/// A row of a finer face on a coarser one's cells, `g` levels up, the finer
/// face starting `off` fine cells in: coarse bit `(off + j) >> g` for each
/// fine bit `j`.
fn compact(row: u64, off: u32, g: u32) -> u64 {
    let mut x = (row as u128) << (off & ((1 << g) - 1));
    for _ in 0..g {
        x = unzip(x | x >> 1);
    }
    ((x as u64) << (off >> g)) & FULL_ROW
}

/// Face `f`'s rows of the finer leaf `from`, put on the cells of the
/// coarser `to` beyond it, into `out`: the rows set there.
fn project(face: Rows, from: NodeKey, to: NodeKey, f: usize, out: &mut [u64; CELLS]) -> std::ops::Range<usize> {
    let (u, v) = face_axes(f);
    let g = (to.level - from.level) as u32;
    let off = |a: usize| ((from.min()[a] - to.min()[a]) / from.step()) as u32;
    let (ou, ov) = (off(u), off(v));
    let r0 = ((ov + face.r0 as u32) >> g) as usize;
    let r1 = ((ov + (face.r0 + face.rows.len()) as u32 - 1) >> g) as usize + 1;
    out[r0..r1].fill(0);
    for (i, &row) in face.rows.iter().enumerate() {
        if row != 0 {
            out[((ov + (face.r0 + i) as u32) >> g) as usize] |= compact(row, ou, g);
        }
    }
    r0..r1
}

/// Working memory for linking a leaf.
struct Scratch {
    /// (our space · 6 + face, link, portal), in the order found.
    found: Vec<(u32, u32, Portal)>,
    /// A neighbour's spaces on the face: link, tiles, rows (`at`, r0, r1)
    /// in `pool` (a finer neighbour's, on our cells) or the neighbour's.
    theirs: Vec<(u32, u64, u32, u8, u8)>,
    pool: Vec<u64>,
    rows: [u64; CELLS],
    and: [u64; CELLS],
}

impl Default for Scratch {
    fn default() -> Scratch {
        Scratch { found: Vec::new(), theirs: Vec::new(), pool: Vec::new(), rows: [0; CELLS], and: [0; CELLS] }
    }
}

/// A block of links: its records (starts from 0), links and portals.
type Block = (Vec<Rec>, Vec<u32>, Vec<Portal>);

/// What a leaf's data says it holds: spaces, source (the `Arc`; 0 without
/// data, which is one space open everywhere), sky.
fn source_of(data: &HashMap<NodeKey, CullData>, k: &NodeKey) -> usize {
    data.get(k).map_or(0, |d| Arc::as_ptr(&d.occlusion.spaces) as usize)
}

fn spaces_of(data: &HashMap<NodeKey, CullData>, k: &NodeKey) -> (Arc<Spaces>, usize, bool) {
    match data.get(k) {
        Some(d) => {
            let s = &d.occlusion.spaces;
            (s.clone(), Arc::as_ptr(s) as usize, d.bounds.is_none() && s.is_open())
        }
        None => (Spaces::open(), 0, false),
    }
}

impl SpaceGraph {
    /// From the tree as selected and its leaves' data (leaves without data
    /// are one space open everywhere, as in the walk).
    pub fn new(tree: &Tree, data: &HashMap<NodeKey, CullData>) -> SpaceGraph {
        let mut g = SpaceGraph::default();
        g.update(tree, data);
        g
    }

    /// An empty graph with a rule broken on purpose (tests only).
    #[cfg(test)]
    pub(crate) fn breaking(brk: crate::sight::Break) -> SpaceGraph {
        SpaceGraph { brk, ..SpaceGraph::default() }
    }

    pub(crate) fn slot_first(&self, i: u32) -> u32 {
        self.slot(i).first
    }

    pub(crate) fn slot_count(&self, i: u32) -> u32 {
        self.slot(i).count()
    }

    pub(crate) fn slot_spaces(&self, i: u32) -> &Spaces {
        &self.slot(i).cold
    }

    fn slot(&self, i: u32) -> &Slot {
        self.slots[i as usize].as_ref().expect("a live slot")
    }

    /// Brings the graph to the tree and data given: leaves gone are
    /// dropped, leaves new or rebuilt (their spaces' `Arc` changed) packed,
    /// and those and every leaf round them, or round a leaf gone, linked
    /// again.
    pub fn update(&mut self, tree: &Tree, data: &HashMap<NodeKey, CullData>) -> UpdateStats {
        let mut stats = UpdateStats::default();
        let mut relink: HashSet<u32> = HashSet::default();
        // Leaves gone: their neighbours lose them.
        for i in 0..self.slots.len() as u32 {
            let Some(slot) = &self.slots[i as usize] else { continue };
            if tree.leaves.contains(&slot.key) {
                continue;
            }
            relink.extend(slot.adj.iter().copied());
            let slot = self.slots[i as usize].take().expect("live");
            self.index.remove(&slot.key);
            self.live_recs -= slot.count() as usize;
            self.live_links -= slot.links.len();
            self.free.push(i);
            stats.removed += 1;
        }
        // Leaves new or rebuilt, along the curve: a block of records each.
        let mut keys: Vec<NodeKey> = tree.leaves.iter().filter(|k| self.index.get(*k).is_none_or(|&i| self.slot(i).source != source_of(data, k))).copied().collect();
        keys.sort_unstable_by_key(|&k| morton(k));
        let mut changed = Vec::new();
        for k in keys {
            let (cold, source, sky) = spaces_of(data, &k);
            // Rebuilt, but its spaces are as they were: its links hold.
            if let Some(slot) = self.index.get(&k).and_then(|&i| self.slots[i as usize].as_mut()) {
                if slot.sky == sky && *slot.cold == *cold {
                    slot.source = source;
                    slot.cold = cold;
                    stats.same += 1;
                    continue;
                }
            }
            let i = match self.index.get(&k) {
                Some(&i) => {
                    let slot = self.slots[i as usize].as_mut().expect("live");
                    self.live_recs -= slot.cold.spaces.len();
                    i
                }
                None => {
                    let i = self.free.pop().unwrap_or_else(|| {
                        self.slots.push(None);
                        self.slots.len() as u32 - 1
                    });
                    self.index.insert(k, i);
                    i
                }
            };
            let first = self.recs.len() as u32;
            self.recs.resize(self.recs.len() + cold.spaces.len(), Rec::default());
            self.live_recs += cold.spaces.len();
            let old_links = self.slots[i as usize].as_ref().map_or(0..0, |s| s.links.clone());
            self.live_links -= old_links.len();
            self.slots[i as usize] = Some(Slot { key: k, first, links: 0..0, source, sky, cold, adj: Vec::new(), adj_end: [0; FACES] });
            changed.push(i);
            stats.packed += 1;
        }
        assert!(self.recs.len() < MAX_SPACES, "too many space ids for the queue's packing");
        // Neighbours: of the leaves changed, and of every leaf round them.
        let mut near = Vec::new();
        for &i in &changed {
            relink.insert(i);
            self.set_neighbours(i, tree, &mut near);
            relink.extend(self.slot(i).adj.iter().copied());
        }
        let mut relink: Vec<u32> = relink.into_iter().filter(|&i| self.slots.get(i as usize).is_some_and(|s| s.is_some())).collect();
        relink.sort_unstable();
        for &i in &relink {
            if !changed.contains(&i) {
                self.set_neighbours(i, tree, &mut near);
            }
        }
        // Links, on threads when there are many.
        let blocks: Vec<Block> = if relink.len() < PARALLEL_FROM {
            let mut scratch = Scratch::default();
            relink.iter().map(|&i| self.leaf_links(i, &mut scratch, None)).collect()
        } else {
            let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
            let per = relink.len().div_ceil(threads);
            let this = &*self;
            std::thread::scope(|scope| {
                let jobs: Vec<_> = relink
                    .chunks(per)
                    .map(|chunk| {
                        scope.spawn(move || {
                            let mut scratch = Scratch::default();
                            chunk.iter().map(|&i| this.leaf_links(i, &mut scratch, None)).collect::<Vec<_>>()
                        })
                    })
                    .collect();
                jobs.into_iter().flat_map(|j| j.join().expect("linking")).collect()
            })
        };
        for (&i, (recs, links, portals)) in relink.iter().zip(blocks) {
            let start = self.links.len() as u32;
            let slot = self.slots[i as usize].as_mut().expect("live");
            self.live_links -= slot.links.len();
            self.live_links += links.len();
            slot.links = start..start + links.len() as u32;
            for (j, mut r) in recs.into_iter().enumerate() {
                r.start += start;
                self.recs[slot.first as usize + j] = r;
            }
            self.links.extend(links);
            self.portals.extend(portals);
        }
        stats.relinked = relink.len();
        if self.recs.len() > 2 * self.live_recs + COMPACT_SLACK || self.links.len() > 2 * self.live_links + 4 * COMPACT_SLACK {
            self.compact();
            stats.compacted = true;
        }
        if stats.packed + stats.removed > 0 || stats.compacted {
            self.set_ways();
        }
        stats
    }

    /// Every leaf's mouths, by space, both ways.
    fn set_ways(&mut self) {
        let mut all: Vec<(u32, Way)> = Vec::new();
        for slot in self.slots.iter().flatten() {
            let (min, step) = (slot.key.min(), slot.key.step());
            let world = |c: UVec3| (min + c.as_ivec3() * step).as_vec3();
            for &(a, b, lo, hi) in &slot.cold.mouths {
                let (a, b, lo, hi) = (slot.first + a as u32, slot.first + b as u32, world(lo), world(hi));
                all.push((a, Way { to: b, lo, hi }));
                all.push((b, Way { to: a, lo, hi }));
            }
        }
        all.sort_by_key(|w| w.0);
        self.way_first.clear();
        self.way_first.resize(self.recs.len() + 1, 0);
        for (s, _) in &all {
            self.way_first[*s as usize + 1] += 1;
        }
        for i in 1..self.way_first.len() {
            self.way_first[i] += self.way_first[i - 1];
        }
        self.ways = all.into_iter().map(|w| w.1).collect();
    }

    /// Space `s`'s mouths.
    #[inline]
    pub(crate) fn ways(&self, s: u32) -> &[Way] {
        match self.way_first.get(s as usize..s as usize + 2) {
            Some(r) => &self.ways[r[0] as usize..r[1] as usize],
            None => &[],
        }
    }

    /// The spaces of the eye's leaf `i` that `start` is made of: one, or
    /// several where the eye's cell has corners of several. `None` if they don't
    /// make it up: the leaf's data is older than the samples `start` came from
    /// (a dig whose remesh hasn't landed). All of it counts as entered then, and
    /// what a mouth may lead the eye to is walked from.
    pub(crate) fn eye_spaces(&self, i: u32, start: &Space) -> Option<Vec<u32>> {
        let slot = self.slot(i);
        if let Some(s) = (0..slot.count()).find(|&s| self.is(i, s, start)) {
            return Some(vec![slot.first + s]);
        }
        spaces_making(&(0..slot.cold.len()).map(|s| slot.cold.space(s)).collect::<Vec<_>>(), start).map(|v| v.into_iter().map(|s| slot.first + s as u32).collect())
    }

    fn set_neighbours(&mut self, i: u32, tree: &Tree, near: &mut Vec<NodeKey>) {
        let key = self.slot(i).key;
        let (mut adj, mut adj_end) = (Vec::new(), [0u16; FACES]);
        for (f, end) in adj_end.iter_mut().enumerate() {
            let (lo, hi) = beyond(key, f);
            near.clear();
            tree.leaves_in(lo, hi, near);
            adj.extend(near.iter().filter_map(|m| self.index.get(m).copied()));
            *end = adj.len() as u16;
        }
        let slot = self.slots[i as usize].as_mut().expect("live");
        slot.adj = adj;
        slot.adj_end = adj_end;
    }

    /// Records and links written again densely, leaves along the curve.
    fn compact(&mut self) {
        let mut order: Vec<u32> = (0..self.slots.len() as u32).filter(|&i| self.slots[i as usize].is_some()).collect();
        order.sort_unstable_by_key(|&i| morton(self.slot(i).key));
        // Old id to new, and each leaf's new first id.
        let mut id = vec![u32::MAX; self.recs.len()];
        let mut firsts = vec![0u32; self.slots.len()];
        let mut next = 0u32;
        for &i in &order {
            firsts[i as usize] = next;
            for (j, old) in self.slot(i).ids().enumerate() {
                id[old as usize] = next + j as u32;
            }
            next += self.slot(i).count();
        }
        let (mut recs, mut links) = (Vec::with_capacity(self.live_recs), Vec::with_capacity(self.live_links));
        let mut portals = Vec::with_capacity(self.live_links);
        for &i in &order {
            let slot = self.slots[i as usize].as_mut().expect("live");
            // The leaf's records point into its block of links, which moves.
            let shift = (links.len() as u32).wrapping_sub(slot.links.start);
            recs.extend(self.recs[slot.first as usize..(slot.first + slot.cold.spaces.len() as u32) as usize].iter().map(|r| Rec { start: r.start.wrapping_add(shift), ..*r }));
            let start = links.len() as u32;
            links.extend(self.links[slot.links.start as usize..slot.links.end as usize].iter().map(|&t| id[(t & !DEAD) as usize] | t & DEAD));
            portals.extend_from_slice(&self.portals[slot.links.start as usize..slot.links.end as usize]);
            slot.first = firsts[i as usize];
            slot.links = start..links.len() as u32;
        }
        self.recs = recs;
        self.links = links;
        self.portals = portals;
        self.live_recs = self.recs.len();
        self.live_links = self.links.len();
    }

    /// The spaces of the leaves round leaf `i` across face `f` that a face
    /// (`ours`: tiles and rows) meets, as links, in the walk's order, with
    /// their portals.
    pub(crate) fn meeting(&self, i: u32, f: usize, ours: (u64, Rows), scratch: &mut [u64; CELLS], out: &mut Vec<u32>, portals: &mut Vec<Portal>) {
        let (k, back) = (self.slot(i).key, opposite(f));
        for &m in self.slot(i).neighbours(f) {
            let them = self.slot(m);
            let mk = them.key;
            let map = (mk.level != k.level).then(|| tile_map(k, mk, f, T));
            let our_tiles = map.as_ref().map_or(ours.0, |map| onto(ours.0, map));
            let projected = (mk.level > k.level).then(|| {
                let r = project(ours.1, k, mk, f, scratch);
                (r.start, r.end)
            });
            for t in 0..them.count() {
                let Some((their_tiles, theirs)) = them.cold.face(t, back) else { continue };
                if our_tiles & their_tiles == 0 {
                    continue;
                }
                let (meet, frame) = if let Some((r0, r1)) = projected {
                    (Rows { r0, rows: &scratch[r0..r1] }.meet_rect(theirs), mk)
                } else if mk.level < k.level {
                    let mut theirs_on_ours = [0u64; CELLS];
                    let r = project(theirs, mk, k, back, &mut theirs_on_ours);
                    (ours.1.meet_rect(Rows { r0: r.start, rows: &theirs_on_ours[r] }), k)
                } else {
                    (ours.1.meet_rect(theirs), k)
                };
                if let Some(rect) = meet {
                    out.push((them.first + t) | if them.cold.spaces[t as usize].faces.count_ones() == 1 { DEAD } else { 0 });
                    portals.push(Portal::new(k, f, frame, rect));
                }
            }
        }
    }

    /// Leaf `i`'s links, its records' starts from 0.
    ///
    /// Per face and neighbour, the neighbour's spaces on that face are
    /// gathered once (a finer neighbour's put on our cells), then each of
    /// our spaces on it is tested against them: tiles first, then rows.
    /// Links come out by (space, face) in the walk's order (a stable sort
    /// keeps neighbour, then index).
    fn leaf_links(&self, i: u32, s: &mut Scratch, mut census: Option<&mut PortalCensus>) -> Block {
        let us = self.slot(i);
        let k = us.key;
        s.found.clear();
        for f in 0..FACES {
            let back = opposite(f);
            if !us.cold.spaces.iter().any(|c| c.faces >> f & 1 != 0) {
                continue;
            }
            for &m in us.neighbours(f) {
                let them = self.slot(m);
                let mk = them.key;
                let (finer, coarser) = (mk.level < k.level, mk.level > k.level);
                s.theirs.clear();
                s.pool.clear();
                let back_map = finer.then(|| tile_map(mk, k, back, T));
                for t in 0..them.count() {
                    let Some(face) = them.cold.cold_face(t, back) else { continue };
                    let link = (them.first + t) | if them.cold.spaces[t as usize].faces.count_ones() == 1 { DEAD } else { 0 };
                    if let Some(map) = &back_map {
                        let (tiles, rows) = them.cold.face(t, back).expect("touches it");
                        let r = project(rows, mk, k, back, &mut s.rows);
                        s.theirs.push((link, onto(tiles, map), s.pool.len() as u32, r.start as u8, r.end as u8));
                        s.pool.extend_from_slice(&s.rows[r]);
                    } else {
                        s.theirs.push((link, face.tiles, face.at, face.r0, face.r1));
                    }
                }
                if s.theirs.is_empty() {
                    continue;
                }
                let our_map = coarser.then(|| tile_map(k, mk, f, T));
                let source = if finer { &s.pool[..] } else { &them.cold.rows[..] };
                for a in 0..us.count() {
                    let Some((mut tiles, mut rows)) = us.cold.face(a, f) else { continue };
                    let mut projected = [0u64; CELLS];
                    if let Some(map) = &our_map {
                        tiles = onto(tiles, map);
                        let r = project(rows, k, mk, f, &mut projected);
                        rows = Rows { r0: r.start, rows: &projected[r] };
                    }
                    for &(link, their_tiles, at, r0, r1) in &s.theirs {
                        if tiles & their_tiles == 0 {
                            continue;
                        }
                        let theirs = Rows { r0: r0 as usize, rows: &source[at as usize..at as usize + (r1 - r0) as usize] };
                        #[cfg(test)]
                        let rect = if self.brk == crate::sight::Break::OneSide { rows.meets(theirs).then(|| Rows { r0: rows.r0, rows: rows.rows }.meet_rect(rows)).flatten() } else { rows.meet_rect(theirs) };
                        #[cfg(not(test))]
                        let rect = rows.meet_rect(theirs);
                        if let Some(rect) = rect {
                            s.found.push((a * FACES as u32 + f as u32, link, Portal::new(k, f, if coarser { mk } else { k }, rect)));
                            if let Some(c) = census.as_deref_mut() {
                                let (lo, hi) = rows.and_into(theirs, &mut s.and);
                                c.add(&s.and, lo, hi, rect);
                            }
                        }
                    }
                }
            }
        }
        s.found.sort_by_key(|e| e.0);
        let (mut recs, mut links) = (Vec::with_capacity(us.count() as usize), Vec::with_capacity(s.found.len()));
        let mut portals = Vec::with_capacity(s.found.len());
        let mut next = s.found.iter().peekable();
        for a in 0..us.count() {
            let start = links.len();
            let mut rec = Rec { start: start as u32, end: [0; FACES] };
            for f in 0..FACES as u32 {
                while let Some(&(_, link, portal)) = next.next_if(|e| e.0 == a * FACES as u32 + f) {
                    links.push(link);
                    portals.push(portal);
                }
                rec.end[f as usize] = u16::try_from(links.len() - start).expect("links of a space fit 16 bits");
            }
            recs.push(rec);
        }
        (recs, links, portals)
    }

    /// How the links' ANDs lie: patches and areas ([`PortalCensus`]),
    /// worked out again from the leaves' masks.
    pub fn portal_census(&self) -> PortalCensus {
        let mut census = PortalCensus::default();
        let mut scratch = Scratch::default();
        for i in 0..self.slots.len() as u32 {
            if self.slots[i as usize].is_some() {
                self.leaf_links(i, &mut scratch, Some(&mut census));
            }
        }
        census
    }

    /// Every way between two spaces, each way round, but between two leaves of
    /// open air.
    pub fn passages(&self) -> Vec<Passage> {
        let mut leaf = vec![u32::MAX; self.recs.len()];
        for (i, slot) in self.slots.iter().enumerate().filter_map(|(i, s)| Some((i, s.as_ref()?))) {
            leaf[slot.first as usize..(slot.first + slot.count()) as usize].fill(i as u32);
        }
        let space = |id: u32| {
            let slot = self.slot(leaf[id as usize]);
            (slot.key, (id - slot.first) as u16)
        };
        let mut out = Vec::new();
        for slot in self.slots.iter().flatten() {
            for s in slot.ids() {
                let from = (slot.key, (s - slot.first) as u16);
                out.extend(self.ways(s).iter().map(|w| Passage { from, to: space(w.to), lo: w.lo, hi: w.hi }));
                let rec = self.recs[s as usize];
                let mut lo = rec.start as usize;
                for f in 0..FACES {
                    let hi = rec.start as usize + rec.end[f] as usize;
                    for j in lo..hi {
                        let t = self.links[j] & !DEAD;
                        if slot.cold.is_open() && self.slot(leaf[t as usize]).cold.is_open() {
                            continue;
                        }
                        let (a, b) = self.portals[j].to_box(f);
                        out.push(Passage { from, to: space(t), lo: a.as_vec3(), hi: b.as_vec3() });
                    }
                    lo = hi;
                }
            }
        }
        out
    }

    /// Bytes of the links' portals.
    pub fn portal_bytes(&self) -> usize {
        self.portals.len() * std::mem::size_of::<Portal>()
    }

    /// Bytes the walk reads (records and links, dead blocks included), and
    /// those kept for linking (the leaves' exact spaces and neighbours).
    pub fn bytes(&self) -> (usize, usize) {
        let cold = self.slots.iter().flatten().map(|s| s.cold.bytes() + s.adj.len() * 4 + std::mem::size_of::<Slot>()).sum();
        (self.recs.len() * std::mem::size_of::<Rec>() + self.links.len() * 4, cold)
    }

    pub fn space_count(&self) -> usize {
        self.live_recs
    }

    pub fn link_count(&self) -> usize {
        self.live_links
    }

    pub(crate) fn leaf_at(&self, p: IVec3) -> Option<u32> {
        (0..LEVELS).find_map(|l| self.index.get(&NodeKey::holding(p, l)).copied())
    }

    /// Whether space `s` of leaf `i` is `space` exactly (faces and pieces).
    pub(crate) fn is(&self, i: u32, s: u32, space: &Space) -> bool {
        let cold = &self.slot(i).cold;
        cold.spaces[s as usize].pieces == space.pieces
            && (0..FACES).all(|f| match cold.face(s, f) {
                None => space.faces[f].iter().all(|&r| r == 0),
                Some((_, rows)) => space.faces[f].iter().enumerate().all(|(r, &row)| row == if (rows.r0..rows.r0 + rows.rows.len()).contains(&r) { rows.rows[r - rows.r0] } else { 0 }),
            })
    }

    /// [`crate::occlusion::cave_walk`], on the graph: the same leaves and
    /// spaces.
    pub fn cave_walk(&self, eye: Vec3, start: Option<Space>) -> Option<GraphReach> {
        let first = self.leaf_at(eye.floor().as_ivec3())?;
        let mut entered = vec![0u64; self.recs.len().div_ceil(64)];
        let start = start.unwrap_or(Space::ALL);
        let mut queue: Vec<u32> = Vec::with_capacity(self.live_recs);
        match self.eye_spaces(first, &start) {
            Some(mine) => {
                for &s in &mine {
                    insert(&mut entered, s);
                }
                for w in mine.iter().flat_map(|&s| self.ways(s)) {
                    visit(&mut entered, &mut queue, w.to, 0, true);
                }
            }
            None => {
                for s in self.slot(first).ids() {
                    insert(&mut entered, s);
                    if start != Space::NONE && !self.ways(s).is_empty() {
                        queue.push(s << 6);
                    }
                }
            }
        }
        // The eye's space's links, exactly, then the walk from them.
        let mut scratch = [0u64; CELLS];
        let (mut links, mut portals) = (Vec::new(), Vec::new());
        for f in 0..FACES {
            let face = &start.faces[f];
            if face.iter().all(|&r| r == 0) {
                continue;
            }
            links.clear();
            self.meeting(first, f, (tiles(face, T), Rows { r0: 0, rows: face }), &mut scratch, &mut links, &mut portals);
            for &t in &links {
                visit(&mut entered, &mut queue, t, 1 << f, true);
            }
        }
        self.walk(&mut entered, &mut queue, true);
        Some(GraphReach { first: Some(first), entered })
    }

    /// [`crate::occlusion::sky_spaces`], on the graph.
    pub fn sky_walk(&self) -> GraphReach {
        let mut entered = vec![0u64; self.recs.len().div_ceil(64)];
        let mut queue = Vec::with_capacity(self.live_recs);
        for slot in self.slots.iter().flatten().filter(|s| s.sky) {
            insert(&mut entered, slot.first);
            queue.push(slot.first << 6);
        }
        self.walk(&mut entered, &mut queue, false);
        GraphReach { first: None, entered }
    }

    fn walk(&self, entered: &mut [u64], queue: &mut Vec<u32>, directional: bool) {
        let mut head = 0;
        while let Some(&item) = queue.get(head) {
            head += 1;
            let (s, directions) = (item >> 6, item & 63);
            for w in self.ways(s) {
                visit(entered, queue, w.to, directions, directional);
            }
            let rec = self.recs[s as usize];
            let mut lo = rec.start as usize;
            for f in 0..FACES {
                let hi = rec.start as usize + rec.end[f] as usize;
                if directions & 1 << opposite(f) == 0 {
                    let next = if directional { directions | 1 << f } else { 0 };
                    for &t in &self.links[lo..hi] {
                        visit(entered, queue, t, next, directional);
                    }
                }
                lo = hi;
            }
        }
    }

    pub(crate) fn reached(&self, reach: &GraphReach, i: u32) -> bool {
        reach.first == Some(i) || self.slot(i).ids().any(|s| has(&reach.entered, s))
    }

    /// Whether triangles of `key` in any of `spaces` (its space indices,
    /// [`NO_SPACE`] for none) may be seen.
    pub fn sees_any(&self, reach: &GraphReach, key: NodeKey, spaces: &[u16]) -> bool {
        let Some(&i) = self.index.get(&key) else { return false };
        spaces.iter().any(|&s| if s == NO_SPACE { self.reached(reach, i) } else { has(&reach.entered, self.slot(i).first + s as u32) })
    }

    /// Whether the walk reached leaf `key`.
    pub fn leaf_reached(&self, reach: &GraphReach, key: NodeKey) -> bool {
        self.index.get(&key).is_some_and(|&i| self.reached(reach, i))
    }

    /// Whether the walk entered space `s` of leaf `key`.
    pub fn space_entered(&self, reach: &GraphReach, key: NodeKey, s: u16) -> bool {
        self.index.get(&key).is_some_and(|&i| s < self.slot(i).count() as u16 && has(&reach.entered, self.slot(i).first + s as u32))
    }

    /// The pieces of a leaf's spaces the walk entered.
    pub fn pieces_reached(&self, reach: &GraphReach, key: NodeKey) -> PieceSet {
        let Some(&i) = self.index.get(&key) else { return 0 };
        let slot = self.slot(i);
        (0..slot.count()).filter(|&s| has(&reach.entered, slot.first + s)).fold(0, |a, s| a | slot.cold.spaces[s as usize].pieces)
    }

    /// As today's walk answers: leaves and (leaf, space) entered.
    pub fn to_reached(&self, reach: &GraphReach) -> Reached {
        let mut out = Reached::default();
        for (&k, &i) in &self.index {
            if self.reached(reach, i) {
                out.nodes.insert(k);
            }
            let slot = self.slot(i);
            for s in 0..slot.count() {
                if has(&reach.entered, slot.first + s) {
                    out.spaces.insert((k, s as u16));
                }
            }
        }
        out
    }
}

/// The spaces of `spaces` that `start` is made of, if some make it up: those
/// that lie wholly in it, when together they are it.
pub(crate) fn spaces_making(spaces: &[Space], start: &Space) -> Option<Vec<usize>> {
    let within = |s: &Space| s.pieces & !start.pieces == 0 && (0..FACES).all(|f| s.faces[f].iter().zip(&start.faces[f]).all(|(a, b)| a & !b == 0));
    let mine: Vec<usize> = (0..spaces.len()).filter(|&i| within(&spaces[i])).collect();
    let mut all = Space::NONE;
    for &i in &mine {
        all.pieces |= spaces[i].pieces;
        for f in 0..FACES {
            for (a, b) in all.faces[f].iter_mut().zip(&spaces[i].faces[f]) {
                *a |= b;
            }
        }
    }
    // None at all: an eye in a sealed pocket, whose leaf counts as seen and
    // which sees nothing past it.
    (!mine.is_empty() && all == *start).then_some(mine)
}

/// Enters the space of link `t`, coming with `directions`: queued, unless
/// entered before, or (walking away from the eye) a dead end.
#[inline]
fn visit(entered: &mut [u64], queue: &mut Vec<u32>, t: u32, directions: u32, directional: bool) {
    let s = t & !DEAD;
    if insert(entered, s) && !(directional && t & DEAD != 0) {
        queue.push(s << 6 | directions);
    }
}

#[cfg(test)]
mod tests;
