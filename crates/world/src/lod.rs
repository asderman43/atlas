//! LOD: which chunks to draw at which sampling step, and how to build one.
//!
//! A node at level `L` is a chunk of the usual `CHUNK`³ buffer sampled every
//! `VOXEL · 2^L` world units, so it covers `STRIDE` such steps per axis. Its
//! owned cells start exactly at its nominal origin, so a node's 8 children
//! tile it exactly; at `L = 0` the layout is the dense window's chunk layout.
//! Every box here is in world units. See `docs/design/world-and-lod.md`.

use bevy_math::prelude::*;
use bevy_platform::collections::{HashMap, HashSet};

use std::sync::{Arc, Mutex};

use super::{
    edits::Overlay,
    generator::{Bounds, ColumnCache, WorldGen, DEEP_FLOOR, GROUND_FLOOR},
    nest::Nest,
    terrain::{CHUNK, CHUNK_UNITS, ORIGIN, STRIDE, VOXEL},
};
use atlas_mesh::{
    flying_edges,
    transition::ALL_FACES,
    transition::{plane_axes, Sheet},
    Surface,
};
use atlas_voxel::{VoxelBuffer, APRON};

/// Levels `0..LEVELS`; the top level's nodes are 7680 units across.
pub const LEVELS: u8 = 8;

/// A node splits when the camera is within `SPLIT` times its size of it:
/// about 18–27 px per triangle at 1280–1920 px across. 1.5 drew 9 M
/// triangles in view over forest, more than the laptop GPU draws at
/// 120 fps (`docs/research/frame-pacing.md`).
pub const SPLIT: f32 = 1.0;

/// A split node merges again only beyond `SPLIT × MERGE` its size, so a
/// camera hovering at the threshold doesn't flip it every frame.
pub const MERGE: f32 = 1.25;

/// How far from the camera nodes are drawn, in world units (8 km), unless the
/// player says otherwise: the default of `--view-distance`, and what tests and
/// examples pass to [`select`].
pub const VIEW: f32 = 8000.0;

/// No terrain reaches this high (the great peaks top out near 650), so no
/// node above it is selected.
pub const WORLD_TOP: i32 = 720;

/// A chunk at some level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeKey {
    pub level: u8,
    pub index: IVec3,
}

impl NodeKey {
    /// The window's chunk `c`.
    pub fn chunk(c: UVec3) -> Self {
        NodeKey { level: 0, index: c.as_ivec3() }
    }

    /// World units between buffer samples.
    pub fn step(self) -> i32 {
        VOXEL << self.level
    }

    /// The node of `level` whose owned box holds world place `p`.
    pub fn holding(p: IVec3, level: u8) -> NodeKey {
        NodeKey { level, index: (p - ORIGIN).div_euclid(IVec3::splat(CHUNK_UNITS << level)) }
    }

    /// World units covered per axis.
    pub fn size(self) -> i32 {
        STRIDE as i32 * self.step()
    }

    /// The owned box's low corner: its first owned sample.
    pub fn min(self) -> IVec3 {
        self.index * self.size() + ORIGIN
    }

    /// The owned box's high corner: one past what it owns.
    pub fn max(self) -> IVec3 {
        self.min() + self.size()
    }

    /// World position of buffer sample 0.
    pub fn sample_origin(self) -> IVec3 {
        self.min() - APRON as i32 * self.step()
    }

    /// A point of the node's mesh, built in buffer-local cells, in the world:
    /// moved to [`sample_origin`](Self::sample_origin), scaled by the step.
    pub fn to_world(self, local: Vec3) -> Vec3 {
        self.sample_origin().as_vec3() + local * self.step() as f32
    }

    pub fn children(self) -> [NodeKey; 8] {
        std::array::from_fn(|i| NodeKey {
            level: self.level - 1,
            index: self.index * 2 + IVec3::new(i as i32 & 1, i as i32 >> 1 & 1, i as i32 >> 2 & 1),
        })
    }

    /// Whether `other` is this node or inside it.
    pub fn contains(self, other: NodeKey) -> bool {
        other.level <= self.level && other.index >> (self.level - other.level) as i32 == self.index
    }

    /// Whether the two cover any space in common: one contains the other.
    pub fn overlaps(self, other: NodeKey) -> bool {
        self.contains(other) || other.contains(self)
    }

    /// Every level-0 node whose buffer, apron included, holds a sample in
    /// the world box `min..=max`: the chunks an edit there remeshes.
    pub fn level_zero_reading(min: IVec3, max: IVec3) -> Vec<NodeKey> {
        let side = CHUNK_UNITS;
        // Buffer sample 0 of chunk 0, and from a buffer's first sample to its last.
        let (first, last) = (ORIGIN - APRON as i32 * VOXEL, (CHUNK as i32 - 1) * VOXEL);
        let lo = (min - first - last).map(|v| v.div_euclid(side) + (v.rem_euclid(side) != 0) as i32);
        let hi = (max - first).map(|v| v.div_euclid(side));
        let mut out = Vec::new();
        for z in lo.z..=hi.z {
            for y in lo.y..=hi.y {
                for x in lo.x..=hi.x {
                    out.push(NodeKey { level: 0, index: IVec3::new(x, y, z) });
                }
            }
        }
        out
    }

    /// Distance from `p` to the node's box.
    pub fn distance(self, p: Vec3) -> f32 {
        let (lo, hi) = (self.min().as_vec3(), self.max().as_vec3());
        (lo - p).max(p - hi).max(Vec3::ZERO).length()
    }
}

/// The dense window: level-0 chunks `origin..origin + chunks`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub chunks: UVec3,
    /// World chunk of the window's first chunk.
    pub origin: IVec3,
}

impl Window {
    /// A window at the world origin.
    pub fn at_origin(chunks: UVec3) -> Self {
        Window { chunks, origin: IVec3::ZERO }
    }

    /// The owned box's low corner, in the world.
    pub fn min(self) -> IVec3 {
        self.origin * CHUNK_UNITS + ORIGIN
    }

    /// The owned box's high corner: one past what it owns.
    pub fn max(self) -> IVec3 {
        self.min() + self.chunks.as_ivec3() * CHUNK_UNITS
    }

    /// The window's local chunk of a level-0 node it owns.
    pub fn local(self, key: NodeKey) -> UVec3 {
        (key.index - self.origin).as_uvec3()
    }

