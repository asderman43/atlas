//! Culling from the chunks' own data (`docs/culling.md`): what each LOD node
//! lets through, and which nodes the camera can't see.
//!
//! - **Open spaces** ([`Occlusion::spaces`]): a node's open space split into
//!   its separate parts (the air above the ground, each cave system), each
//!   with where it touches the node's six faces (a 60×60 bitmask per face), from
//!   its masks ([`crate::regions`]). The **cave walk** ([`cave_walk`]) goes from
//!   the space the eye is in to the spaces of neighbouring nodes that touch
//!   it across a face, never stepping back against a direction it already
//!   took: nodes none of whose spaces it reaches are hidden (caves from the
//!   surface, the surface from a cave).
//! - **Roofs** ([`Occlusion::roofs`]): per sixteenth of a node's
//!   footprint, the cell from which nothing is solid: an eye above it is in
//!   open space ([`surely_open`]), which every test needs.
//!
//! The walk is conservative: a node is hidden only if no line of sight from
//! the eye can reach it. Lines of sight themselves, through the openings
//! between spaces, are the sight walk's ([`crate::sight`]).

use std::sync::Arc;

use bevy_math::prelude::*;
use bevy_platform::collections::{HashMap, HashSet};

use atlas_world::{
    lod::{NodeKey, LEVELS},
    terrain::STRIDE,
};
use atlas_voxel::{VoxelBuffer, APRON};
use atlas_mesh::{Masks, Surface};

use crate::{
    graph::Spaces,
    pieces::{cut_pieces, row_cells, PieceSet, ALL_PIECES},
    regions::SampleSpaces,
    zones::{zones_of_cells, ZoneFaces, ZoneSet, ZONES},
};

/// Faces, in order: −x, +x, −y, +y, −z, +z.
pub(crate) const FACES: usize = 6;

/// A node's cells per axis.
pub(crate) const CELLS: usize = STRIDE;

/// Where a space touches a face: a row per cell along the face's second
/// axis, a bit per cell along its first (the other two axes in x, y, z
/// order).
pub type Face = [u64; CELLS];

/// A row of a node's cells, as bits from its first owned cell.
pub(crate) const FULL_ROW: u64 = (1 << CELLS) - 1;

/// The owned cells of a row of a [`Masks`] cell set, as bits from owned
/// cell 0.
pub(crate) fn owned(row: u64) -> u64 {
    row >> APRON & FULL_ROW
}

/// Boxes per axis of a node's footprint, for [`Occlusion::roofs`].
pub const BOXES: usize = 4;
const BOX_CELLS: usize = CELLS / BOXES;

pub(crate) fn opposite(face: usize) -> usize {
    face ^ 1
}

/// One open space of a node: the cells where it touches each face (`−x +x
/// −y +y −z +z`), and the pieces its cells lie in ([`crate::pieces`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Space {
    pub faces: [Face; FACES],
    pub pieces: PieceSet,
}

impl Space {
    /// Open across every face.
    pub const ALL: Space = Space { faces: [[FULL_ROW; CELLS]; FACES], pieces: ALL_PIECES };
    pub const NONE: Space = Space { faces: [[0; CELLS]; FACES], pieces: 0 };

    pub fn touches(&self, face: usize) -> bool {
        self.faces[face].iter().any(|&r| r != 0)
    }
}

static OPEN_SPACES: std::sync::LazyLock<Arc<[Space]>> = std::sync::LazyLock::new(|| Arc::from(vec![Space::ALL]));

/// Each leaf's spaces, dense: what the reference walk ([`cave_walk`],
/// [`sky_spaces`]) reads. The game walks the graph ([`crate::graph`]).
pub type DenseSpaces = HashMap<NodeKey, Dense>;

/// A leaf's spaces, dense, and the pairs a mouth joins.
#[derive(Clone, Debug)]
pub struct Dense {
    pub spaces: Arc<[Space]>,
    pub mouths: Arc<[(u16, u16)]>,
}

impl std::ops::Deref for Dense {
    type Target = [Space];
    fn deref(&self) -> &[Space] {
        &self.spaces
    }
}

impl From<Arc<[Space]>> for Dense {
    fn from(spaces: Arc<[Space]>) -> Dense {
        Dense { spaces, mouths: Arc::new([]) }
    }
}

/// The leaves' spaces, dense ([`Spaces::dense`]).
pub fn dense_spaces(data: &HashMap<NodeKey, CullData>) -> DenseSpaces {
    data.iter().map(|(k, d)| (*k, d.occlusion.spaces.dense())).collect()
}

/// What a node lets through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occlusion {
    /// Its open spaces that reach a face (sealed pockets let nothing
    /// through), by samples ([`SampleSpaces`]), kept sparsely.
    pub spaces: Arc<Spaces>,
    /// Per box (`x + BOXES · z`): cells, up from the node's floor, from which no
    /// cell in the box has a solid corner (0: none anywhere). An eye above
    /// it is in open space ([`surely_open`]).
    pub roofs: [u8; BOXES * BOXES],
}

impl Occlusion {
    /// Empty space: one space open on every face.
    pub fn open() -> Occlusion {
        Occlusion { spaces: Spaces::open(), roofs: [0; BOXES * BOXES] }
    }

