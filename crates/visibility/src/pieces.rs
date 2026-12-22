//! Pieces: parts of a node, for leaving some out of its mesh
//! (`docs/visibility.md`).
//!
//! The game no longer does: since 2026-12-22 every node built has its whole
//! mesh, once, whatever has been seen of it. It uses only
//! [`stand_in_faces`], which says which buried nodes to build at all. The
//! rest is kept for the bench and the tests.
//!
//! A piece is a 20-cell cube of a node, three a side, 27 a node: a bit of
//! a [`PieceSet`]. Twenty rather than sixteen, so pieces line up across
//! nodes and levels: a node's pieces sit on a world grid per level (piece
//! `3 · index + local`), and a piece one level coarser is exactly 2×2×2
//! pieces of the level below. So what has been seen is kept in world
//! space exactly ([`SeenPieces`]), and stays seen when the LOD changes.
//!
//! A piece is meshed if it is at the surface ([`surface_pieces`]), in the
//! padding round the eye or an edit, or has been seen. The mesh is still
//! one per node: the mesher is given the cells of the wanted pieces
//! ([`mesh_options`]) and leaves the rest out.

use bevy_math::prelude::*;
use bevy_platform::collections::{HashMap, HashSet};

use atlas_mesh::{Masks, MeshOptions};
use atlas_voxel::APRON;
use atlas_world::lod::{NodeKey, LEVELS};

use crate::{
    graph::{GraphReach, SpaceGraph},
    occlusion::{column_highs, face_axes, opposite, owned, CullData, Tree, CELLS, FACES},
};

/// Cells a piece side.
pub const PIECE: usize = 20;

/// Pieces a node side.
pub const PIECES: usize = CELLS / PIECE;

/// A set of a node's pieces, bit `x + 3 (y + 3 z)`.
pub type PieceSet = u32;

/// Every piece of a node.
pub const ALL_PIECES: PieceSet = (1 << (PIECES * PIECES * PIECES)) - 1;

/// One piece's cells along a row, from its first.
const PIECE_ROW: u64 = (1 << PIECE) - 1;

/// The bit of piece `p`.
pub const fn piece_bit(p: UVec3) -> PieceSet {
    bit(p.x as usize, p.y as usize, p.z as usize)
}

const fn bit(x: usize, y: usize, z: usize) -> PieceSet {
    1 << (x + PIECES * (y + PIECES * z))
}

/// The pieces in a set.
pub fn pieces_in(set: PieceSet) -> impl Iterator<Item = UVec3> {
    (0..PIECES * PIECES * PIECES).filter(move |i| set >> i & 1 == 1).map(|i| UVec3::new((i % PIECES) as u32, (i / PIECES % PIECES) as u32, (i / (PIECES * PIECES)) as u32))
}

/// The world box of piece `p` of `key` (its cells, in world units).
pub fn piece_box(key: NodeKey, p: UVec3) -> (Vec3, Vec3) {
    let step = key.step() as f32;
    let lo = key.min().as_vec3() + (p * PIECE as u32).as_vec3() * step;
    (lo, lo + PIECE as f32 * step)
}

/// The piece of `key` holding world point `p`, if it is in the node.
pub fn piece_at(key: NodeKey, p: Vec3) -> Option<UVec3> {
    let c = ((p - key.min().as_vec3()) / key.step() as f32).floor().as_ivec3();
    (c.cmpge(IVec3::ZERO).all() && c.cmplt(IVec3::splat(CELLS as i32)).all()).then(|| (c / PIECE as i32).as_uvec3())
}

/// The pieces of `key` whose boxes meet the world box `lo..hi`.
pub fn pieces_meeting(key: NodeKey, lo: Vec3, hi: Vec3) -> PieceSet {
    pieces_in(ALL_PIECES)
        .filter(|&p| {
            let (a, b) = piece_box(key, p);
            a.cmplt(hi).all() && b.cmpgt(lo).all()
        })
        .fold(0, |set, p| set | piece_bit(p))
}

/// The owned cells of owned row (y, z) that lie in pieces of `set`, as
/// bits from owned cell 0.
pub(crate) fn row_cells(set: PieceSet, y: usize, z: usize) -> u64 {
    (0..PIECES).filter(|&px| set & bit(px, y / PIECE, z / PIECE) != 0).fold(0, |bits, px| bits | PIECE_ROW << (px * PIECE))
}