    /// Whether the node's box meets the window's.
    pub fn touches(self, key: NodeKey) -> bool {
        key.min().cmplt(self.max()).all() && key.max().cmpgt(self.min()).all()
    }

    /// Whether the node is one of the window's own chunks.
    pub fn owns(self, key: NodeKey) -> bool {
        let l = key.index - self.origin;
        key.level == 0 && l.cmpge(IVec3::ZERO).all() && l.cmplt(self.chunks.as_ivec3()).all()
    }

    /// The middle of the owned box, in world units (x, z).
    pub fn centre(self) -> Vec2 {
        (self.min() + self.max()).xz().as_vec2() * 0.5
    }

    /// Where the window goes for a camera looking at `focus`, or `None` to
    /// stay.
    ///
    /// Sideways: while the focus is within [`FOLLOW`] of its centre (per
    /// axis) it stays; past that it moves by whole chunks to centre on it.
    /// Up and down it moves between bands as tall as itself (origin y a
    /// multiple of its height in chunks, never below the band holding
    /// [`DEEP_FLOOR`], where the deepest caves end), once the focus is
    /// [`BAND_MARGIN`] past its band: bands never overlap. With `surface`,
    /// the height of the ground over the focus's column, a focus in the
    /// band holding that surface takes it without the margin: climbing out
    /// of a hole dug just under a band's floor, the ground round it is the
    /// window's again at once. (Going down still waits for the margin, so
    /// the band can't flicker.)
    pub fn follow(self, focus: Vec3, surface: Option<f32>) -> Option<Window> {
        let mut origin = self.origin;
        if (focus.xz() - self.centre()).abs().max_element() > FOLLOW {
            let half = self.chunks.xz().as_vec2() * CHUNK_UNITS as f32 * 0.5;
            let o = ((focus.xz() - ORIGIN as f32 - half) / CHUNK_UNITS as f32).round().as_ivec2();
            origin = IVec3::new(o.x, origin.y, o.y);
        }
        let band = (self.chunks.y as i32 * CHUNK_UNITS) as f32;
        let (lo, hi) = (self.min().y as f32, self.max().y as f32);
        let lowest = ((DEEP_FLOOR - ORIGIN as f32) / band).floor() as i32;
        let band_of = |y: f32| (((y - ORIGIN as f32) / band).floor() as i32).max(lowest);
        let k = band_of(focus.y);
        let at_surface = surface.is_some_and(|s| band_of(s) == k);
        if at_surface || focus.y > hi + BAND_MARGIN || (focus.y < lo - BAND_MARGIN && origin.y > lowest * self.chunks.y as i32) {
            origin.y = k * self.chunks.y as i32;
        }
        (origin != self.origin).then_some(Window { origin, ..self })
    }

    /// The faces of a node that a node of another level may stand across:
    /// all of them outside the window, only those on the window's border for
    /// its own chunks (inside, neighbours are of one level and meet exactly).
    pub fn seam_faces(self, key: NodeKey) -> u8 {
        if !self.owns(key) {
            return ALL_FACES;
        }
        let last = self.chunks.as_ivec3() - 1;
        let l = key.index - self.origin;
        let mut faces = 0;
        for axis in 0..3 {
            if l[axis] == 0 {
                faces |= 1 << (axis * 2);
            }
            if l[axis] == last[axis] {
                faces |= 1 << (axis * 2 + 1);
            }
        }
        faces
    }
}

/// How far, in world units, the camera's focus may go above or below the
/// window's band before it changes band.
pub const BAND_MARGIN: f32 = 16.0;

/// How far, in world units per axis, the camera's focus may stray from the
/// window's centre before the window moves: 1.5 chunks, so a move is at
/// least two chunks and the focus keeps 60 units of edit room on every
/// side.
pub const FOLLOW: f32 = 90.0;

/// The nodes to draw: leaves of the split tree. `split` is the tree's inner
/// nodes, fed back next time for hysteresis.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub leaves: Vec<NodeKey>,
    pub split: HashSet<NodeKey>,
}

/// Selects the nodes to draw around `camera`, none farther than `view`
/// world units (but the window's). Nodes touching the window
/// always split down to level 0. Leaves sharing a face are at most one
/// level apart ([`balance`]).
pub fn select(camera: Vec3, window: Window, view: f32, previous: &HashSet<NodeKey>) -> Selection {
    let top = LEVELS - 1;
    let size = CHUNK_UNITS << top;
    let lo = ((camera.xz() - view) / size as f32).floor().as_ivec2();
    let hi = ((camera.xz() + view) / size as f32).floor().as_ivec2();
    let mut out = Selection::default();
    let mut roots: Vec<IVec2> = (lo.y..=hi.y).flat_map(|z| (lo.x..=hi.x).map(move |x| IVec2::new(x, z))).collect();
    // The window is always drawn, however far the camera goes.
    let (wlo, whi) = (window.min().xz().div_euclid(IVec2::splat(size)), (window.max() - 1).xz().div_euclid(IVec2::splat(size)));
    for z in wlo.y..=whi.y {
        for x in wlo.x..=whi.x {
            if !roots.contains(&IVec2::new(x, z)) {
                roots.push(IVec2::new(x, z));
            }
        }
    }
    // Two rows of roots: y index 0 owns from 2 up, -1 the 7680
    // below. With row 0 alone nothing under y = 2 was ever drawn beyond the
    // window (the seabed, anything dug or carved deeper). Solid rock below
    // the surface costs nothing: the bounds cache knows it is uniform.
    for r in roots {
        for y in [-1, 0] {
            visit(NodeKey { level: top, index: IVec3::new(r.x, y, r.y) }, camera, window, view, previous, &mut out);
        }
    }
    balance(&mut out, camera, window, view);
    out
}

/// Whether a node is drawn at all: in view and under [`WORLD_TOP`], or
/// touching the window.
fn in_view(key: NodeKey, camera: Vec3, window: Window, view: f32) -> bool {
    (key.distance(camera) <= view && key.min().y < WORLD_TOP) || window.touches(key)
}

fn visit(key: NodeKey, camera: Vec3, window: Window, view: f32, previous: &HashSet<NodeKey>, out: &mut Selection) {
    if !in_view(key, camera, window, view) {
        return;
    }
    let d = key.distance(camera);
    let reach = SPLIT * key.size() as f32 * if previous.contains(&key) { MERGE } else { 1.0 };
    if key.level > 0 && (d < reach || window.touches(key)) {
        out.split.insert(key);
        for child in key.children() {
            visit(child, camera, window, view, previous, out);
        }
    } else {
        out.leaves.push(key);
    }
}