    /// Solid rock: no space.
    pub fn solid() -> Occlusion {
        Occlusion { spaces: Spaces::none(), roofs: [CELLS as u8; BOXES * BOXES] }
    }

    pub fn uniform(solid: bool) -> Occlusion {
        if solid {
            Occlusion::solid()
        } else {
            Occlusion::open()
        }
    }

    /// Whether faces `a` and `b` see each other through one of its spaces.
    pub fn links(&self, a: usize, b: usize) -> bool {
        a != b && (0..self.spaces.len()).any(|s| self.spaces.touches(s, a) && self.spaces.touches(s, b))
    }

    /// From a chunk buffer (`CHUNK` samples, owned cells from `APRON`; for
    /// tests and tools: a build makes its masks once and calls
    /// [`Occlusion::of_samples`]).
    pub fn of_buffer(buffer: &VoxelBuffer) -> Occlusion {
        let masks = Masks::of_buffer(buffer);
        Occlusion::of_samples(&SampleSpaces::of_masks(&masks), &masks)
    }

    /// From a chunk buffer's masks and its spaces by samples.
    pub fn of_samples(samples: &SampleSpaces, masks: &Masks) -> Occlusion {
        Occlusion { spaces: Arc::new(Spaces::pack(&samples.spaces).with_mouths(&samples.mouths)), roofs: roofs_of(masks) }
    }
}

/// The face's other two axes, in x, y, z order.
pub(crate) fn face_axes(f: usize) -> (usize, usize) {
    match f / 2 {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

/// No space: a solid cell, a sealed pocket, a triangle outside the owned
/// cells (seams).
pub const NO_SPACE: u16 = u16::MAX;

/// Per owned sample column (`x + 61 z`), one past its highest solid sample
/// (0: none; 61: solid at the top): from the top down, each column found
/// at its first solid sample.
pub(crate) fn column_highs(masks: &Masks) -> Vec<usize> {
    let a = APRON;
    let n = CELLS + 1;
    let mut high = vec![0usize; n * n];
    for k in 0..n {
        let mut unknown = (1u64 << n) - 1;
        for j in (0..n).rev() {
            let row = masks.row(a + j, a + k) >> a;
            let mut found = unknown & row;
            unknown &= !row;
            while found != 0 {
                high[found.trailing_zeros() as usize + n * k] = j + 1;
                found &= found - 1;
            }
        }
    }
    high
}

/// Per box, the cell up from the floor from which none in the
/// box has a solid corner.
fn roofs_of(masks: &Masks) -> [u8; BOXES * BOXES] {
    let n = CELLS + 1;
    let high = column_highs(masks);
    let mut roofs = [0u8; BOXES * BOXES];
    for k in 0..CELLS {
        for i in 0..CELLS {
            // Cell `c` has a solid corner if a corner column's highest
            // solid sample is at `c` or `c + 1`: open from that sample on.
            let h = [high[i + n * k], high[i + 1 + n * k], high[i + n * (k + 1)], high[i + 1 + n * (k + 1)]].into_iter().max().unwrap().min(CELLS) as u8;
            let b = i / BOX_CELLS + BOXES * (k / BOX_CELLS);
            roofs[b] = roofs[b].max(h);
        }
    }
    roofs
}

/// Whether every cell `lo..=hi` (sample space) is surely in open space
/// (no solid corner), from the leaves' data: each in a level-0 leaf above
/// its box's roof ([`Occlusion::roofs`]). `false` when it can't tell
/// (coarse or missing leaves, a box over 64 cells a side).
pub fn surely_open(tree: &Tree, data: &HashMap<NodeKey, CullData>, lo: IVec3, hi: IVec3) -> bool {
    if (hi - lo).cmpge(IVec3::splat(64)).any() {
        return false;
    }
    (lo.z..=hi.z).all(|z| {
        (lo.x..=hi.x).all(|x| {
            (lo.y..=hi.y).all(|y| {
                let c = IVec3::new(x, y, z);
                let Some(leaf) = tree.leaf_at(c).filter(|k| k.level == 0) else { return false };
                let Some(d) = data.get(&leaf) else { return false };
                let l = (c - leaf.min()).as_uvec3();
                let b = l.x as usize / BOX_CELLS + BOXES * (l.z as usize / BOX_CELLS);
                l.y >= d.occlusion.roofs[b] as u32
            })
        })
    })
}

/// The LOD tree as selected: inner (split) nodes and the leaves drawn.
pub struct Tree<'a> {
    pub split: &'a HashSet<NodeKey>,
    pub leaves: &'a HashSet<NodeKey>,
}

impl Tree<'_> {
    fn top_key(p: IVec3) -> NodeKey {
        NodeKey::holding(p, LEVELS - 1)
    }

    /// The leaf whose owned cells hold sample-space point `p`.
    pub fn leaf_at(&self, p: IVec3) -> Option<NodeKey> {
        let mut key = Self::top_key(p);
        loop {
            if self.leaves.contains(&key) {
                return Some(key);
            }
            if !self.split.contains(&key) || key.level == 0 {
                return None;
            }
            key = *key.children().iter().find(|c| (p - c.min()).cmpge(IVec3::ZERO).all() && (p - c.max()).cmplt(IVec3::ZERO).all())?;
        }
    }

    /// Every leaf meeting the box of cells `lo..hi` (`hi` exclusive).
    pub fn leaves_in(&self, lo: IVec3, hi: IVec3, out: &mut Vec<NodeKey>) {
        let (a, b) = (Self::top_key(lo), Self::top_key(hi - 1));
        for z in a.index.z..=b.index.z {
            for y in a.index.y..=b.index.y {
                for x in a.index.x..=b.index.x {
                    self.descend(NodeKey { level: a.level, index: IVec3::new(x, y, z) }, lo, hi, out);
                }
            }
        }
    }

    fn descend(&self, key: NodeKey, lo: IVec3, hi: IVec3, out: &mut Vec<NodeKey>) {
        if key.max().cmple(lo).any() || key.min().cmpge(hi).any() {
            return;
        }
        if self.leaves.contains(&key) {
            out.push(key);
        } else if key.level > 0 && self.split.contains(&key) {
            for c in key.children() {
                self.descend(c, lo, hi, out);
            }
        }
    }
}