/// The pieces some of owned row (y, z)'s cells `cells` (bits from owned
/// cell 0) lie in: [`row_cells`] the other way.
pub(crate) fn row_pieces(cells: u64, y: usize, z: usize) -> PieceSet {
    (0..PIECES).filter(|&px| cells >> (px * PIECE) & PIECE_ROW != 0).fold(0, |set, px| set | bit(px, y / PIECE, z / PIECE))
}

/// The pieces holding a cut cell: what meshing them all would draw.
pub fn cut_pieces(masks: &Masks) -> PieceSet {
    let mut set = 0;
    for z in 0..CELLS {
        for y in 0..CELLS {
            set |= row_pieces(owned(masks.cut(APRON + y, APRON + z)), y, z);
        }
    }
    set
}

/// How far below the ground a piece still counts as at the surface, in
/// cells: the ground's own cells lie within one of it.
const SURFACE_MARGIN: usize = 2;

/// The pieces at the surface: those reaching within [`SURFACE_MARGIN`] of
/// the lowest ground over their footprint, or above it. The ground of a
/// column is its highest solid sample in the buffer (edits and cave mouths
/// included); a column solid to the buffer's top has its ground above the
/// node, and one with no solid sample below it. So a piece is buried only
/// when every column over it has its ground well above it: then only a cave
/// can show it.
pub fn surface_pieces(masks: &Masks) -> PieceSet {
    let n = CELLS + 1;
    let high = column_highs(masks);
    let high = &high;
    let mut set = 0;
    for pz in 0..PIECES {
        for px in 0..PIECES {
            // The lowest ground over the piece's cells' corner columns; one
            // solid to the top (`n`) is above the node.
            let lowest = (pz * PIECE..=(pz + 1) * PIECE).flat_map(|k| (px * PIECE..=(px + 1) * PIECE).map(move |i| high[i + n * k])).min().unwrap_or(n);
            if lowest >= n {
                continue;
            }
            for py in 0..PIECES {
                // Its highest cell is `top`: buried if that lies more than the
                // margin under the lowest ground.
                let top = (py + 1) * PIECE - 1;
                if top + 1 + SURFACE_MARGIN >= lowest {
                    set |= bit(px, py, pz);
                }
            }
        }
    }
    set
}

/// The mesher's options for a chunk buffer of `size` meshing the pieces
/// of `set` ([`MeshOptions::wanted`]).
pub fn mesh_options(size: usize, set: PieceSet) -> MeshOptions {
    MeshOptions { wanted: (set != ALL_PIECES).then(|| wanted_rows(size, set)), ..MeshOptions::chunk(size) }
}

/// The wanted cells: per sample row (`y + size · z`), the cells of `set`,
/// a bit per x base.
fn wanted_rows(size: usize, set: PieceSet) -> Vec<u64> {
    let mut rows = vec![0u64; size * size];
    for z in 0..CELLS {
        for y in 0..CELLS {
            rows[(APRON + y) + size * (APRON + z)] = row_cells(set, y, z) << APRON;
        }
    }
    rows
}

/// The pieces seen, per built leaf: those with surface left out of its mesh
/// that a space the cave walk reached covers (`reached`: `None` when the
/// walk reaches everywhere). The culling would draw them, so they are built
/// ([`SeenPieces`]).
pub fn unseen(leaves: impl IntoIterator<Item = NodeKey>, data: &HashMap<NodeKey, CullData>, graph: &SpaceGraph, reached: Option<&GraphReach>) -> Vec<(NodeKey, PieceSet)> {
    let mut out = Vec::new();
    for key in leaves {
        let Some(d) = data.get(&key).filter(|d| d.unmeshed != 0) else { continue };
        if reached.is_some_and(|r| !graph.leaf_reached(r, key)) {
            continue;
        }
        let spaces = &d.occlusion.spaces;
        let reachable = match reached {
            Some(r) => graph.pieces_reached(r, key),
            None => (0..spaces.len()).fold(0, |a, s| a | spaces.pieces(s)),
        };
        if d.unmeshed & reachable != 0 {
            out.push((key, d.unmeshed & reachable));
        }
    }
    out
}