/// Splits leaves until no two sharing a face are more than one level
/// apart, as transition cells need (they join a node to one a level finer
/// across a face). Splitting by distance alone keeps to that round a camera
/// near the window, but not by the window's forced splits when the camera
/// is far from it, nor always with the merge hysteresis: a level-0 node
/// could meet a level-2 or 3 one. (Edges and corners too would add 13 %
/// coarse nodes round the window.)
///
/// Every split node's 6 face neighbours of its own level must be in the
/// tree (split, or a leaf); where one is inside a coarser leaf, that leaf
/// is split down to it, and the nodes split so are checked in turn. Regions
/// with nothing drawn (out of view, over [`WORLD_TOP`]) stay so.
fn balance(out: &mut Selection, camera: Vec3, window: Window, view: f32) {
    let mut leaves: HashSet<NodeKey> = out.leaves.drain(..).collect();
    let mut work: Vec<NodeKey> = out.split.iter().copied().collect();
    while let Some(node) = work.pop() {
        for n in face_neighbours(node) {
            if out.split.contains(&n) || leaves.contains(&n) {
                continue;
            }
            // The leaf over `n`, if a coarser one is (none: nothing drawn
            // there, or finer leaves already).
            let Some(mut leaf) = (n.level + 1..LEVELS).map(|l| ancestor(n, l)).find(|a| leaves.contains(a)) else {
                continue;
            };
            while leaf.level > n.level {
                leaves.remove(&leaf);
                out.split.insert(leaf);
                work.push(leaf);
                leaves.extend(leaf.children().into_iter().filter(|c| in_view(*c, camera, window, view)));
                leaf = ancestor(n, leaf.level - 1);
                if !leaves.contains(&leaf) {
                    break;
                }
            }
        }
    }
    out.leaves = leaves.into_iter().collect();
    out.leaves.sort_unstable_by_key(|k| (k.level, k.index.to_array()));
}

/// The node at `level` holding `key` (`level` at least `key.level`).
pub fn ancestor(key: NodeKey, level: u8) -> NodeKey {
    NodeKey { level, index: key.index >> (level - key.level) as i32 }
}

/// The 6 nodes of `key`'s level across its faces.
fn face_neighbours(key: NodeKey) -> impl Iterator<Item = NodeKey> {
    [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z].into_iter().map(move |d| NodeKey { level: key.level, index: key.index + d })
}

/// Whether a node's owned cells all lie under every generated surface
/// ([`GROUND_FLOOR`]): every sample there is solid (the distance to the
/// surface above is positive at any step), so it has no triangles and is
/// known without generating anything (edits aside). The whole row of roots
/// under the surface row is.
pub fn below_ground(key: NodeKey) -> bool {
    key.max().y as f32 <= GROUND_FLOOR
}

/// Column bounds by footprint (level, x and z index): see [`Bounds`]; and
/// the recent footprints' columns themselves, which the rest of a stack
/// fills from ([`ColumnCache`]).
#[derive(Clone, Default)]
pub struct BoundsCache {
    bounds: Arc<Mutex<HashMap<(u8, IVec2), Bounds>>>,
    columns: ColumnCache,
}

impl BoundsCache {
    /// Footprints kept before the cache starts over: a few MB.
    const LIMIT: usize = 200_000;

    fn get(&self, key: NodeKey) -> Option<Bounds> {
        self.bounds.lock().ok()?.get(&(key.level, key.index.xz())).copied()
    }

    fn put(&self, key: NodeKey, bounds: Bounds) {
        if let Ok(mut map) = self.bounds.lock() {
            if map.len() >= Self::LIMIT {
                map.clear();
            }
            map.insert((key.level, key.index.xz()), bounds);
        }
    }

    /// The lowest generated surface over a node's footprint, if known.
    pub fn lowest_ground(&self, key: NodeKey) -> Option<f32> {
        self.get(key).map(|b| b.min)
    }

    /// Whether a node is known to be all rock (`Some(true)`) or all air
    /// (`Some(false)`), from its footprint's bounds; edits aside.
    pub fn known_uniform(&self, key: NodeKey) -> Option<bool> {
        if below_ground(key) {
            return Some(true);
        }
        self.get(key)?.uniform(key.sample_origin().y, CHUNK)
    }

    /// Whether a node beyond the window is known, from its footprint's
    /// bounds, to have no surface.
    pub fn known_empty(&self, key: NodeKey) -> bool {
        below_ground(key) || self.get(key).is_some_and(|b| b.uniform(key.sample_origin().y, CHUNK).is_some())
    }
}

/// A node's buffer from the generator, with the saved chunks and edits laid
/// over it (`Overlay::lay_over_step`: coarse nodes take only saved chunks
/// holding edits); `None` if it is all one side of the surface.
pub fn node_buffer(key: NodeKey, gen: &WorldGen, edits: &Overlay, cache: &BoundsCache) -> Option<VoxelBuffer> {
    let edited = !edits.is_empty();
    if !edited && cache.known_empty(key) {
        return None;
    }
    let o = key.sample_origin();
    let step = key.step();
    let columns = cache.columns.columns(gen, o.xz(), step, [CHUNK, CHUNK]);
    cache.put(key, columns.bounds());
    if !edited && WorldGen::uniform(&columns, o.y, CHUNK).is_some() {
        return None;
    }
    let mut samples = gen.fill(&columns, o.y, CHUNK);
    if edits.lays(step) {
        edits.lay_over_step(&mut samples, o, CHUNK, step);
    }
    Some(VoxelBuffer::from_samples(samples, CHUNK))
}

/// The samples the node a level coarser than `key` has on `key`'s face
/// `face` (`-x, +x, -y, +y, -z, +z`), over `key`'s owned face: on every
/// other sample of `key`'s, 31 a side. A transition patch
/// (`atlas_mesh::transition`) needs them; generated at the coarse step, the
/// edits laid on as that node lays them (`edits`: `key`'s, which reach its
/// faces), so they are that node's buffer's samples there
/// (`coarse_faces_are_the_coarse_nodes_samples`).
pub fn coarse_face(key: NodeKey, face: usize, gen: &WorldGen, edits: &Overlay) -> Sheet {
    coarse_face_cached(key, face, gen, edits, &BoundsCache::default())
}