/// The cells just past face `f` of `key`, as a box `lo..hi`.
pub(crate) fn beyond(key: NodeKey, f: usize) -> (IVec3, IVec3) {
    let (mut lo, mut hi) = (key.min(), key.max());
    let axis = f / 2;
    if f.is_multiple_of(2) {
        lo[axis] -= 1;
        hi[axis] = lo[axis] + 1;
    } else {
        lo[axis] = hi[axis];
        hi[axis] += 1;
    }
    (lo, hi)
}

/// Whether `a`, where a space touches face `f` of `n`, meets `b`, where a
/// space touches the facing face of `m` (its neighbour across it). The two
/// may be of different levels: the finer one's cells are each inside one of
/// the coarser's.
pub(crate) fn masks_meet(n: NodeKey, f: usize, a: &Face, m: NodeKey, b: &Face) -> bool {
    if n.level == m.level {
        // Same footprint on the face.
        return a.iter().zip(b).any(|(x, y)| x & y != 0);
    }
    let ((fine, fa), (coarse, ca)) = if n.level < m.level { ((n, a), (m, b)) } else { ((m, b), (n, a)) };
    let (u, v) = face_axes(f);
    let (fs, cs) = (fine.step(), coarse.step());
    let (flo, clo) = (fine.min(), coarse.min());
    let cell = |axis: usize, i: usize| (flo[axis] + i as i32 * fs - clo[axis]).div_euclid(cs);
    for (i, &row) in fa.iter().enumerate() {
        let cv = cell(v, i);
        if row == 0 || !(0..CELLS as i32).contains(&cv) {
            continue;
        }
        let target = ca[cv as usize];
        if target == 0 {
            continue;
        }
        let mut bits = row;
        while bits != 0 {
            let j = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            let cu = cell(u, j);
            if (0..CELLS as i32).contains(&cu) && target & (1 << cu) != 0 {
                return true;
            }
        }
    }
    false
}

/// What the cave walk reached.
#[derive(Clone, Debug, Default)]
pub struct Reached {
    /// Leaves it entered.
    pub nodes: HashSet<NodeKey>,
    /// Their spaces it entered (index into [`Occlusion::spaces`]). A
    /// leaf's triangles outside its spaces ([`NO_SPACE`]) are drawn if the
    /// leaf was entered.
    pub spaces: HashSet<(NodeKey, u16)>,
}

impl Reached {
    /// Whether triangles of `key` in `space` may be seen.
    pub fn sees(&self, key: NodeKey, space: u16) -> bool {
        self.sees_any(key, &[space])
    }

    /// Whether triangles of `key` in any of `spaces` may be seen.
    pub fn sees_any(&self, key: NodeKey, spaces: &[u16]) -> bool {
        self.nodes.contains(&key) && spaces.iter().any(|&s| s == NO_SPACE || self.spaces.contains(&(key, s)))
    }
}

/// The leaves, and their spaces, reachable from the eye through open
/// space, or `None` if the eye is in no leaf (above the world, beyond the
/// view): cull nothing.
///
/// The walk goes from open space to open space: from `start` (the eye's
/// space in its leaf; `None` for every face) across each face it touches
/// into the spaces of the leaves beyond that touch it there, never back
/// against a direction already taken (a line of sight runs one way along
/// each axis). Leaves without data (still building) are one space open
/// everywhere.
pub fn cave_walk(eye: Vec3, tree: &Tree, dense: &DenseSpaces, start: Option<Space>) -> Option<Reached> {
    let first = tree.leaf_at(eye.floor().as_ivec3())?;
    let home = dense.get(&first).cloned().unwrap_or_else(|| OPEN_SPACES.clone().into());
    let start = start.unwrap_or(Space::ALL);
    // The spaces the eye's is made of, and those a mouth leads to from them.
    let exact = home.iter().position(|s| *s == start).map(|j| vec![j]);
    let sealed = start == Space::NONE;
    let mut starts = vec![(first, Dense::from(Arc::from(vec![start])), 0)];
    let mut seeds: HashSet<(NodeKey, u16)> = HashSet::default();
    match exact.or_else(|| crate::graph::spaces_making(&home, &start)) {
        Some(mine) => {
            seeds.extend(mine.iter().map(|&j| (first, j as u16)));
            for j in mine.iter().flat_map(|&j| joined(&home, j)) {
                if seeds.insert((first, j)) {
                    starts.push((first, home.clone(), j as usize));
                }
            }
        }
        // The leaf's data is older than the samples the eye's space came
        // from (a dig whose remesh hasn't landed). All of them: hiding the
        // ground under the eye is never conservative. The walk starts from
        // the eye's space still, and from what a mouth may lead it to.
        None => {
            for j in 0..home.len() {
                seeds.insert((first, j as u16));
                if !sealed && !joined(&home, j).is_empty() {
                    starts.push((first, home.clone(), j));
                }
            }
        }
    }
    let (nodes, spaces) = walk(tree, dense, starts, seeds, true);
    Some(Reached { nodes, spaces })
}

