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
//! - **Occluders** ([`Occlusion::tops`]): per sixteenth of a node's
//!   footprint, how high its columns are solid from the node's floor. The
//!   **horizon** ([`horizon_hidden`]) raises an elevation horizon round the
//!   camera from them, nearest first, and hides any node below it: valleys
//!   behind mountains.
//!
//! Both are conservative: a node is hidden only if no line of sight from
//! the eye can reach it.

use std::sync::Arc;

use bevy_math::prelude::*;
use bevy_platform::collections::{HashMap, HashSet};

use atlas_world::{
    generator::GROUND_FLOOR,
    lod::{NodeKey, LEVELS},
    terrain::STRIDE,
};
use atlas_voxel::{VoxelBuffer, APRON};
use atlas_mesh::{Masks, Surface};

use crate::regions::Regions;

/// Faces, in order: −x, +x, −y, +y, −z, +z.
pub(crate) const FACES: usize = 6;

/// A node's cells per axis.
pub(crate) const CELLS: usize = STRIDE;

/// Where a space touches a face: a row per cell along the face's second
/// axis, a bit per cell along its first (the other two axes in x, y, z
/// order).
pub type Face = [u64; CELLS];

const FULL_ROW: u64 = (1 << CELLS) - 1;

/// Occluder boxes per axis of a node's footprint.
pub const BOXES: usize = 4;
const BOX_CELLS: usize = CELLS / BOXES;

fn opposite(face: usize) -> usize {
    face ^ 1
}

/// One open space of a node: the cells where it touches each face (`−x +x
/// −y +y −z +z`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Space {
    pub faces: [Face; FACES],
}

impl Space {
    /// Open across every face.
    pub const ALL: Space = Space { faces: [[FULL_ROW; CELLS]; FACES] };
    pub const NONE: Space = Space { faces: [[0; CELLS]; FACES] };

    pub fn touches(&self, face: usize) -> bool {
        self.faces[face].iter().any(|&r| r != 0)
    }
}

static OPEN_SPACES: std::sync::LazyLock<Arc<[Space]>> = std::sync::LazyLock::new(|| Arc::from(vec![Space::ALL]));
static NO_SPACES: std::sync::LazyLock<Arc<[Space]>> = std::sync::LazyLock::new(|| Arc::from(Vec::new()));

/// What a node lets through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occlusion {
    /// Its open spaces that reach a face (sealed pockets let nothing
    /// through).
    pub spaces: Arc<[Space]>,
    /// Per occluder box (`x + BOXES · z`): cells, up from the node's floor,
    /// below which every column in the box is solid. `CELLS` = all of it.
    pub tops: [u8; BOXES * BOXES],
    /// Per occluder box: cells, up from the node's floor, from which no
    /// cell in the box has a solid corner (0: none anywhere). An eye above
    /// it is in open space ([`surely_open`]).
    pub roofs: [u8; BOXES * BOXES],
}

impl Occlusion {
    /// Empty space: one space open on every face; nothing occludes.
    pub fn open() -> Occlusion {
        Occlusion { spaces: OPEN_SPACES.clone(), tops: [0; BOXES * BOXES], roofs: [0; BOXES * BOXES] }
    }

    /// Solid rock: no space; all of it occludes.
    pub fn solid() -> Occlusion {
        Occlusion { spaces: NO_SPACES.clone(), tops: [CELLS as u8; BOXES * BOXES], roofs: [CELLS as u8; BOXES * BOXES] }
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
        a != b && self.spaces.iter().any(|s| s.touches(a) && s.touches(b))
    }

    /// Whether occluder box `b` is solid to the node's top.
    pub fn full(&self, b: usize) -> bool {
        self.tops[b] as usize >= CELLS
    }

    /// From a node's buffer (`CHUNK` samples, owned cells from `APRON`).
    /// From a chunk buffer (for tests and tools: a build makes its masks
    /// once and calls [`Occlusion::of_regions`]).
    pub fn of_buffer(buffer: &VoxelBuffer) -> Occlusion {
        let masks = Masks::of_buffer(buffer);
        Occlusion::of_regions(&Regions::of_masks(&masks), &masks)
    }

    /// From a chunk buffer's masks and its regions.
    pub fn of_regions(regions: &Regions, masks: &Masks) -> Occlusion {
        Occlusion { spaces: regions.spaces.clone(), tops: tops_of(masks), roofs: roofs_of(masks) }
    }
}