/// Where a space the walk reached meets a stand-in (`docs/visibility.md`):
/// per stand-in, boxes on its faces (thin, across the face plane) over the
/// cells where a reached space of the leaf beyond touches that face. A
/// stand-in with any is seen into, and built with the pieces those boxes
/// meet ([`pieces_meeting`]); one with none stays unbuilt. Only boxes that
/// `fits` (leaf beyond, its space, the box) keeps count: the sight walk's
/// lines from the eye ([`crate::sight::SightReach::sees_box`]).
pub fn stand_in_faces(tree: &Tree, data: &HashMap<NodeKey, CullData>, graph: &SpaceGraph, reached: Option<&GraphReach>, stand_ins: impl IntoIterator<Item = NodeKey>, fits: impl Fn(NodeKey, u16, Vec3, Vec3) -> bool) -> Vec<(NodeKey, Vec<(Vec3, Vec3)>)> {
    let mut out = Vec::new();
    for s in stand_ins {
        let mut boxes = Vec::new();
        for f in 0..FACES {
            let axis = f / 2;
            let (u, v) = face_axes(f);
            // The leaf beyond: the one holding the cell just past the
            // face's middle.
            let plane = if f % 2 == 0 { s.min()[axis] } else { s.max()[axis] };
            let mut p = (s.min() + s.max()) / 2;
            p[axis] = plane - (f % 2 == 0) as i32;
            let Some(n) = tree.leaf_at(p) else { continue };
            let Some(d) = data.get(&n) else { continue };
            if reached.is_some_and(|r| !graph.leaf_reached(r, n)) {
                continue;
            }
            let (nmin, step) = (n.min(), n.step());
            for j in 0..d.occlusion.spaces.len() {
                if reached.is_some_and(|r| !graph.space_entered(r, n, j as u16)) {
                    continue;
                }
                // The rectangle of cells where it touches the facing face.
                let Some((r0, rows)) = d.occlusion.spaces.rows(j, opposite(f)) else { continue };
                let r1 = r0 + rows.len() - 1;
                let bits = rows.iter().fold(0u64, |a, &r| a | r);
                let (c0, c1) = (bits.trailing_zeros() as i32, 63 - bits.leading_zeros() as i32);
                // In the world, on the face.
                let (mut lo, mut hi) = (Vec3::ZERO, Vec3::ZERO);
                lo[u] = (nmin[u] + c0 * step).max(s.min()[u]) as f32;
                hi[u] = (nmin[u] + (c1 + 1) * step).min(s.max()[u]) as f32;
                lo[v] = (nmin[v] + r0 as i32 * step).max(s.min()[v]) as f32;
                hi[v] = (nmin[v] + (r1 as i32 + 1) * step).min(s.max()[v]) as f32;
                if lo[u] >= hi[u] || lo[v] >= hi[v] {
                    continue;
                }
                lo[axis] = plane as f32 - 0.25;
                hi[axis] = plane as f32 + 0.25;
                if fits(n, j as u16, lo, hi) {
                    boxes.push((lo, hi));
                }
            }
        }
        if !boxes.is_empty() {
            out.push((s, boxes));
        }
    }
    out
}

/// The pieces seen, in world space, for the session: per level, a piece is
/// at `3 · node index + local piece`, so a piece of level L + 1 at `q`
/// covers the level-L pieces `2q .. 2q + 1`. A piece counts as seen if it,
/// a piece over it at a coarser level, or one inside it at a finer level
/// was seen.
pub struct SeenPieces {
    /// Per level, the pieces seen.
    seen: Vec<HashSet<IVec3>>,
    /// Per level, the pieces with a finer piece inside them seen.
    inside: Vec<HashSet<IVec3>>,
}

impl Default for SeenPieces {
    fn default() -> Self {
        SeenPieces { seen: vec![HashSet::default(); LEVELS as usize], inside: vec![HashSet::default(); LEVELS as usize] }
    }
}

impl SeenPieces {
    fn world(key: NodeKey, p: UVec3) -> IVec3 {
        key.index * PIECES as i32 + p.as_ivec3()
    }