/// The spaces a mouth joins to space `j`.
fn joined(of: &Dense, j: usize) -> Vec<u16> {
    of.mouths.iter().filter_map(|&(a, b)| if a as usize == j { Some(b) } else if b as usize == j { Some(a) } else { None }).collect()
}

/// The spaces joined to the sky through open space, any way round: those
/// of leaves with no surface and no rock (the air over the land, which
/// the stream knows without building), and every space they lead to. A
/// space not among them is closed in rock, so the sun reaches it only
/// through rock whose sunward surface is in a space that is: its
/// triangles shade nothing outside it.
pub fn sky_spaces(tree: &Tree, data: &HashMap<NodeKey, CullData>, dense: &DenseSpaces) -> HashSet<(NodeKey, u16)> {
    let mut starts = Vec::new();
    let mut seeds = HashSet::default();
    for &key in tree.leaves {
        if let (Some(d), Some(spaces)) = (data.get(&key), dense.get(&key)) {
            if d.bounds.is_none() && spaces.len() == 1 && spaces[0] == Space::ALL {
                starts.push((key, spaces.clone(), 0));
                seeds.insert((key, 0));
            }
        }
    }
    walk(tree, dense, starts, seeds, false).1
}

/// A breadth-first walk over open spaces from `starts` (leaf, its spaces,
/// which), `entered` holding the spaces already counted as reached:
/// across each face a space touches into the spaces beyond that touch it
/// there, with `directional`, never back against a direction already
/// taken. Leaves without data (still building) are open everywhere. The
/// leaves and spaces reached.
fn walk(
    tree: &Tree,
    dense: &DenseSpaces,
    starts: Vec<(NodeKey, Dense, usize)>,
    mut entered: HashSet<(NodeKey, u16)>,
    directional: bool,
) -> (HashSet<NodeKey>, HashSet<(NodeKey, u16)>) {
    let spaces = |key: NodeKey| dense.get(&key).cloned().unwrap_or_else(|| OPEN_SPACES.clone().into());
    let mut reached = HashSet::default();
    let mut queue: std::collections::VecDeque<_> = starts.into_iter().map(|(k, of, i)| (k, of, i, 0u8)).collect();
    let mut near = Vec::new();
    while let Some((key, of, i, directions)) = queue.pop_front() {
        reached.insert(key);
        let space = &of[i];
        for j in joined(&of, i) {
            if entered.insert((key, j)) {
                queue.push_back((key, of.clone(), j as usize, directions));
            }
        }
        for f in 0..FACES {
            if directions & (1 << opposite(f)) != 0 || !space.touches(f) {
                continue;
            }
            let (lo, hi) = beyond(key, f);
            near.clear();
            tree.leaves_in(lo, hi, &mut near);
            for &next in &near {
                let theirs = spaces(next);
                for (j, s) in theirs.iter().enumerate() {
                    if masks_meet(key, f, &space.faces[f], next, &s.faces[opposite(f)]) && entered.insert((next, j as u16)) {
                        queue.push_back((next, theirs.clone(), j, if directional { directions | 1 << f } else { 0 }));
                    }
                }
            }
        }
    }
    (reached, entered)
}

/// How far the eye may move before the culling is worked out again (the
/// stream's pass): the smallest eye box an answer holds for.
pub const EYE_SLACK: f32 = 0.25;

/// What the culling needs of a leaf: its occlusion and, if drawn, its
/// mesh's world box (the sight walk's target).
#[derive(Clone, Debug)]
pub struct CullData {
    pub occlusion: Occlusion,
    pub bounds: Option<(Vec3, Vec3)>,
    /// Its pieces with surface left out of its mesh ([`crate::pieces`]).
    pub unmeshed: PieceSet,
    /// Its zone faces ([`ZONES`] a side), for the zone walk and the face
    /// shadows ([`crate::zones`]).
    pub zones: ZoneFaces,
    /// The zones its ground mesh has triangles in.
    pub meshed_zones: ZoneSet,
    /// Its solid samples, for lines through it ([`crate::lines`]); `None`: all
    /// one, as its spaces say.
    pub solid: Option<Arc<Masks>>,
}

/// A mesh's world box.
fn bounds_of(key: NodeKey, surface: &Surface) -> Option<(Vec3, Vec3)> {
    let bounds = surface.positions.iter().fold(None, |b: Option<(Vec3, Vec3)>, &p| Some(b.map_or((p, p), |(lo, hi)| (lo.min(p), hi.max(p)))));
    bounds.map(|(lo, hi)| (key.to_world(lo), key.to_world(hi)))
}