/// [`coarse_face`], its columns among those `cache` holds of `key` or makes for it.
pub fn coarse_face_cached(key: NodeKey, face: usize, gen: &WorldGen, edits: &Overlay, cache: &BoundsCache) -> Sheet {
    let (axis, [u, v]) = (face / 2, plane_axes(face / 2));
    let n = STRIDE / 2 + 1;
    let (step, coarse) = (key.step(), key.step() * 2);
    // The block's first sample, in `key`'s buffer: on the face's plane, at
    // the owned face's corner.
    let mut first = IVec3::splat(APRON as i32);
    first[axis] = if face % 2 == 0 { APRON as i32 } else { (CHUNK - APRON) as i32 };
    let origin = key.sample_origin() + first * step;
    let mut dims = [n; 3];
    dims[axis] = 1;
    let columns = cache.columns.columns(gen, key.sample_origin().xz(), step, [CHUNK, CHUNK]).on_face(face).expect("a node's columns have its faces'");
    let mut block = gen.fill(&columns, origin.y, dims[1]);
    if edits.lays(coarse) {
        edits.lay_over_block(&mut block, origin, dims, coarse);
    }
    let mut samples = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            let mut p = [0usize; 3];
            p[u] = i;
            p[v] = j;
            samples.push(block[p[0] + dims[0] * (p[1] + dims[1] * p[2])]);
        }
    }
    Sheet { n, samples }
}

/// Meshes a node's buffer; `None` if nothing shows.
pub fn node_surface(buffer: &VoxelBuffer) -> Option<Surface> {
    let surface = flying_edges::mesh_chunk(buffer);
    (!surface.is_empty()).then_some(surface)
}