    /// Marks pieces of `key` seen; whether any was new.
    pub fn insert(&mut self, key: NodeKey, set: PieceSet) -> bool {
        let mut new = false;
        for p in pieces_in(set) {
            let w = Self::world(key, p);
            if !self.seen[key.level as usize].insert(w) {
                continue;
            }
            new = true;
            for up in key.level + 1..LEVELS {
                if !self.inside[up as usize].insert(w >> (up - key.level) as i32) {
                    break;
                }
            }
        }
        new
    }

    /// The pieces of `key` that count as seen.
    pub fn of(&self, key: NodeKey) -> PieceSet {
        let l = key.level as usize;
        // Only the levels anything was seen at.
        let coarser: Vec<usize> = (l + 1..LEVELS as usize).filter(|&up| !self.seen[up].is_empty()).collect();
        if self.seen[l].is_empty() && self.inside[l].is_empty() && coarser.is_empty() {
            return 0;
        }
        pieces_in(ALL_PIECES)
            .filter(|&p| {
                let w = Self::world(key, p);
                self.seen[l].contains(&w) || self.inside[l].contains(&w) || coarser.iter().any(|&up| self.seen[up].contains(&(w >> (up - l) as i32)))
            })
            .fold(0, |set, p| set | piece_bit(p))
    }