impl CullData {
    /// A built node's: from its buffer, and its mesh in node cells.
    /// (For tests and tools: a build calls [`CullData::of_masks`].)
    pub fn of_node(key: NodeKey, buffer: &VoxelBuffer, surface: &Surface) -> CullData {
        Self::of_masks(key, &Masks::of_buffer(buffer), surface, ALL_PIECES).0
    }

    /// From the node's masks, made once for its build, and its mesh, which
    /// holds the pieces `wanted` (of those with surface); with the spaces
    /// the mesh's own cells lie in ([`SampleSpaces::meshed`]).
    pub fn of_masks(key: NodeKey, masks: &Masks, surface: &Surface, wanted: PieceSet) -> (CullData, Box<[u16]>) {
        Self::of_samples(key, masks, &SampleSpaces::of_masks(masks), surface, wanted)
    }

    /// The same, from its spaces by samples.
    pub fn of_samples(key: NodeKey, masks: &Masks, samples: &SampleSpaces, surface: &Surface, wanted: PieceSet) -> (CullData, Box<[u16]>) {
        let bounds = bounds_of(key, surface);
        let occlusion = Occlusion::of_samples(samples, masks);
        let unmeshed = cut_pieces(masks) & !wanted;
        let zones = ZoneFaces::of_masks(masks, ZONES);
        let meshed_zones = zones_of_cells(masks, ZONES, |y, z| row_cells(wanted, y, z));
        (CullData { occlusion, bounds, unmeshed, zones, meshed_zones, solid: Some(Arc::new(masks.clone())) }, samples.meshed(masks, wanted))
    }

    /// A far node's ([`crate::far`]): open air to the walks, whatever is in it;
    /// only its mesh's box is kept.
    pub fn far(key: NodeKey, surface: &Surface) -> CullData {
        CullData { bounds: bounds_of(key, surface), ..CullData::uniform(false) }
    }