/// The swap rule, so the view never has holes or doubled terrain:
///
/// - an old node (no longer wanted) is retired once every wanted node
///   overlapping it is built;
/// - a wanted node is shown once no old node overlapping it remains.
///
/// Returns the old nodes to retire, and for each wanted built node whether
/// it shows.
pub fn swap<R>(wanted: &HashSet<NodeKey>, resident: &HashMap<NodeKey, R>) -> (Vec<NodeKey>, Vec<(NodeKey, bool)>) {
    let missing: Nest = wanted.iter().filter(|w| !resident.contains_key(*w)).copied().collect();
    let (staying, retire): (Vec<NodeKey>, Vec<NodeKey>) = resident.keys().filter(|k| !wanted.contains(*k)).copied().partition(|o| missing.meets(*o));
    let staying: Nest = staying.into_iter().collect();
    let shown = resident
        .keys()
        .filter(|k| wanted.contains(*k))
        .map(|&k| (k, !staying.meets(k)))
        .collect();
    (retire, shown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_voxel::Sample;

    use crate::{edits::EditStore, generator::WINDOW_CHUNKS, terrain::Terrain};

    const WINDOW: Window = Window { chunks: WINDOW_CHUNKS, origin: IVec3::ZERO };

    #[test]
    fn level_zero_is_the_window_layout() {
        for c in [UVec3::ZERO, UVec3::new(3, 1, 2)] {
            assert_eq!(NodeKey::chunk(c).sample_origin().as_vec3(), Terrain::chunk_origin(c));
        }
    }

    /// A chunk's world box doesn't depend on how many samples it has; every
    /// sample of every level lies on the level-0 lattice, and boxes tile.
    #[test]
    fn boxes_tile_and_keep_their_place_in_the_world() {
        for level in 0..LEVELS {
            let key = NodeKey { level, index: IVec3::new(-3, 0, 2) };
            assert_eq!((key.min(), key.size()), (key.index * (60 << level) + 2, 60 << level));
            assert_eq!(key.sample_origin().rem_euclid(IVec3::splat(VOXEL)), IVec3::ZERO);
            assert_eq!(key.sample_origin() + APRON as i32 * key.step(), key.min());
            assert_eq!(key.sample_origin() + (CHUNK - APRON) as i32 * key.step(), key.max());
            assert_eq!(NodeKey::holding(key.min(), level), key);
            assert_eq!(NodeKey::holding(key.max() - 1, level), key);
            assert_eq!(NodeKey::holding(key.max(), level).index, key.index + 1);
        }
        let terrain = Terrain::new_at(WINDOW_CHUNKS, IVec3::new(-2, 1, 3));
        let window = Window { chunks: WINDOW_CHUNKS, origin: terrain.origin_chunk() };
        assert_eq!(terrain.world_of(IVec3::splat(APRON as i32)), window.min());
        let end = IVec3::from_array(terrain.dims().map(|d| (d - APRON) as i32));
        assert_eq!(terrain.world_of(end), window.max());
    }

    #[test]
    fn edits_remesh_the_chunks_that_read_them() {
        let terrain = Terrain::new(WINDOW_CHUNKS);
        for (min, max) in [(IVec3::new(0, 0, 0), IVec3::new(5, 5, 5)), (IVec3::new(100, 59, 61), IVec3::new(121, 64, 64))] {
            let mut want: Vec<UVec3> = terrain.chunks_containing(min, max);
            want.sort_by_key(|c| c.to_array());
            let (lo, hi) = terrain.world_box(min, max);
            let mut got: Vec<UVec3> = NodeKey::level_zero_reading(lo, hi)
                .into_iter()
                .filter(|k| k.index.cmpge(IVec3::ZERO).all() && k.index.cmplt(WINDOW_CHUNKS.as_ivec3()).all())
                .map(|k| k.index.as_uvec3())
                .collect();
            got.sort_by_key(|c| c.to_array());
            assert_eq!(got, want);
        }
        // Beside the window too.
        assert!(NodeKey::level_zero_reading(IVec3::ZERO, IVec3::ONE).contains(&NodeKey { level: 0, index: IVec3::new(-1, -1, -1) }));
    }

    #[test]
    fn children_tile_their_parent() {
        for key in [NodeKey { level: 3, index: IVec3::new(-2, 0, 5) }, NodeKey { level: 1, index: IVec3::new(0, 1, -1) }] {
            let kids = key.children();
            let lo = kids.iter().map(|k| k.min()).reduce(|a, b| a.min(b)).unwrap();
            let hi = kids.iter().map(|k| k.max()).reduce(|a, b| a.max(b)).unwrap();
            assert_eq!((lo, hi), (key.min(), key.max()));
            let volume: i64 = kids.iter().map(|k| (k.size() as i64).pow(3)).sum();
            assert_eq!(volume, (key.size() as i64).pow(3));
            for k in kids {
                assert!(key.contains(k) && !k.contains(key) && k.overlaps(key));
            }
            assert!(!kids[0].overlaps(kids[1]));
        }
    }

    #[test]
    fn coarse_faces_are_the_coarse_nodes_samples() {
        use crate::edits::EditStore;
        use atlas_voxel::{Material, Sample};
        let gen = WorldGen::default();
        for key in [NodeKey { level: 0, index: IVec3::new(-13, 0, -4) }, NodeKey { level: 1, index: IVec3::new(2, 0, -3) }] {
            // An edit on the +x face's plane, on the coarse lattice.
            let mut store = EditStore::default();
            let on_face = key.max() * IVec3::X + (key.min() + key.step() * 2 * 7) * IVec3::new(0, 1, 1);
            store.set(on_face, Sample::new(250, Material::Gravel));
            let reach = |k: NodeKey| store.overlay(k.sample_origin(), k.sample_origin() + CHUNK as i32 * k.step());
            for face in 0..6 {
                let sheet = coarse_face(key, face, &gen, &reach(key));
                let mut across = key.index;
                across[face / 2] += if face % 2 == 0 { -1 } else { 1 };
                let coarse = NodeKey { level: key.level + 1, index: across >> 1 };
                let buffer = node_buffer(coarse, &gen, &reach(coarse), &BoundsCache::default());
                let (axis, [u, v]) = (face / 2, plane_axes(face / 2));
                let mut plane = key.min()[axis];
                if face % 2 == 1 {
                    plane = key.max()[axis];
                }
                let mut checked = 0;
                for j in 0..sheet.n {
                    for i in 0..sheet.n {
                        let mut w = IVec3::ZERO;
                        w[axis] = plane;
                        w[u] = key.min()[u] + 2 * key.step() * i as i32;
                        w[v] = key.min()[v] + 2 * key.step() * j as i32;
                        let l = (w - coarse.sample_origin()) / coarse.step();
                        assert_eq!((w - coarse.sample_origin()) % coarse.step(), IVec3::ZERO, "on the coarse lattice");
                        let got = sheet.get(i, j);
                        match &buffer {
                            Some(b) => assert_eq!(got, b.get(l.x as usize, l.y as usize, l.z as usize), "{key:?} face {face} at {w}"),
                            // Uniform: all one side.
                            None => assert_eq!(got.is_solid(), sheet.get(0, 0).is_solid()),
                        }
                        checked += 1;
                    }
                }
                assert_eq!(checked, (STRIDE / 2 + 1).pow(2));
            }
        }
    }

    /// Leaves sharing a face are at most a level apart.
    fn assert_balanced(selection: &Selection, what: &str) {
        let leaves: HashSet<NodeKey> = selection.leaves.iter().copied().collect();
        for &leaf in &leaves {
            for n in face_neighbours(leaf) {
                if let Some(coarse) = (n.level + 1..LEVELS).map(|l| ancestor(n, l)).find(|a| leaves.contains(a)) {
                    assert!(coarse.level <= leaf.level + 1, "{what}: {leaf:?} touches {coarse:?}");
                }
            }
        }
    }

    #[test]
    fn leaves_sharing_a_face_are_at_most_a_level_apart() {
        let centre = WINDOW.centre();
        let mid = (WINDOW.min().y + WINDOW.max().y) as f32 * 0.5;
        // Round the window (where its forced splits meet the distance
        // rule), and far from it.
        for dx in [-90.0, -45.0, 0.0, 45.0, 90.0] {
            for dz in [-90.0, 0.0, 90.0] {
                for dy in [-60.0, 0.0, 80.0] {
                    let camera = Vec3::new(centre.x + dx, mid + dy, centre.y + dz);
                    assert_balanced(&select(camera, WINDOW, VIEW, &HashSet::default()), &format!("camera {camera}"));
                }
            }
        }
        for far in [Vec3::new(700.0, 60.0, 0.0), Vec3::new(-300.0, 400.0, 900.0)] {
            assert_balanced(&select(Vec3::new(centre.x, mid, centre.y) + far, WINDOW, VIEW, &HashSet::default()), &format!("far {far}"));
        }
        // A moving camera, with the merge hysteresis.
        let mut split = HashSet::default();
        for i in 0..200 {
            let t = i as f32;
            let camera = Vec3::new(centre.x + 6.0 * t, mid + 40.0 * (t * 0.05).sin(), centre.y - 3.0 * t);
            let s = select(camera, WINDOW, VIEW, &split);
            assert_balanced(&s, &format!("step {i}"));
            split = s.split;
        }
    }

    fn check(selection: &Selection, camera: Vec3) {
        // Leaves never overlap.
        let mut sorted = selection.leaves.clone();
        sorted.sort_by_key(|k| std::cmp::Reverse(k.level));
        for (i, a) in sorted.iter().enumerate() {
            for b in &sorted[i + 1..] {
                assert!(!a.overlaps(*b), "{a:?} overlaps {b:?}");
            }
        }
        // The window is always at full detail.
        for z in 0..WINDOW_CHUNKS.z {
            for y in 0..WINDOW_CHUNKS.y {
                for x in 0..WINDOW_CHUNKS.x {
                    assert!(selection.leaves.contains(&NodeKey::chunk(UVec3::new(x, y, z))));
                }
            }
        }
        // Detail falls off with distance.
        for k in &selection.leaves {
            if k.level > 0 && !WINDOW.touches(*k) {
                assert!(k.distance(camera) >= SPLIT * k.size() as f32, "{k:?} too coarse at {}", k.distance(camera));
            }
        }
    }

    #[test]
    fn selection_tiles_space_and_keeps_the_window() {
        for camera in [Vec3::new(120.0, 60.0, 120.0), Vec3::new(-900.0, 300.0, 1500.0), Vec3::new(5000.0, 80.0, 0.0)] {
            let s = select(camera, WINDOW, VIEW, &HashSet::default());
            check(&s, camera);
            // Two rows of roots: about half the leaves are solid rock below
            // the surface, known uniform and never built.
            assert!(s.leaves.len() < 1600, "{} leaves", s.leaves.len());
        }
        // Near the camera, level 0.
        let camera = Vec3::new(-700.0, 40.0, 900.0);
        let s = select(camera, WINDOW, VIEW, &HashSet::default());
        assert!(s.leaves.iter().any(|k| k.level == 0 && k.distance(camera) == 0.0));
        assert!(s.leaves.iter().any(|k| k.level >= 4));
    }

    /// The view distance only says where the drawing ends: within it, all is there, and a
    /// longer one changes nothing nearer.
    #[test]
    fn a_longer_view_only_adds_farther_nodes() {
        const NEAR: f32 = 5000.0;
        for camera in [Vec3::new(120.0, 60.0, 120.0), Vec3::new(-900.0, 300.0, 1500.0), Vec3::new(5000.0, 80.0, 0.0)] {
            let near = select(camera, WINDOW, NEAR, &HashSet::default());
            let near_set: HashSet<NodeKey> = near.leaves.iter().copied().collect();
            for view in [2000.0, NEAR, VIEW, 12_000.0, 24_000.0] {
                let s = select(camera, WINDOW, view, &HashSet::default());
                for k in &s.leaves {
                    assert!(WINDOW.touches(*k) || (k.distance(camera) <= view && k.min().y < WORLD_TOP), "view {view}: {k:?} at {} from {camera}", k.distance(camera));
                }
                // Every top node in reach has something drawn in it. The rim is `ORIGIN` short:
                // the roots are counted from 0 and start at `ORIGIN`.
                let rim = ORIGIN as f32;
                let top = LEVELS - 1;
                let size = CHUNK_UNITS << top;
                let reach = (view / size as f32) as i32 + 2;
                let centre = NodeKey::holding(camera.as_ivec3(), top).index;
                for z in -reach..=reach {
                    for x in -reach..=reach {
                        let root = NodeKey { level: top, index: IVec3::new(centre.x + x, 0, centre.z + z) };
                        assert!(root.distance(camera) >= view - rim || s.leaves.iter().any(|k| root.contains(*k)), "view {view}: nothing in {root:?}");
                    }
                }
                let both = |k: &NodeKey| WINDOW.touches(*k) || k.distance(camera) < view.min(NEAR) - rim;
                let within: HashSet<NodeKey> = s.leaves.iter().copied().filter(both).collect();
                let want: HashSet<NodeKey> = near_set.iter().copied().filter(both).collect();
                assert_eq!(within, want, "view {view} from {camera}");
            }
        }
    }

    /// The coarsest level is only for what is farther than its own size, and there it is used.
    #[test]
    fn the_top_level_starts_past_its_own_size() {
        for camera in [Vec3::new(120.0, 60.0, 120.0), Vec3::new(-900.0, 300.0, 1500.0), Vec3::new(5000.0, 80.0, 0.0)] {
            let s = select(camera, WINDOW, 24_000.0, &HashSet::default());
            check(&s, camera);
            assert_balanced(&s, &format!("from {camera}"));
            let top = s.leaves.iter().filter(|k| k.level == LEVELS - 1).count();
            assert!(top > 8, "{top} chunks of the top level from {camera}");
        }
    }

    #[test]
    fn hysteresis_keeps_a_split_just_past_the_threshold() {
        let camera = Vec3::new(-2000.0, 50.0, 300.0);
        let first = select(camera, WINDOW, VIEW, &HashSet::default());
        // A node split by distance (not by the window, nor by `balance`, which has no hysteresis).
        let by_distance = |k: &&NodeKey| k.distance(camera) < SPLIT * k.size() as f32;
        let key = *first.split.iter().filter(by_distance).find(|k| k.level == 3 && !WINDOW.touches(**k)).unwrap();
        // Move the camera to just past where it would merge without hysteresis.
        let c = (key.min() + key.max()).as_vec3() * 0.5;
        let reach = SPLIT * key.size() as f32;
        let away = Vec3::new(-1.0, 0.0, 0.0);
        let mut camera = c + away * (key.size() as f32 * 0.5 + reach * 1.1);
        camera.y = c.y;
        assert!(key.distance(camera) > reach);
        assert!(select(camera, WINDOW, VIEW, &first.split).split.contains(&key));
        assert!(!select(camera, WINDOW, VIEW, &HashSet::default()).split.contains(&key));
    }

    #[test]
    fn a_chunk_beside_the_window_sees_its_edits() {
        let gen = WorldGen::default();
        let mut terrain = Terrain::new(WINDOW_CHUNKS);
        gen.generate(&mut terrain);
        // Carve something the generator doesn't know about, and record it.
        for z in 0..6 {
            for y in 20..40 {
                for x in 0..6 {
                    terrain.set(x, y, z, Sample::AIR);
                }
            }
        }
        let mut store = EditStore::default();
        store.record(&terrain, IVec3::new(0, 20, 0), IVec3::new(5, 39, 5));
        let key = NodeKey { level: 0, index: IVec3::new(-1, 0, 0) };
        assert!(!WINDOW.owns(key));
        let lo = key.sample_origin();
        let buffer = node_buffer(key, &gen, &store.overlay(lo, lo + CHUNK as i32 * VOXEL), &BoundsCache::default()).unwrap();
        // Buffer x from STRIDE on is the window's first (carved) samples.
        for y in 0..CHUNK {
            for z in 0..CHUNK {
                for x in STRIDE..CHUNK {
                    let w = terrain.sample_of(key.sample_origin() + IVec3::new(x as i32, y as i32, z as i32) * VOXEL);
                    assert_eq!(buffer.get(x, y, z), terrain.get(w.x as usize, w.y as usize, w.z as usize));
                }
            }
        }
        // And a window chunk's buffer from the generator alone equals the
        // dense one where nothing was edited.
        let key = NodeKey::chunk(UVec3::new(2, 0, 2));
        assert_eq!(node_buffer(key, &gen, &Overlay::default(), &BoundsCache::default()).unwrap().samples(), terrain.chunk_buffer(UVec3::new(2, 0, 2)).samples());
    }

    #[test]
    fn a_moved_window_is_selected_and_owned() {
        let window = Window { chunks: WINDOW_CHUNKS, origin: IVec3::new(-30, 0, 12) };
        let camera = Vec3::new(5000.0, 80.0, 0.0);
        let s = select(camera, window, VIEW, &HashSet::default());
        for z in 0..WINDOW_CHUNKS.z as i32 {
            for y in 0..WINDOW_CHUNKS.y as i32 {
                for x in 0..WINDOW_CHUNKS.x as i32 {
                    let key = NodeKey { level: 0, index: window.origin + IVec3::new(x, y, z) };
                    assert!(s.leaves.contains(&key) && window.owns(key));
                }
            }
        }
        assert_eq!(window.local(NodeKey { level: 0, index: IVec3::new(-29, 1, 15) }), UVec3::new(1, 1, 3));
        assert_eq!(window.seam_faces(NodeKey { level: 0, index: window.origin }), 0b01_0101);
    }

    #[test]
    fn the_cache_knows_the_sky_is_empty() {
        let gen = WorldGen::default();
        let cache = BoundsCache::default();
        let ground = NodeKey { level: 0, index: IVec3::new(-8, 0, 10) };
        let sky = NodeKey { level: 0, index: IVec3::new(-8, 6, 10) };
        assert!(!cache.known_empty(sky));
        assert!(node_buffer(ground, &gen, &Overlay::default(), &cache).is_some());
        assert!(cache.known_empty(sky) && !cache.known_empty(ground));
        assert!(node_buffer(sky, &gen, &Overlay::default(), &cache).is_none());
    }

    /// Where nodes of different levels meet, the finer ones' transition
    /// patches leave no crack: rays from the camera at terrain points by the
    /// nodes' shared faces all hit some triangle. On a mountainside below a
    /// high window, where a level-1 node meets level-0 ones along a slope
    /// crossing a horizontal face.
    #[test]
    fn patches_close_the_seams_between_levels() {
        use atlas_mesh::transition::add_patch;
        let gen = WorldGen::default();
        let window = Window { chunks: WINDOW_CHUNKS, origin: IVec3::new(-11, 4, -16) };
        let camera = Vec3::new(-505.0, 300.0, -815.0);
        let mut s = select(camera, window, VIEW, &HashSet::default());
        s = select(camera, window, VIEW, &s.split);
        let (lo, hi) = (Vec3::new(-625.0, 100.0, -870.0), Vec3::new(-590.0, 140.0, -835.0));
        let cache = BoundsCache::default();
        let edits = EditStore::default();
        let mut tris = Vec::new();
        let mut levels: HashSet<u8> = HashSet::default();
        let mut patches = 0;
        for k in &s.leaves {
            if k.distance((lo + hi) * 0.5) > 40.0 {
                continue;
            }
            let o = k.sample_origin();
            let overlay = edits.overlay(o, o + CHUNK as i32 * k.step());
            let Some(buffer) = node_buffer(*k, &gen, &overlay, &cache) else { continue };
            let mut surface = node_surface(&buffer).unwrap_or_default();
            for (i, n) in face_neighbours(*k).enumerate() {
                // `face_neighbours` goes +x, -x, ...; faces -x, +x, ...
                let face = i ^ 1;
                if s.leaves.contains(&ancestor(n, k.level + 1)) {
                    patches += add_patch(&mut surface, &buffer, face, &coarse_face(*k, face, &gen, &overlay));
                }
            }
            levels.insert(k.level);
            for tri in surface.indices.as_chunks::<3>().0 {
                tris.push(tri.map(|i| k.to_world(surface.positions[i as usize])));
            }
        }
        assert!(levels.len() > 1 && patches > 0, "the seam joins levels {levels:?}, {patches} patch triangles");
        // Möller–Trumbore, either side.
        let hits = |d: Vec3| {
            tris.iter().any(|[a, b, c]| {
                let (e1, e2) = (*b - *a, *c - *a);
                let p = d.cross(e2);
                let det = e1.dot(p);
                if det.abs() < 1e-9 {
                    return false;
                }
                let s = camera - *a;
                let u = s.dot(p) / det;
                let q = s.cross(e1);
                let v = d.dot(q) / det;
                // A hair of tolerance: two meshes' shared edge is the same
                // line, but a ray along it can round out of both.
                const E: f32 = 1e-4;
                u >= -E && v >= -E && u + v <= 1.0 + E && e2.dot(q) / det > 0.0
            })
        };
        let near_face = |v: f32| (v - ORIGIN as f32).rem_euclid(CHUNK_UNITS as f32).min((ORIGIN as f32 - v).rem_euclid(CHUNK_UNITS as f32)) < 3.0;
        let (mut rays, mut cracks) = (0, Vec::new());
        let mut z = lo.z;
        while z < hi.z {
            let mut x = lo.x;
            while x < hi.x {
                let columns = gen.columns(IVec2::new(x.round() as i32, z.round() as i32), 1, [1, 1]);
                let column = gen.fill(&columns, lo.y as i32, (hi.y - lo.y) as usize);
                // The surface: the top solid sample, if it is in the box,
                // over rock thick enough for a coarse node to see.
                let top = column.iter().rposition(|s| s.is_solid());
                if let Some(j) = top.filter(|&j| j + 1 < column.len() && j >= 4 && column[j - 4..j].iter().all(|s| s.is_solid())) {
                    // Aimed a little into the rock, so a ray that grazes the
                    // surface still crosses it.
                    let p = Vec3::new(x, lo.y + j as f32 - 1.0, z);
                    if near_face(p.x) || near_face(p.y) || near_face(p.z) {
                        rays += 1;
                        if !hits((p - camera).normalize()) {
                            cracks.push(p);
                        }
                    }
                }
                x += 0.25;
            }
            z += 0.25;
        }
        // Enough rays near the faces to mean something (the regional
        // fields left less mountainside in this box: about 750).
        assert!(rays > 500, "{rays}");
        assert!(cracks.is_empty(), "{} of {rays} rays through cracks, e.g. {:?}", cracks.len(), &cracks[..cracks.len().min(5)]);
    }

    #[test]
    fn swaps_never_leave_a_hole_or_a_double() {
        let parent = NodeKey { level: 2, index: IVec3::new(5, 0, 5) };
        let kids: HashSet<NodeKey> = parent.children().into_iter().collect();
        let mut resident: HashMap<NodeKey, ()> = HashMap::default();
        resident.insert(parent, ());
        // Splitting: the parent stays until every child is built.
        let mut built = 0;
        for k in &kids {
            resident.insert(*k, ());
            built += 1;
            let (retire, shown) = swap(&kids, &resident);
            if built < 8 {
                assert!(retire.is_empty());
                assert!(shown.iter().all(|(_, s)| !s));
            } else {
                assert_eq!(retire, vec![parent]);
            }
        }
        resident.remove(&parent);
        let (_, shown) = swap(&kids, &resident);
        assert!(shown.iter().all(|(_, s)| *s));
        // Merging: the children stay until the parent is built.
        let wanted: HashSet<NodeKey> = [parent].into_iter().collect();
        let (retire, _) = swap(&wanted, &resident);
        assert!(retire.is_empty());
        resident.insert(parent, ());
        let (retire, shown) = swap(&wanted, &resident);
        assert_eq!(retire.len(), 8);
        assert_eq!(shown, vec![(parent, true)]);
    }

    #[test]
    fn the_window_follows_the_focus_by_whole_chunks() {
        let w = WINDOW;
        let c = w.centre();
        assert_eq!(c, Vec2::splat(122.0));
        // Inside the dead zone: stays.
        assert_eq!(w.follow(Vec3::new(c.x + FOLLOW, 40.0, c.y - FOLLOW), None), None);
        // Past it: moves, keeps its size and height, centres on the focus.
        let focus = Vec3::new(c.x + FOLLOW + 1.0, 40.0, c.y - 500.0);
        let moved = w.follow(focus, None).unwrap();
        assert_eq!(moved.chunks, w.chunks);
        assert_eq!(moved.origin.y, w.origin.y);
        assert_eq!(moved.origin.x, 2);
        let off = (focus.xz() - moved.centre()).abs();
        assert!(off.max_element() <= CHUNK_UNITS as f32 / 2.0, "{off}");
        // And then stays.
        assert_eq!(moved.follow(focus, None), None);
        // Far into negative coordinates too.
        let far = Vec3::new(-5000.0, 0.0, -7321.0);
        let m = w.follow(far, None).unwrap();
        assert!((far.xz() - m.centre()).abs().max_element() <= CHUNK_UNITS as f32 / 2.0);
    }

    /// A moved window's chunks (generator plus edits, densely) are sample
    /// for sample the chunks built outside any window (generator, edits laid
    /// over): so the window can move without a seam, and a chunk left
    /// behind looks as it did.
    #[test]
    fn a_moved_window_matches_its_chunks_built_outside() {
        window_matches_outside(UVec3::new(2, 1, 2), IVec3::new(-3, 0, 5));
        // A high band, on a mountain.
        window_matches_outside(WINDOW_CHUNKS, IVec3::new(-11, 4, -16));
    }

    fn window_matches_outside(chunks: UVec3, origin: IVec3) {
        let gen = WorldGen::default();
        let window = Window { chunks, origin };
        // An edit across the window's middle chunk boundaries.
        let mut edits = EditStore::default();
        let centre = window.min() + IVec3::new(CHUNK_UNITS - 2 * VOXEL, CHUNK_UNITS / 2, CHUNK_UNITS + VOXEL);
        for z in -5..=5 {
            for y in -5..=5 {
                for x in -5..=5 {
                    edits.set(centre + IVec3::new(x, y, z) * VOXEL, Sample::new(255, atlas_voxel::Material::Stone));
                }
            }
        }
        let mut terrain = Terrain::new_at(chunks, origin);
        gen.generate(&mut terrain);
        edits.apply(&mut terrain);
        let cache = BoundsCache::default();
        for z in 0..chunks.z as i32 {
            for y in 0..chunks.y as i32 {
                for x in 0..chunks.x as i32 {
                    let key = NodeKey { level: 0, index: origin + IVec3::new(x, y, z) };
                    assert!(window.owns(key));
                    let lo = key.sample_origin();
                    let outside = node_buffer(key, &gen, &edits.overlay(lo, lo + CHUNK as i32 * key.step()), &cache);
                    let inside = terrain.chunk_buffer(window.local(key));
                    match outside {
                        Some(b) => assert_eq!(b.samples(), inside.samples(), "{key:?}"),
                        // All one side: the window's copy is too.
                        None => assert!(inside.samples().windows(2).all(|w| w[0].is_solid() == w[1].is_solid())),
                    }
                }
            }
        }
    }

    #[test]
    fn the_window_changes_band_with_hysteresis() {
        let w = WINDOW;
        let c = w.centre();
        let at = |y: f32| Vec3::new(c.x, y, c.y);
        // Inside its band and just past it: stays.
        assert_eq!(w.follow(at(100.0), None), None);
        assert_eq!(w.follow(at(122.0 + BAND_MARGIN), None), None);
        // Up a band, a whole band of chunks.
        let up = w.follow(at(122.0 + BAND_MARGIN + 1.0), None).unwrap();
        assert_eq!(up.origin, IVec3::new(0, 2, 0));
        assert_eq!(up.min().y, 122);
        // Back down only past the margin below it.
        assert_eq!(up.follow(at(122.0 - BAND_MARGIN), None), None);
        assert_eq!(up.follow(at(100.0), None).unwrap().origin.y, 0);
        // Straight to a high peak; down into the deep caves, but never
        // below the band that holds their floor.
        assert_eq!(w.follow(at(390.0), None).unwrap().origin.y, 6);
        assert_eq!(w.follow(at(-2.0 + BAND_MARGIN), None), None);
        let down = w.follow(at(-50.0), None).unwrap();
        assert_eq!(down.origin.y, -2);
        assert!(down.min().y as f32 <= DEEP_FLOOR);
        assert_eq!(down.follow(at(-400.0), None), None);
    }

    /// In the band holding the surface over it, the focus takes that band
    /// at once: a hole dug just under the band's floor doesn't keep the
    /// window below the ground round it.
    #[test]
    fn the_window_takes_the_surface_band_at_once() {
        let c = WINDOW.centre();
        let at = |y: f32| Vec3::new(c.x, y, c.y);
        let down = WINDOW.follow(at(-50.0), None).unwrap();
        // Just over the band's floor: the margin alone keeps it down...
        assert_eq!(down.follow(at(4.0), None), None);
        // ...but not with the ground 40 above it, in the same band.
        assert_eq!(down.follow(at(4.0), Some(40.0)).unwrap().origin.y, 0);
        // Under the floor, with the surface above, it stays down.
        assert_eq!(down.follow(at(-1.0), Some(40.0)), None);
        // Going down out of the surface band still waits for the margin.
        assert_eq!(WINDOW.follow(at(-10.0), Some(40.0)), None);
    }
}