    /// Pieces seen, over all levels.
    pub fn len(&self) -> usize {
        self.seen.iter().map(HashSet::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::occlusion::tests::{buffer, flat};

    /// The pieces of row `py` (all x and z).
    fn layer(py: usize) -> PieceSet {
        (0..PIECES).flat_map(|z| (0..PIECES).map(move |x| bit(x, py, z))).fold(0, |a, b| a | b)
    }

    #[test]
    fn the_surface_is_what_lies_near_the_ground() {
        // Air: nothing buried (and nothing cut); rock: everything buried.
        assert_eq!(surface_pieces(&Masks::of_buffer(&buffer(|_, _, _| false))), ALL_PIECES);
        assert_eq!(cut_pieces(&Masks::of_buffer(&buffer(|_, _, _| false))), 0);
        assert_eq!(surface_pieces(&Masks::of_buffer(&buffer(|_, _, _| true))), 0);
        // Ground 30 cells up, with a cave low down: the ground's pieces and
        // those over them are surface, the cave's buried.
        let ground = Masks::of_buffer(&buffer(|x, y, z| y <= APRON + 30 && !((5..10).contains(&y) && (20..30).contains(&x) && (20..30).contains(&z))));
        assert_eq!(surface_pieces(&ground), layer(1) | layer(2));
        let cut = cut_pieces(&ground);
        assert_eq!(cut & layer(1), layer(1));
        assert!(cut & layer(0) != 0, "the cave is cut");
        assert_eq!(cut & surface_pieces(&ground) & layer(0), 0);
        // A shaft from the ground down into the cave: its columns' ground is
        // the cave floor, so the cave's pieces under it are surface too.
        let shaft = Masks::of_buffer(&buffer(|x, y, z| y <= APRON + 30 && !((5..10).contains(&y) && (20..30).contains(&x) && (20..30).contains(&z)) && !((24..27).contains(&x) && (24..27).contains(&z) && y >= 5)));
        assert_ne!(surface_pieces(&shaft) & cut_pieces(&shaft) & layer(0), 0);
    }

    #[test]
    fn stand_ins_are_met_where_a_reached_space_touches_them() {
        use crate::occlusion::Occlusion;
        // A level-0 leaf with a tunnel along x out of its +x face, and a
        // stand-in beyond that face; the walk reached the tunnel.
        let open = NodeKey { level: 0, index: IVec3::ZERO };
        let stand_in = NodeKey { level: 0, index: IVec3::X };
        let tunnel = Occlusion::of_buffer(&buffer(|_, y, z| !(30..34).contains(&y) || !(30..34).contains(&z)));
        let mut data: HashMap<NodeKey, CullData> = HashMap::default();
        data.insert(open, CullData { occlusion: tunnel, bounds: None, unmeshed: 0, zones: crate::zones::ZoneFaces::uniform(crate::zones::ZONES, false), meshed_zones: Default::default() });
        data.insert(stand_in, CullData::uniform(true));
        let (split, leaves) = flat(IVec3::ZERO, IVec3::new(2, 1, 1));
        let tree = Tree { split: &split, leaves: &leaves };
        let graph = SpaceGraph::new(&tree, &data);
        let eye = open.min().as_vec3() + Vec3::new(30.0, 29.5, 29.5);
        let reached = graph.cave_walk(eye, Some(data[&open].occlusion.spaces.space(0))).expect("in the tree");
        assert!(graph.space_entered(&reached, open, 0));
        let met = stand_in_faces(&tree, &data, &graph, Some(&reached), [stand_in], |_, _, _, _| true);
        assert_eq!(met.len(), 1);
        let (lo, hi) = met[0].1[0];
        // On the shared face (x = 62), over the tunnel's cells.
        assert!(lo.x < 62.0 && hi.x > 62.0);
        assert!(lo.y >= 29.0 && hi.y <= 34.0 && lo.z >= 29.0 && hi.z <= 34.0, "{lo} {hi}");
        // Not reached: nothing meets it.
        let none = GraphReach { first: None, entered: vec![0; 1] };
        assert!(stand_in_faces(&tree, &data, &graph, Some(&none), [stand_in], |_, _, _, _| true).is_empty());
    }

    #[test]
    fn pieces_tile_nodes_and_levels() {
        // A piece's box is the node's cells it covers; a coarse piece's box
        // is its eight finer pieces' together.
        let coarse = NodeKey { level: 1, index: IVec3::new(-2, 0, 3) };
        let p = UVec3::new(1, 2, 0);
        let (lo, hi) = piece_box(coarse, p);
        let w = coarse.index * 3 + p.as_ivec3();
        let mut fine_lo = Vec3::splat(f32::MAX);
        let mut fine_hi = Vec3::splat(f32::MIN);
        for c in 0..8 {
            let fw = w * 2 + IVec3::new(c & 1, c >> 1 & 1, c >> 2);
            let key = NodeKey { level: 0, index: fw.div_euclid(IVec3::splat(3)) };
            let (a, b) = piece_box(key, fw.rem_euclid(IVec3::splat(3)).as_uvec3());
            fine_lo = fine_lo.min(a);
            fine_hi = fine_hi.max(b);
        }
        assert_eq!((lo, hi), (fine_lo, fine_hi));
    }

    #[test]
    fn seen_pieces_carry_across_levels() {
        let mut seen = SeenPieces::default();
        let fine = NodeKey { level: 0, index: IVec3::new(5, -1, -7) };
        assert!(seen.insert(fine, bit(2, 0, 1)));
        assert!(!seen.insert(fine, bit(2, 0, 1)));
        assert_eq!(seen.of(fine), bit(2, 0, 1));
        // The level-2 node over it: the piece holding that one counts.
        let w = fine.index * 3 + IVec3::new(2, 0, 1);
        let q = w >> 2i32;
        let coarse = NodeKey { level: 2, index: q.div_euclid(IVec3::splat(3)) };
        let local = q.rem_euclid(IVec3::splat(3)).as_uvec3();
        assert_eq!(seen.of(coarse), piece_bit(local));
        // Seen at level 2, every level-0 piece inside it counts.
        let mut seen = SeenPieces::default();
        seen.insert(coarse, piece_bit(local));
        assert_ne!(seen.of(fine) & bit(2, 0, 1), 0);
        assert_eq!(seen.of(NodeKey { level: 0, index: fine.index + IVec3::new(9, 0, 0) }), 0);
    }

    #[test]
    fn wanted_rows_hold_the_pieces_cells() {
        let set = bit(1, 0, 2) | bit(0, 2, 2);
        let rows = wanted_rows(64, set);
        for z in 0..64 {
            for y in 0..64 {
                for x in 0..64 {
                    let owned = [x, y, z].iter().all(|&v| (APRON..APRON + CELLS).contains(&v));
                    let want = owned && {
                        let p = [x, y, z].map(|v| (v - APRON) / PIECE);
                        set & bit(p[0], p[1], p[2]) != 0
                    };
                    assert_eq!(rows[y + 64 * z] >> x & 1 == 1, want, "{x} {y} {z}");
                }
            }
        }
    }
}