    /// A node with no surface: all open, or all rock (a node known solid,
    /// or a buried node's stand-in, taken as solid until seen into).
    pub fn uniform(solid: bool) -> CullData {
        CullData { occlusion: Occlusion::uniform(solid), bounds: None, unmeshed: 0, zones: ZoneFaces::uniform(ZONES, solid), meshed_zones: ZoneSet::default(), solid: None }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::regions::Regions;
    use atlas_voxel::{Material, Sample};

    use atlas_world::terrain::CHUNK;

    const ROCK: Sample = Sample::new(255, Material::Stone);

    pub(crate) fn buffer(solid: impl Fn(usize, usize, usize) -> bool) -> VoxelBuffer {
        VoxelBuffer::from_fn(CHUNK, |x, y, z| if solid(x, y, z) { ROCK } else { Sample::AIR })
    }

    #[test]
    fn open_spaces_follow_the_buffer() {
        // Air: one space on every face; rock: none.
        assert_eq!(&*Occlusion::of_buffer(&buffer(|_, _, _| false)).spaces.dense(), &[Space::ALL]);
        assert!(Occlusion::of_buffer(&buffer(|_, _, _| true)).spaces.is_empty());
        // A tunnel along x: one space, on −x and +x only, in the middle.
        let tunnel = Occlusion::of_buffer(&buffer(|_, y, z| !(30..34).contains(&y) || !(30..34).contains(&z)));
        assert_eq!(tunnel.spaces.len(), 1);
        assert!(tunnel.links(0, 1) && (2..FACES).all(|f| !tunnel.spaces.touches(0, f)));
        // Cells 28..32 (samples 30..34 less the apron, and the cell below
        // each, which has an empty corner) in y and z.
        let mut face = [0; CELLS];
        for r in &mut face[27..32] {
            *r = 0b11111 << 27;
        }
        assert_eq!(tunnel.spaces.space(0).faces[0], face);
        // Ground halfway up: the sides and the top link, the bottom is shut.
        let ground = Occlusion::of_buffer(&buffer(|_, y, _| y < 30));
        assert!(ground.links(0, 3) && ground.links(1, 4) && ground.links(4, 5));
        assert!((0..FACES).all(|f| !ground.links(2, f)));
        // A sealed hollow is no space.
        let hollow = Occlusion::of_buffer(&buffer(|x, y, z| [x, y, z].iter().any(|v| !(20..40).contains(v))));
        assert!(hollow.spaces.is_empty());
        // Ground with a tunnel under it along z: two spaces, so the air
        // doesn't link the tunnel's ends.
        let both = buffer(|x, y, _| y < 40 && !((10..14).contains(&x) && (10..14).contains(&y)));
        let o = Occlusion::of_buffer(&both);
        assert_eq!(o.spaces.len(), 2);
        let air = Regions::of_buffer(&both).space_at(UVec3::new(30, 50, 30)).unwrap();
        assert!(air.touches(3) && !air.touches(2));
        let cave = Regions::of_buffer(&both).space_at(UVec3::new(9, 9, 30)).unwrap();
        assert!(cave.touches(4) && cave.touches(5) && !cave.touches(3));
        assert_eq!(Regions::of_buffer(&both).space_at(UVec3::new(30, 5, 30)), None);
    }

    #[test]
    fn face_grids_meet_across_levels() {
        let small = NodeKey { level: 0, index: IVec3::ZERO };
        // The level-1 node beside it along +x: its −x face covers small's
        // +x face in its first 30×30 cells.
        let beside = NodeKey { level: 1, index: IVec3::new(1, 0, 0) };
        let one = |u: usize, v: usize| {
            let mut f = [0; CELLS];
            f[v] = 1 << u;
            f
        };
        assert!(masks_meet(small, 1, &one(0, 0), beside, &one(0, 0)));
        assert!(masks_meet(small, 1, &one(59, 59), beside, &one(29, 29)));
        assert!(masks_meet(small, 1, &one(58, 3), beside, &one(29, 1)));
        assert!(!masks_meet(small, 1, &one(59, 59), beside, &one(30, 30)));
        assert!(masks_meet(beside, 0, &one(29, 29), small, &one(59, 58)));
        assert!(!masks_meet(beside, 0, &one(29, 29), small, &one(0, 0)));
        // Same level: cell for cell.
        let next = NodeKey { level: 0, index: IVec3::X };
        assert!(masks_meet(small, 1, &one(7, 9), next, &one(7, 9)));
        assert!(!masks_meet(small, 1, &one(7, 9), next, &one(8, 9)));
    }

    /// The flood fill that made a node's spaces before the masks, per
    /// owned cell (a cell open if a corner is empty): its spaces in order of
    /// their first cell, and each cell's space ([`NO_SPACE`] for rock and
    /// sealed pockets).
    fn flood_fill(buffer: &VoxelBuffer) -> (Vec<Space>, Vec<u16>) {
        let (a, n) = (APRON, CELLS + 1);
        let empty: Vec<bool> = (0..n * n * n).map(|i| !buffer.get(a + i % n, a + i / n % n, a + i / (n * n)).is_solid()).collect();
        let e = |x: usize, y: usize, z: usize| empty[x + n * (y + n * z)];
        let open: Vec<bool> = (0..CELLS.pow(3))
            .map(|i| {
                let (x, y, z) = (i % CELLS, i / CELLS % CELLS, i / (CELLS * CELLS));
                (0..8).any(|c| e(x + (c & 1), y + (c >> 1 & 1), z + (c >> 2 & 1)))
            })
            .collect();
        let mut component = vec![u32::MAX; open.len()];
        let (mut of_component, mut spaces, mut stack) = (Vec::new(), Vec::new(), Vec::new());
        let stride = [1, CELLS, CELLS * CELLS];
        for start in 0..open.len() {
            if !open[start] || component[start] != u32::MAX {
                continue;
            }
            let c = of_component.len() as u32;
            component[start] = c;
            stack.push(start);
            let mut space = Space::NONE;
            while let Some(i) = stack.pop() {
                let p = [i % CELLS, i / CELLS % CELLS, i / (CELLS * CELLS)];
                space.pieces |= crate::pieces::piece_bit(UVec3::from_array(p.map(|v| (v / crate::pieces::PIECE) as u32)));
                for axis in 0..3 {
                    for (f, at) in [(2 * axis, 0), (2 * axis + 1, CELLS - 1)] {
                        if p[axis] == at {
                            let (u, v) = face_axes(f);
                            space.faces[f][p[v]] |= 1 << p[u];
                        }
                    }
                    for (ok, j) in [(p[axis] > 0, i.wrapping_sub(stride[axis])), (p[axis] + 1 < CELLS, i + stride[axis])] {
                        if ok && open[j] && component[j] == u32::MAX {
                            component[j] = c;
                            stack.push(j);
                        }
                    }
                }
            }
            if (0..FACES).any(|f| space.touches(f)) {
                of_component.push(spaces.len() as u16);
                spaces.push(space);
            } else {
                of_component.push(NO_SPACE);
            }
        }
        (spaces, component.iter().map(|&c| if c == u32::MAX { NO_SPACE } else { of_component[c as usize] }).collect())
    }

    /// Buffers to compare on: shapes, noise, and generated nodes with caves
    /// at several levels.
    fn samples() -> Vec<VoxelBuffer> {
        let mut out = vec![
            buffer(|_, _, _| false),
            buffer(|_, _, _| true),
            buffer(|_, y, _| y < 30),
            buffer(|x, y, z| [x, y, z].iter().any(|v| !(20..40).contains(v))),
            buffer(|x, y, _| y < 40 && !((10..14).contains(&x) && (10..14).contains(&y))),
        ];
        // Noise: three in four samples solid, so caves of every size.
        out.push(buffer(|x, y, z| ((x * 73_856_093) ^ (y * 19_349_663) ^ (z * 83_492_791)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 62 != 0));
        let gen = atlas_world::generator::WorldGen::default();
        let cache = atlas_world::lod::BoundsCache::default();
        for (level, index) in [(0, IVec3::new(-13, 0, -4)), (0, IVec3::new(24, -1, 20)), (0, IVec3::new(-8, 0, 10)), (1, IVec3::new(3, -1, 2)), (2, IVec3::new(6, -1, 5)), (3, IVec3::new(1, 0, -1))] {
            let key = NodeKey { level, index };
            out.extend(atlas_world::lod::node_buffer(key, &gen, &atlas_world::edits::Overlay::default(), &cache));
        }
        out
    }

    #[test]
    fn regions_are_the_flood_fills_spaces() {
        for (k, b) in samples().iter().enumerate() {
            let (spaces, labels) = flood_fill(b);
            let regions = Regions::of_buffer(b);
            assert_eq!(&*regions.spaces, &spaces[..], "buffer {k}: spaces");
            for (i, &label) in labels.iter().enumerate() {
                let c = UVec3::new((i % CELLS) as u32, (i / CELLS % CELLS) as u32, (i / (CELLS * CELLS)) as u32);
                assert_eq!(regions.space_index_at(c).unwrap_or(NO_SPACE), label, "buffer {k}: cell {c}");
            }
        }
    }

    #[test]
    fn meshed_spaces_are_those_of_the_triangles() {
        for (k, b) in samples().iter().enumerate() {
            let (_, labels) = flood_fill(b);
            let surface = atlas_mesh::flying_edges::mesh_chunk(b);
            // Each triangle's space, by the cell its middle is in.
            let mut want: Vec<u16> = surface
                .triangles()
                .map(|t| {
                    let c = (((t[0] + t[1] + t[2]) / 3.0) - APRON as f32).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(CELLS as i32 - 1));
                    labels[c.x as usize + CELLS * (c.y as usize + CELLS * c.z as usize)]
                })
                .collect();
            want.sort_unstable();
            want.dedup();
            let masks = Masks::of_buffer(b);
            assert_eq!(&*Regions::of_masks(&masks).meshed(&masks, crate::pieces::ALL_PIECES), &want[..], "buffer {k}");
        }
    }

    #[test]
    fn roofs_are_the_columns() {
        for (k, b) in samples().iter().enumerate() {
            let (a, n) = (APRON, CELLS + 1);
            let solid = |x: usize, y: usize, z: usize| b.get(a + x, a + y, a + z).is_solid();
            let mut roofs = [0u8; BOXES * BOXES];
            for kz in 0..CELLS {
                for i in 0..CELLS {
                    let corners = [(i, kz), (i + 1, kz), (i, kz + 1), (i + 1, kz + 1)];
                    let high = corners.map(|(x, z)| (0..n).rev().find(|&j| solid(x, j, z)).map_or(0, |j| j + 1));
                    let bx = i / BOX_CELLS + BOXES * (kz / BOX_CELLS);
                    roofs[bx] = roofs[bx].max(high.into_iter().max().unwrap().min(CELLS) as u8);
                }
            }
            assert_eq!(Occlusion::of_buffer(b).roofs, roofs, "buffer {k}: roofs");
        }
    }

    #[test]
    fn regions_give_the_eye_space() {
        // Ground with a tunnel through it and a sealed pocket in the rock.
        let b = buffer(|x, y, z| {
            let tunnel = (y as i32 - 12).abs() < 3 && (z as i32 - 20).abs() < 3;
            let pocket = (x as i32 - 40).abs() < 3 && (y as i32 - 8).abs() < 3 && (z as i32 - 40).abs() < 3;
            y <= APRON + 30 && !tunnel && !pocket
        });
        let cells = Regions::of_buffer(&b);
        // In rock, in the sealed pocket, in the tunnel, in the air.
        assert_eq!(cells.space_at(UVec3::new(30, 5, 30)), None);
        assert_eq!(cells.space_at(UVec3::new(38, 6, 38)), Some(Space::NONE));
        let tunnel = cells.space_at(UVec3::new(30, 10, 18)).expect("open");
        let air = cells.space_at(UVec3::new(30, 50, 30)).expect("open");
        assert!(tunnel != Space::NONE && air != Space::NONE && tunnel != air);
        assert!(tunnel.touches(0) && tunnel.touches(1) && !tunnel.touches(3));
    }

    #[test]
    fn roofs_are_where_open_space_begins() {
        // Samples up to 30 above the floor solid: cell 30 has solid corners
        // below, cell 31 none.
        let ground = Occlusion::of_buffer(&buffer(|_, y, _| y <= APRON + 30));
        assert!(ground.roofs.iter().all(|&r| r == 31), "{:?}", ground.roofs);
        // A pillar in one box raises that box only.
        let pillar = Occlusion::of_buffer(&buffer(|x, y, z| y <= APRON + 30 || (x == APRON + 3 && z == APRON + 3 && y <= APRON + 50)));
        assert_eq!(pillar.roofs[0], 51);
        assert_eq!(pillar.roofs[1], 31);
        assert_eq!(Occlusion::open().roofs, [0; BOXES * BOXES]);
        // From the leaves: above the roof is open, at it isn't; a missing leaf can't tell.
        let key = NodeKey { level: 0, index: IVec3::ZERO };
        let (split, leaves) = flat(IVec3::ZERO, IVec3::ONE);
        let tree = Tree { split: &split, leaves: &leaves };
        let data: HashMap<NodeKey, CullData> = [(key, CullData { occlusion: ground, ..CullData::uniform(false) })].into_iter().collect();
        let at = |y: i32| key.min() + IVec3::new(20, y, 20);
        assert!(surely_open(&tree, &data, at(31), at(40)));
        assert!(!surely_open(&tree, &data, at(30), at(40)));
        assert!(!surely_open(&tree, &data, at(31) - IVec3::new(40, 0, 0), at(40)));
    }

    /// A flat tree of level-0 leaves `lo..hi` (indices).
    /// Level-0 leaves `lo..hi` (indices) and the split nodes over them.
    pub(crate) fn flat(lo: IVec3, hi: IVec3) -> (HashSet<NodeKey>, HashSet<NodeKey>) {
        let mut leaves = HashSet::default();
        let mut split = HashSet::default();
        for z in lo.z..hi.z {
            for y in lo.y..hi.y {
                for x in lo.x..hi.x {
                    let mut k = NodeKey { level: 0, index: IVec3::new(x, y, z) };
                    leaves.insert(k);
                    while k.level < LEVELS - 1 {
                        k = atlas_world::lod::ancestor(k, k.level + 1);
                        split.insert(k);
                    }
                }
            }
        }
        (split, leaves)
    }

    fn centre(k: NodeKey) -> Vec3 {
        (k.min() + k.max()).as_vec3() * 0.5
    }

    #[test]
    fn the_walk_stays_in_a_sealed_cave() {
        let (split, leaves) = flat(IVec3::splat(-3), IVec3::splat(4));
        let tree = Tree { split: &split, leaves: &leaves };
        // Everything solid except the camera's node.
        let data = |o: Occlusion| CullData { occlusion: o, ..CullData::uniform(false) };
        let mut occ: HashMap<NodeKey, CullData> = leaves.iter().map(|&k| (k, data(Occlusion::solid()))).collect();
        let home = NodeKey { level: 0, index: IVec3::ZERO };
        occ.insert(home, data(Occlusion::open()));
        let seen = cave_walk(centre(home), &tree, &dense_spaces(&occ), None).unwrap().nodes;
        // Nothing past it (its neighbours have no space to enter).
        assert_eq!(seen.len(), 1);
        // All open: everything is seen.
        let open: HashMap<NodeKey, CullData> = leaves.iter().map(|&k| (k, data(Occlusion::open()))).collect();
        assert_eq!(cave_walk(centre(home), &tree, &dense_spaces(&open), None).unwrap().nodes.len(), leaves.len());
        // A tunnel along +x from the cave: the nodes along it are seen.
        let tunnel = |row: u64| {
            let mut space = Space::NONE;
            space.faces[0][30] = row;
            space.faces[1][30] = row;
            Occlusion { spaces: Arc::new(Spaces::pack(&[space])), roofs: [0; 16] }
        };
        for x in 1..4 {
            occ.insert(NodeKey { level: 0, index: IVec3::new(x, 0, 0) }, data(tunnel(1 << 27)));
        }
        let seen = cave_walk(centre(home), &tree, &dense_spaces(&occ), None).unwrap().nodes;
        assert!(seen.contains(&NodeKey { level: 0, index: IVec3::new(3, 0, 0) }));
        assert!(!seen.contains(&NodeKey { level: 0, index: IVec3::new(3, 1, 0) }));
        // A tunnel whose ends don't line up with the next one's: it stops.
        occ.insert(NodeKey { level: 0, index: IVec3::new(2, 0, 0) }, data(tunnel(1 << 28)));
        let seen = cave_walk(centre(home), &tree, &dense_spaces(&occ), None).unwrap().nodes;
        assert!(seen.contains(&NodeKey { level: 0, index: IVec3::new(1, 0, 0) }));
        assert!(!seen.contains(&NodeKey { level: 0, index: IVec3::new(2, 0, 0) }));
        // Starting in the space of the eye: from a space touching only +y,
        // the tunnel at −x/+x... isn't entered.
        occ.insert(NodeKey { level: 0, index: IVec3::new(2, 0, 0) }, data(tunnel(1 << 27)));
        let mut up = Space::NONE;
        up.faces[3] = [FULL_ROW; CELLS];
        let seen = cave_walk(centre(home), &tree, &dense_spaces(&occ), Some(up)).unwrap().nodes;
        assert!(!seen.contains(&NodeKey { level: 0, index: IVec3::X }));
    }

    #[test]
    fn the_walk_crosses_levels() {
        // Level-0 nodes in one level-1 node, a level-1 neighbour beside it.
        let mut leaves = HashSet::default();
        let mut split = HashSet::default();
        let parent = NodeKey { level: 1, index: IVec3::ZERO };
        for c in parent.children() {
            leaves.insert(c);
        }
        let beside = NodeKey { level: 1, index: IVec3::X };
        leaves.insert(beside);
        let mut k = parent;
        while k.level < LEVELS - 1 {
            split.insert(k);
            k = NodeKey { level: k.level + 1, index: k.index.div_euclid(IVec3::splat(2)) };
        }
        split.insert(k);
        let tree = Tree { split: &split, leaves: &leaves };
        assert_eq!(tree.leaf_at(centre(beside).as_ivec3()), Some(beside));
        let seen = cave_walk(centre(parent.children()[0]), &tree, &DenseSpaces::default(), None).unwrap().nodes;
        assert!(seen.contains(&beside));
    }
}