/// The face's other two axes, in x, y, z order.
fn face_axes(f: usize) -> (usize, usize) {
    match f / 2 {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

/// No space: a solid cell, a sealed pocket, a triangle outside the owned
/// cells (skirts).
pub const NO_SPACE: u16 = u16::MAX;

/// The open space the eye is in, from its node's buffer (`cell`: the
/// owned cell holding it). `None` if that cell is solid (the eye is in
/// rock): then the walk starts from every face.
pub fn eye_space(buffer: &VoxelBuffer, cell: UVec3) -> Option<Space> {
    Regions::of_buffer(buffer).space_at(cell)
}

/// Per occluder box, the cell up from the floor from which none in the
/// box has a solid corner.
fn roofs_of(masks: &Masks) -> [u8; BOXES * BOXES] {
    let a = APRON;
    let n = CELLS + 1;
    let columns = (1u64 << n) - 1;
    // Per sample column, one past its highest solid sample (0: none): from
    // the top down, each column found at its first solid sample.
    let mut high = vec![0usize; n * n];
    for k in 0..n {
        let mut unknown = columns;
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

/// Per occluder box, the cells solid (all eight corners) up from the floor
/// in every one of its columns.
fn tops_of(masks: &Masks) -> [u8; BOXES * BOXES] {
    let a = APRON;
    let n = CELLS + 1;
    let columns = (1u64 << n) - 1;
    // Solid samples up from the floor, per sample column: each column ends
    // at its first empty sample (all n if none).
    let mut prefix = vec![n; n * n];
    for k in 0..n {
        let mut alive = columns;
        for j in 0..n {
            let row = masks.row(a + j, a + k) >> a;
            let mut ended = alive & !row;
            alive &= row;
            while ended != 0 {
                prefix[ended.trailing_zeros() as usize + n * k] = j;
                ended &= ended - 1;
            }
        }
    }
    let mut tops = [CELLS as u8; BOXES * BOXES];
    for k in 0..CELLS {
        for i in 0..CELLS {
            // A cell is solid if its four corner columns are, up to it.
            let p = [prefix[i + n * k], prefix[i + 1 + n * k], prefix[i + n * (k + 1)], prefix[i + 1 + n * (k + 1)]];
            let cells = p.into_iter().min().unwrap().saturating_sub(1).min(CELLS) as u8;
            let b = i / BOX_CELLS + BOXES * (k / BOX_CELLS);
            tops[b] = tops[b].min(cells);
        }
    }
    tops
}

/// The LOD tree as selected: inner (split) nodes and the leaves drawn.
pub struct Tree<'a> {
    pub split: &'a HashSet<NodeKey>,
    pub leaves: &'a HashSet<NodeKey>,
}

impl Tree<'_> {
    fn top_key(p: IVec3) -> NodeKey {
        let top = LEVELS - 1;
        let size = STRIDE as i32 * (1 << top);
        NodeKey { level: top, index: (p - APRON as i32).div_euclid(IVec3::splat(size)) }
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
fn beyond(key: NodeKey, f: usize) -> (IVec3, IVec3) {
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
fn masks_meet(n: NodeKey, f: usize, a: &Face, m: NodeKey, b: &Face) -> bool {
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
        self.nodes.contains(&key) && (space == NO_SPACE || self.spaces.contains(&(key, space)))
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
pub fn cave_walk(eye: Vec3, tree: &Tree, data: &HashMap<NodeKey, CullData>, start: Option<Space>) -> Option<Reached> {
    walk_from(eye, tree, data, start, true)
}

/// [`cave_walk`] with leaves still building taken as rock: what the eye
/// reaches through built nodes alone, which [`cave_frontier`] grows from.
/// (Open, a node building would carry the walk through rock into the caves
/// beyond, and what to build would spread one ring a pass.)
pub fn built_walk(eye: Vec3, tree: &Tree, data: &HashMap<NodeKey, CullData>, start: Option<Space>) -> Option<Reached> {
    walk_from(eye, tree, data, start, false)
}

fn walk_from(eye: Vec3, tree: &Tree, data: &HashMap<NodeKey, CullData>, start: Option<Space>, unknown_open: bool) -> Option<Reached> {
    let first = tree.leaf_at(eye.floor().as_ivec3())?;
    let open = Occlusion::open();
    let spaces = |key: NodeKey| data.get(&key).map_or(open.spaces.clone(), |d| d.occlusion.spaces.clone());
    // The eye's space to begin with (all of its leaf's without one).
    let mut seeds: HashSet<(NodeKey, u16)> = spaces(first).iter().enumerate().filter(|(_, s)| start.is_none_or(|e| e == **s)).map(|(j, _)| (first, j as u16)).collect();
    // None matches: the leaf's data is older than the samples the eye's
    // space came from (a dig whose remesh hasn't landed). All of them, as
    // without one: hiding the ground under the eye is never conservative.
    // The walk itself still starts from the eye's space.
    if seeds.is_empty() {
        seeds = (0..spaces(first).len()).map(|j| (first, j as u16)).collect();
    }
    let start: Arc<[Space]> = Arc::from(vec![start.unwrap_or(Space::ALL)]);
    let (nodes, spaces) = walk(tree, data, vec![(first, start, 0)], seeds, true, unknown_open);
    Some(Reached { nodes, spaces })
}

/// The level-0 nodes to build for the caves the walk reached
/// (`docs/cave-lod.md`): each reached node, and across every face one of
/// its reached spaces touches, the next two nodes, so a cave's next stretch
/// is built before the eye can look into it (the walk then goes on from
/// there). Coarser leaves don't count: deep caves are carved at level 0
/// only. Nodes without data (still building) are left out by the caller.
pub fn cave_frontier(reached: &Reached, data: &HashMap<NodeKey, CullData>) -> HashSet<NodeKey> {
    let mut out = HashSet::default();
    for &(key, j) in &reached.spaces {
        if key.level != 0 {
            continue;
        }
        let Some(space) = data.get(&key).and_then(|d| d.occlusion.spaces.get(j as usize)) else { continue };
        out.insert(key);
        for f in 0..FACES {
            if space.touches(f) {
                let mut d = IVec3::ZERO;
                d[f / 2] = if f % 2 == 0 { -1 } else { 1 };
                out.insert(NodeKey { level: 0, index: key.index + d });
                out.insert(NodeKey { level: 0, index: key.index + 2 * d });
            }
        }
    }
    out
}

/// The spaces joined to the sky through open space, any way round: those
/// of leaves with no surface and no rock (the air over the land, which
/// the stream knows without building), and every space they lead to. A
/// space not among them is closed in rock, so the sun reaches it only
/// through rock whose sunward surface is in a space that is: its
/// triangles shade nothing outside it.
pub fn sky_spaces(tree: &Tree, data: &HashMap<NodeKey, CullData>) -> HashSet<(NodeKey, u16)> {
    let mut starts = Vec::new();
    let mut seeds = HashSet::default();
    for &key in tree.leaves {
        if let Some(d) = data.get(&key) {
            if d.bounds.is_none() && d.occlusion.spaces.len() == 1 && d.occlusion.spaces[0] == Space::ALL {
                starts.push((key, d.occlusion.spaces.clone(), 0));
                seeds.insert((key, 0));
            }
        }
    }
    walk(tree, data, starts, seeds, false, true).1
}

/// A breadth-first walk over open spaces from `starts` (leaf, its spaces,
/// which), `entered` holding the spaces already counted as reached:
/// across each face a space touches into the spaces beyond that touch it
/// there, with `directional`, never back against a direction already
/// taken. Leaves without data are open everywhere if `unknown_open`, else
/// rock. The leaves and spaces reached.
fn walk(
    tree: &Tree,
    data: &HashMap<NodeKey, CullData>,
    starts: Vec<(NodeKey, Arc<[Space]>, usize)>,
    mut entered: HashSet<(NodeKey, u16)>,
    directional: bool,
    unknown_open: bool,
) -> (HashSet<NodeKey>, HashSet<(NodeKey, u16)>) {
    let unknown = if unknown_open { Occlusion::open().spaces } else { NO_SPACES.clone() };
    let spaces = |key: NodeKey| data.get(&key).map_or(unknown.clone(), |d| d.occlusion.spaces.clone());
    let mut reached = HashSet::default();
    let mut queue: std::collections::VecDeque<_> = starts.into_iter().map(|(k, of, i)| (k, of, i, 0u8)).collect();
    let mut near = Vec::new();
    while let Some((key, of, i, directions)) = queue.pop_front() {
        reached.insert(key);
        let space = &of[i];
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

/// Bottoms an occluder may stand on, for the horizon: an occluder whose
/// solid column reaches down to `FLOORS[k]` hides lines of sight that stay
/// above it. The first is the bottom of the world.
const FLOORS: [f32; 8] = [f32::NEG_INFINITY, 8.0, 16.0, 32.0, 64.0, 128.0, 256.0, 512.0];

/// Azimuth sectors of the horizon.
const SECTORS: usize = 360;

/// How far the eye may move before the culling is worked out again (the
/// stream's pass): a node is hidden only by enough to stay hidden from
/// anywhere that close.
pub const EYE_SLACK: f32 = 0.25;

/// A node is hidden only this far (in slope) under the horizon, plus the
/// slack's worth at its distance.
const SLOPE_MARGIN: f32 = 0.01;

/// What the horizon needs of a leaf: its occlusion and, if drawn, its mesh's
/// world box.
#[derive(Clone, Debug)]
pub struct CullData {
    pub occlusion: Occlusion,
    pub bounds: Option<(Vec3, Vec3)>,
    /// A level-0 node's rock cells, for the occlusion by rock
    /// ([`crate::occluder`]); `None` elsewhere, or without rock.
    pub rock: Option<Arc<crate::occluder::Rock>>,
}

impl CullData {
    /// A built node's: from its buffer, and its mesh (skirts included) in
    /// node cells. (For tests and tools: a build calls [`CullData::of_masks`].)
    pub fn of_node(key: NodeKey, buffer: &VoxelBuffer, surface: &Surface) -> CullData {
        Self::of_masks(key, &Masks::of_buffer(buffer), surface).0
    }

    /// From the node's masks, made once for its build, and its mesh; with
    /// the spaces the mesh's own cells lie in ([`Regions::meshed`]).
    pub fn of_masks(key: NodeKey, masks: &Masks, surface: &Surface) -> (CullData, Box<[u16]>) {
        let bounds = surface.positions.iter().fold(None, |b: Option<(Vec3, Vec3)>, &p| Some(b.map_or((p, p), |(lo, hi)| (lo.min(p), hi.max(p)))));
        let (o, step) = (key.sample_origin().as_vec3(), key.step() as f32);
        let regions = Regions::of_masks(masks);
        let occlusion = Occlusion::of_regions(&regions, masks);
        let rock = if key.level == 0 { crate::occluder::Rock::of_masks(masks) } else { None };
        (CullData { occlusion, bounds: bounds.map(|(lo, hi)| (o + lo * step, o + hi * step)), rock }, regions.meshed(masks))
    }

    /// A node with no surface. (No rock for the occlusion, even if solid:
    /// a cold node's stand-in is this too, and it draws nothing. A node
    /// known to be all rock adds [`crate::occluder::Rock::full`].)
    pub fn uniform(solid: bool) -> CullData {
        CullData { occlusion: Occlusion::uniform(solid), bounds: None, rock: None }
    }
}

/// Horizontal distance from `p` to the rectangle `lo..hi`, and to its far
/// corner.
fn rect_distances(p: Vec2, lo: Vec2, hi: Vec2) -> (f32, f32) {
    let near = (lo - p).max(p - hi).max(Vec2::ZERO).length();
    let far = (p - lo).abs().max((p - hi).abs()).length();
    (near, far)
}

/// The azimuth range of the rectangle `lo..hi` seen from `p` (outside it),
/// as `(start, width)` in radians.
fn azimuths(p: Vec2, lo: Vec2, hi: Vec2) -> (f32, f32) {
    let centre = ((lo + hi) * 0.5 - p).to_angle();
    let mut a = f32::INFINITY;
    let mut b = f32::NEG_INFINITY;
    for c in [lo, Vec2::new(hi.x, lo.y), hi, Vec2::new(lo.x, hi.y)] {
        let d = (c - p).to_angle() - centre;
        let d = (d + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        a = a.min(d);
        b = b.max(d);
    }
    (centre + a, b - a)
}

fn sector(angle: f32) -> i64 {
    (angle / std::f32::consts::TAU * SECTORS as f32).floor() as i64
}

/// The drawn leaves hidden behind solid ground nearer the eye.
///
/// Occluders are the leaves' boxes ([`Occlusion::tops`]), each a solid
/// column from its floor up to its top; a box's floor goes on down through
/// the leaves below it while they are solid there, to the bottom of the
/// world if they all are. A box raises the horizon over the sectors it
/// covers entirely, by the lowest slope its top can show (at its far side
/// if above the eye, its near side if below), for lines of sight staying
/// above its floor. A drawn leaf whose mesh's highest slope is under the
/// horizon of every sector it touches, built only from boxes wholly nearer
/// than it, is hidden: every line of sight to it passes through some box
/// between its floor and its top.
///
/// `slack` is how far the eye may be from `eye` by the time the answer is
/// used (a moving camera: the pass takes frames). Past [`EYE_SLACK`] (which
/// the slope margin covers) occluders shrink and drawn boxes grow by the
/// rest, every way: moving the eye by `v` is moving the world by `−v`, and
/// a box grown by `e` holds every such move of it, one shrunk lies inside
/// every move, so what is hidden here is hidden from anywhere that close.
pub fn horizon_hidden(eye: Vec3, tree: &Tree, data: &HashMap<NodeKey, CullData>, slack: f32) -> HashSet<NodeKey> {
    let e = (slack - EYE_SLACK).max(0.0);
    struct Box {
        far: f32,
        floor: f32,
        top: f32,
        near: f32,
        start: f32,
        width: f32,
    }
    let p = eye.xz();
    let mut floors = Floors::default();
    let mut boxes = Vec::new();
    for &key in tree.leaves {
        let Some(d) = data.get(&key) else { continue };
        if d.occlusion.tops == [0; BOXES * BOXES] {
            continue;
        }
        // Rock all the way down under the whole node: every box's floor is
        // the bottom of the world (one lookup instead of sixteen).
        let grounded = grounded(key, tree, data, &mut floors);
        for b in 0..BOXES * BOXES {
            let cells = d.occlusion.tops[b] as i32;
            if cells == 0 {
                continue;
            }
            let step = key.step();
            let side = BOX_CELLS as i32 * step;
            let lo = key.min().xz() + IVec2::new(b as i32 % BOXES as i32, b as i32 / BOXES as i32) * side;
            let (lo, hi) = (lo.as_vec2() + e, (lo + side).as_vec2() - e);
            if lo.cmpge(hi).any() {
                continue;
            }
            let (near, far) = rect_distances(p, lo, hi);
            if near < 1.0 {
                continue;
            }
            let floor = if grounded { f32::NEG_INFINITY } else { floor_under(key, b, tree, data, &mut floors) + e };
            let (start, width) = azimuths(p, lo, hi);
            boxes.push(Box { far, floor, top: (key.min().y + cells * step) as f32 - e, near, start, width });
        }
    }
    boxes.sort_by(|a, b| a.far.total_cmp(&b.far));

    struct Drawn {
        key: NodeKey,
        near: f32,
        slope: f32,
        bucket: usize,
        first: i64,
        last: i64,
    }
    let mut drawn: Vec<Drawn> = tree
        .leaves
        .iter()
        .filter_map(|&key| {
            let (lo, hi) = data.get(&key)?.bounds?;
            let (lo, hi) = (lo - e, hi + e);
            let (near, far) = rect_distances(p, lo.xz(), hi.xz());
            if near < 1.0 {
                return None;
            }
            let slope = if hi.y > eye.y { (hi.y - eye.y) / near } else { (hi.y - eye.y) / far };
            // Lines of sight to it stay above the lower of the eye and its
            // bottom.
            let low = eye.y.min(lo.y);
            let bucket = FLOORS.iter().rposition(|&f| f <= low).unwrap_or(0);
            let (start, width) = azimuths(p, lo.xz(), hi.xz());
            Some(Drawn { key, near, slope, bucket, first: sector(start), last: sector(start + width) })
        })
        .collect();
    drawn.sort_by(|a, b| a.near.total_cmp(&b.near));

    let mut horizon = vec![f32::NEG_INFINITY; SECTORS * FLOORS.len()];
    let mut hidden = HashSet::default();
    let mut next = 0;
    for d in drawn {
        while next < boxes.len() && boxes[next].far <= d.near {
            let b = &boxes[next];
            next += 1;
            let slope = if b.top > eye.y { (b.top - eye.y) / b.far } else { (b.top - eye.y) / b.near };
            // Only sectors the box covers entirely.
            let first = sector(b.start) + 1;
            let last = sector(b.start + b.width) - 1;
            // Into the lowest bucket it serves; a bucket's horizon is the
            // highest of its own and those below it.
            let Some(k) = FLOORS.iter().position(|&f| f >= b.floor) else { continue };
            for s in first..=last {
                let h = &mut horizon[s.rem_euclid(SECTORS as i64) as usize * FLOORS.len() + k];
                *h = h.max(slope);
            }
        }
        if d.last - d.first >= SECTORS as i64 {
            continue;
        }
        let margin = SLOPE_MARGIN + 2.0 * EYE_SLACK / d.near;
        let under = (d.first..=d.last).all(|s| {
            let s = s.rem_euclid(SECTORS as i64) as usize;
            let row = &horizon[s * FLOORS.len()..][..=d.bucket];
            row.iter().any(|&h| d.slope + margin < h)
        });
        if under {
            hidden.insert(d.key);
        }
    }
    hidden
}

/// How far down occluder box `b` of `key` is solid: its node's floor, or
/// lower while the leaves under it are solid there, or the bottom of the
/// world.
fn floor_under(key: NodeKey, b: usize, tree: &Tree, data: &HashMap<NodeKey, CullData>, memo: &mut Floors) -> f32 {
    let side = BOX_CELLS as i32 * key.step();
    let lo = key.min().xz() + IVec2::new(b as i32 % BOXES as i32, b as i32 / BOXES as i32) * side;
    let hi = lo + side;
    let mut floor = key.min().y;
    let result = loop {
        let mut below = Vec::new();
        tree.leaves_in(IVec3::new(lo.x, floor - 1, lo.y), IVec3::new(hi.x, floor, hi.y), &mut below);
        // The bottom of the tree: under the ground floor, nothing but rock
        // was ever generated (and edits there are in leaves of the tree).
        if below.is_empty() {
            break if floor as f32 <= GROUND_FLOOR { f32::NEG_INFINITY } else { floor as f32 };
        }
        // Rock all the way down under it (most of what is under the ground).
        if below.iter().all(|&n| deep(n, tree, data, memo)) {
            break f32::NEG_INFINITY;
        }
        // Every box of every leaf under this one's footprint must be solid
        // all the way up.
        let solid = below.iter().all(|n| {
            let Some(d) = data.get(n) else { return false };
            let s = BOX_CELLS as i32 * n.step();
            (0..BOXES * BOXES).all(|c| {
                let clo = n.min().xz() + IVec2::new(c as i32 % BOXES as i32, c as i32 / BOXES as i32) * s;
                let chi = clo + s;
                let overlaps = clo.cmplt(hi).all() && chi.cmpgt(lo).all();
                !overlaps || d.occlusion.full(c)
            })
        });
        if !solid {
            break floor as f32;
        }
        floor = below.iter().map(|n| n.min().y).max().unwrap();
    };
    result
}

/// Leaves known solid from their top to the bottom of the world.
#[derive(Default)]
struct Floors {
    deep: HashMap<NodeKey, bool>,
}

/// Whether everything under leaf `key` is rock, to the bottom of the world.
fn grounded(key: NodeKey, tree: &Tree, data: &HashMap<NodeKey, CullData>, memo: &mut Floors) -> bool {
    let mut below = Vec::new();
    let (lo, hi) = (key.min(), key.max());
    tree.leaves_in(IVec3::new(lo.x, lo.y - 1, lo.z), IVec3::new(hi.x, lo.y, hi.z), &mut below);
    if below.is_empty() {
        lo.y as f32 <= GROUND_FLOOR
    } else {
        below.into_iter().all(|n| deep(n, tree, data, memo))
    }
}

/// Whether leaf `key` is all rock, and so is everything under it.
fn deep(key: NodeKey, tree: &Tree, data: &HashMap<NodeKey, CullData>, memo: &mut Floors) -> bool {
    if let Some(&d) = memo.deep.get(&key) {
        return d;
    }
    let solid = data.get(&key).is_some_and(|d| (0..BOXES * BOXES).all(|b| d.occlusion.full(b)));
    let result = solid && grounded(key, tree, data, memo);
    memo.deep.insert(key, result);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_voxel::{Material, Sample};

    use atlas_world::terrain::CHUNK;

    const ROCK: Sample = Sample::new(255, Material::Stone);

    fn buffer(solid: impl Fn(usize, usize, usize) -> bool) -> VoxelBuffer {
        VoxelBuffer::from_fn(CHUNK, |x, y, z| if solid(x, y, z) { ROCK } else { Sample::AIR })
    }

    #[test]
    fn open_spaces_follow_the_buffer() {
        // Air: one space on every face; rock: none.
        assert_eq!(&*Occlusion::of_buffer(&buffer(|_, _, _| false)).spaces, &[Space::ALL]);
        assert!(Occlusion::of_buffer(&buffer(|_, _, _| true)).spaces.is_empty());
        // A tunnel along x: one space, on −x and +x only, in the middle.
        let tunnel = Occlusion::of_buffer(&buffer(|_, y, z| !(30..34).contains(&y) || !(30..34).contains(&z)));
        assert_eq!(tunnel.spaces.len(), 1);
        assert!(tunnel.links(0, 1) && (2..FACES).all(|f| !tunnel.spaces[0].touches(f)));
        // Cells 28..32 (samples 30..34 less the apron, and the cell below
        // each, which has an empty corner) in y and z.
        let mut face = [0; CELLS];
        for r in &mut face[27..32] {
            *r = 0b11111 << 27;
        }
        assert_eq!(tunnel.spaces[0].faces[0], face);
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
        let air = eye_space(&both, UVec3::new(30, 50, 30)).unwrap();
        assert!(air.touches(3) && !air.touches(2));
        let cave = eye_space(&both, UVec3::new(9, 9, 30)).unwrap();
        assert!(cave.touches(4) && cave.touches(5) && !cave.touches(3));
        assert_eq!(eye_space(&both, UVec3::new(30, 5, 30)), None);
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

    #[test]
    fn occluder_tops_are_the_solid_columns() {
        let ground = Occlusion::of_buffer(&buffer(|_, y, _| y <= APRON + 30));
        // Samples up to 30 above the floor are solid: 30 cells.
        assert!(ground.tops.iter().all(|&t| t == 30), "{:?}", ground.tops);
        // A tunnel at the bottom of one box takes its column down to 0.
        let tunnel = Occlusion::of_buffer(&buffer(|x, y, _| y <= APRON + 30 && !(x < APRON + 5 && y < APRON + 4)));
        assert_eq!(tunnel.tops[0], 0);
        assert_eq!(tunnel.tops[BOXES * 2], 0);
        assert!(tunnel.tops[1] >= 29);
        assert!(Occlusion::of_buffer(&buffer(|_, _, _| true)).full(5));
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
            assert_eq!(&*Regions::of_masks(&masks).meshed(&masks), &want[..], "buffer {k}");
        }
    }

    #[test]
    fn tops_and_roofs_are_the_columns() {
        for (k, b) in samples().iter().enumerate() {
            let (a, n) = (APRON, CELLS + 1);
            let solid = |x: usize, y: usize, z: usize| b.get(a + x, a + y, a + z).is_solid();
            let (mut tops, mut roofs) = ([CELLS as u8; BOXES * BOXES], [0u8; BOXES * BOXES]);
            for kz in 0..CELLS {
                for i in 0..CELLS {
                    let corners = [(i, kz), (i + 1, kz), (i, kz + 1), (i + 1, kz + 1)];
                    let prefix = corners.map(|(x, z)| (0..n).take_while(|&j| solid(x, j, z)).count());
                    let high = corners.map(|(x, z)| (0..n).rev().find(|&j| solid(x, j, z)).map_or(0, |j| j + 1));
                    let bx = i / BOX_CELLS + BOXES * (kz / BOX_CELLS);
                    tops[bx] = tops[bx].min(prefix.into_iter().min().unwrap().saturating_sub(1).min(CELLS) as u8);
                    roofs[bx] = roofs[bx].max(high.into_iter().max().unwrap().min(CELLS) as u8);
                }
            }
            let o = Occlusion::of_buffer(b);
            assert_eq!(o.tops, tops, "buffer {k}: tops");
            assert_eq!(o.roofs, roofs, "buffer {k}: roofs");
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
        let mut kinds = [0; 3];
        for i in (0..CELLS.pow(3)).step_by(97) {
            let c = UVec3::new((i % CELLS) as u32, (i / CELLS % CELLS) as u32, (i / (CELLS * CELLS)) as u32);
            let want = eye_space(&b, c);
            kinds[match want { None => 0, Some(s) if s == Space::NONE => 1, Some(_) => 2 }] += 1;
            assert_eq!(cells.space_at(c), want, "cell {c}");
        }
        let pocket = UVec3::new(38, 6, 38);
        assert_eq!(cells.space_at(pocket), Some(Space::NONE));
        assert_eq!(eye_space(&b, pocket), Some(Space::NONE));
        assert!(kinds[0] > 0 && kinds[2] > 0, "{kinds:?}");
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
        let data: HashMap<NodeKey, CullData> = [(key, CullData { occlusion: ground, bounds: None, rock: None })].into_iter().collect();
        let at = |y: i32| key.min() + IVec3::new(20, y, 20);
        assert!(surely_open(&tree, &data, at(31), at(40)));
        assert!(!surely_open(&tree, &data, at(30), at(40)));
        assert!(!surely_open(&tree, &data, at(31) - IVec3::new(40, 0, 0), at(40)));
    }

    /// A flat tree of level-0 leaves `lo..hi` (indices).
    fn flat(lo: IVec3, hi: IVec3) -> (HashSet<NodeKey>, HashSet<NodeKey>) {
        let mut leaves = HashSet::default();
        let mut split = HashSet::default();
        for z in lo.z..hi.z {
            for y in lo.y..hi.y {
                for x in lo.x..hi.x {
                    let mut k = NodeKey { level: 0, index: IVec3::new(x, y, z) };
                    leaves.insert(k);
                    while k.level < LEVELS - 1 {
                        k = NodeKey { level: k.level + 1, index: k.index.div_euclid(IVec3::splat(2)) };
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
        let data = |o: Occlusion| CullData { occlusion: o, bounds: None, rock: None };
        let mut occ: HashMap<NodeKey, CullData> = leaves.iter().map(|&k| (k, data(Occlusion::solid()))).collect();
        let home = NodeKey { level: 0, index: IVec3::ZERO };
        occ.insert(home, data(Occlusion::open()));
        let seen = cave_walk(centre(home), &tree, &occ, None).unwrap().nodes;
        // Nothing past it (its neighbours have no space to enter).
        assert_eq!(seen.len(), 1);
        // All open: everything is seen.
        let open: HashMap<NodeKey, CullData> = leaves.iter().map(|&k| (k, data(Occlusion::open()))).collect();
        assert_eq!(cave_walk(centre(home), &tree, &open, None).unwrap().nodes.len(), leaves.len());
        // A tunnel along +x from the cave: the nodes along it are seen.
        let tunnel = |row: u64| {
            let mut space = Space::NONE;
            space.faces[0][30] = row;
            space.faces[1][30] = row;
            Occlusion { spaces: Arc::from(vec![space]), tops: [0; 16], roofs: [0; 16] }
        };
        for x in 1..4 {
            occ.insert(NodeKey { level: 0, index: IVec3::new(x, 0, 0) }, data(tunnel(1 << 27)));
        }
        let seen = cave_walk(centre(home), &tree, &occ, None).unwrap().nodes;
        assert!(seen.contains(&NodeKey { level: 0, index: IVec3::new(3, 0, 0) }));
        assert!(!seen.contains(&NodeKey { level: 0, index: IVec3::new(3, 1, 0) }));
        // A tunnel whose ends don't line up with the next one's: it stops.
        occ.insert(NodeKey { level: 0, index: IVec3::new(2, 0, 0) }, data(tunnel(1 << 28)));
        let seen = cave_walk(centre(home), &tree, &occ, None).unwrap().nodes;
        assert!(seen.contains(&NodeKey { level: 0, index: IVec3::new(1, 0, 0) }));
        assert!(!seen.contains(&NodeKey { level: 0, index: IVec3::new(2, 0, 0) }));
        // Starting in the space of the eye: from a space touching only +y,
        // the tunnel at −x/+x... isn't entered.
        occ.insert(NodeKey { level: 0, index: IVec3::new(2, 0, 0) }, data(tunnel(1 << 27)));
        let mut up = Space::NONE;
        up.faces[3] = [FULL_ROW; CELLS];
        let seen = cave_walk(centre(home), &tree, &occ, Some(up)).unwrap().nodes;
        assert!(!seen.contains(&NodeKey { level: 0, index: IVec3::X }));
    }

    /// `docs/cave-lod.md`: the frontier grows from built nodes only, across
    /// the faces the reached spaces touch, two nodes out.
    #[test]
    fn the_cave_frontier_grows_from_built_tunnels() {
        let (split, leaves) = flat(IVec3::splat(-3), IVec3::splat(6));
        let tree = Tree { split: &split, leaves: &leaves };
        let data = |o: Occlusion| CullData { occlusion: o, bounds: None, rock: None };
        let mut occ: HashMap<NodeKey, CullData> = leaves.iter().map(|&k| (k, data(Occlusion::solid()))).collect();
        let home = NodeKey { level: 0, index: IVec3::ZERO };
        occ.insert(home, data(Occlusion::open()));
        // A tunnel along +x: nodes 1 and 2 built, 3 still building.
        let mut space = Space::NONE;
        space.faces[0][30] = 1 << 27;
        space.faces[1][30] = 1 << 27;
        let tunnel = Occlusion { spaces: Arc::from(vec![space]), tops: [0; 16], roofs: [0; 16] };
        for x in 1..=2 {
            occ.insert(NodeKey { level: 0, index: IVec3::new(x, 0, 0) }, data(tunnel.clone()));
        }
        let at = |x: i32, y: i32| NodeKey { level: 0, index: IVec3::new(x, y, 0) };
        occ.remove(&at(3, 0));
        // The culling walk goes through the node building, into the rest
        // of the tunnel; the build walk stops at it.
        occ.insert(at(4, 0), data(tunnel.clone()));
        assert!(cave_walk(centre(home), &tree, &occ, None).unwrap().nodes.contains(&at(4, 0)));
        let built = built_walk(centre(home), &tree, &occ, None).unwrap();
        assert!(!built.nodes.contains(&at(3, 0)) && !built.nodes.contains(&at(4, 0)));
        let frontier = cave_frontier(&built, &occ);
        // Two ahead of the tunnel's last built node, none beside it.
        assert!(frontier.contains(&at(3, 0)) && frontier.contains(&at(4, 0)));
        assert!(!frontier.contains(&at(5, 0)));
        assert!(!frontier.contains(&at(2, 1)) && !frontier.contains(&NodeKey { level: 0, index: IVec3::new(2, 0, 1) }));
        // The open home node touches every face: its neighbours all round.
        assert!(frontier.contains(&at(0, -2)) && frontier.contains(&at(-1, 0)));
        // Once node 3 is built, the walk and the frontier go on.
        occ.insert(at(3, 0), data(tunnel.clone()));
        let built = built_walk(centre(home), &tree, &occ, None).unwrap();
        assert!(built.nodes.contains(&at(4, 0)));
        assert!(cave_frontier(&built, &occ).contains(&at(5, 0)));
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
        let seen = cave_walk(centre(parent.children()[0]), &tree, &HashMap::default(), None).unwrap().nodes;
        assert!(seen.contains(&beside));
    }

    /// Ground at `ground` everywhere, and a ridge of solid rock to `ridge`
    /// across x = 3 (level-0 nodes 60 across): is the far node hidden?
    fn ridge_hides(eye: Vec3, ridge: i32) -> bool {
        let (split, leaves) = flat(IVec3::new(-1, 0, -2), IVec3::new(8, 8, 3));
        let tree = Tree { split: &split, leaves: &leaves };
        let mut data = HashMap::default();
        let far = NodeKey { level: 0, index: IVec3::new(6, 0, 0) };
        for &k in &leaves {
            // Row 0 (y 2..62) solid to 40 everywhere; the ridge's nodes
            // solid up to `ridge`.
            let solid_to = if k.index.x == 3 { ridge } else { 40 };
            let cells = (solid_to - k.min().y).clamp(0, CELLS as i32) as u8;
            let occlusion = Occlusion { tops: [cells; 16], ..Occlusion::uniform(cells as usize == CELLS) };
            // The mesh: the ground's surface, a little either side.
            let bounds = (cells > 0 && (cells as usize) < CELLS)
                .then(|| (Vec3::new(k.min().x as f32, solid_to as f32 - 1.0, k.min().z as f32), Vec3::new(k.max().x as f32, solid_to as f32 + 1.0, k.max().z as f32)));
            data.insert(k, CullData { occlusion, bounds, rock: None });
        }
        horizon_hidden(eye, &tree, &data, EYE_SLACK).contains(&far)
    }

    #[test]
    fn a_ridge_hides_the_valley_behind_it() {
        // Eye on the ground (y 45) west of a ridge to 300: the valley floor
        // past it is hidden.
        let eye = Vec3::new(100.0, 45.0, 30.0);
        assert!(ridge_hides(eye, 300));
        // A low ridge doesn't hide it.
        assert!(!ridge_hides(eye, 42));
        // Nor from high above.
        assert!(!ridge_hides(Vec3::new(100.0, 450.0, 30.0), 300));
    }

    #[test]
    fn hidden_nodes_are_really_hidden() {
        // Brute force: every line of sight from the eye to the hidden node's
        // box passes through solid ground (the same heights as above).
        let eye = Vec3::new(100.0, 45.0, 30.0);
        assert!(ridge_hides(eye, 300));
        let far = NodeKey { level: 0, index: IVec3::new(6, 0, 0) };
        let solid = |p: Vec3| {
            let x = ((p.x - APRON as f32) / STRIDE as f32).floor() as i32;
            p.y < if x == 3 { 300.0 } else { 40.0 }
        };
        let (lo, hi) = (far.min().as_vec3(), Vec3::new(far.max().x as f32, 41.0, far.max().z as f32));
        for i in 0..2000u32 {
            let t = Vec3::new((i % 13) as f32 / 12.0, (i / 13 % 11) as f32 / 10.0, (i / 143) as f32 / 13.0);
            let target = lo + (hi - lo) * t;
            let blocked = (1..400).any(|s| solid(eye + (target - eye) * (s as f32 / 400.0)));
            assert!(blocked, "{target} is in sight");
        }
    }
}
