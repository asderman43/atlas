//! Face shadows (`docs/occluder/octant-walk.md`, stage 2): the full zone faces as
//! walls, drawn into a small map round the eye; a box whose every line of
//! sight passes a wall before it is hidden.
//!
//! - **The map** ([`ShadowMap`]): six faces of [`RES`]² pixels round the
//!   eye, along the world axes. A pixel holds the depth (along its face's
//!   axis, from the eye) by which every line through it has passed some
//!   wall, or infinity.
//! - **Walls** ([`Walls`]) are full faces ([`crate::zones`]): planes of
//!   solid samples, wholly inside rock, so a line from an eye in open space
//!   that crosses one has met a drawn triangle first. They are kept per
//!   plane as cells of the zone grid of their level, so walls side by side
//!   on a plane, of one node or of several, cover together. They are drawn
//!   as runs along a row of a node's plane (the whole plane when all of it
//!   is full).
//! - **A face counts for the side whose node calls it full**: an outer
//!   face is a wall only when its node is on every eye's side of it. Inner
//!   faces are one node's samples on both sides.
//! - **Drawing** ([`ShadowMap::draw`]): a pixel is covered by a plane if
//!   every line through it, from every eye the map allows for, crosses the
//!   plane inside its walls. The lines through a pixel are the cone of its
//!   four corner directions; where each lands is linear in the eye, so the
//!   box of their hits over the eye box's corners holds all of them, and
//!   the pixel is covered if the walls hold that box. It keeps the farthest
//!   hit's depth.
//! - **A box is hidden** ([`ShadowMap::hides`]) if, in every face it shows
//!   in, every pixel its projection touches has passed a wall nearer than
//!   the box's nearest point. The box is grown by the eye box the other way
//!   for the pixels (from an eye moved by `w` the scene is as moved by
//!   `−w`); the walls' depths are from the map's eye, as is the box's.

use bevy_math::prelude::*;
use bevy_platform::collections::{HashMap, HashSet};

use atlas_voxel::APRON;
use atlas_world::lod::{NodeKey, LEVELS};

use crate::zones::{other_axes, zone_box, zone_side, ZoneFaces, ZoneReach, ZoneSet};

/// Pixels per side of each face of the map.
pub const RES: usize = 32;

/// Nearest depth a wall is drawn at: boxes within twice this of the eye
/// are never hidden.
const NEAR: f32 = 0.5;


/// A face of the map: its axis, which way along it, and its other two
/// axes (pixel u and v).
fn face(f: usize) -> (usize, f32, usize, usize) {
    let a = f / 2;
    let (u, v) = other_axes(a);
    (a, if f.is_multiple_of(2) { -1.0 } else { 1.0 }, u, v)
}

/// The eight corners of the box `lo..=hi`.
fn corners(lo: Vec3, hi: Vec3) -> [Vec3; 8] {
    std::array::from_fn(|c| Vec3::new([lo.x, hi.x][c & 1], [lo.y, hi.y][c >> 1 & 1], [lo.z, hi.z][c >> 2]))
}

/// The pixel holding face coordinate `t` (−1..1), clamped to the face.
fn pixel(t: f32) -> usize {
    (((t + 1.0) * 0.5 * RES as f32).floor().max(0.0) as usize).min(RES - 1)
}

/// A wall: the zone face at `q` (on the plane's two axes, [`other_axes`])
/// of the zone grid of `level`, on the plane `axis = c`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Wall {
    axis: u8,
    level: u8,
    c: i32,
    q: IVec2,
}

/// The walls round an eye, by plane ([`mod@self`]), for zones `b` a side.
pub struct Walls {
    /// Cells a zone side.
    side: i32,
    set: HashSet<Wall>,
    /// What to draw: rectangles of walls side by side on a plane.
    rects: Vec<(u8, i32, Vec2, Vec2)>,
}

impl Walls {
    pub fn new(b: usize) -> Walls {
        Walls { side: zone_side(b) as i32, set: HashSet::default(), rects: Vec::new() }
    }

    /// A zone face's rectangle along the plane's two axes.
    fn rect(&self, level: u8, q: IVec2) -> (Vec2, Vec2) {
        let side = self.side << level;
        let lo = q * side + APRON as i32;
        (lo.as_vec2(), (lo + side).as_vec2())
    }

    /// Adds the full faces of node `key` that count for an eye anywhere in
    /// `e0..=e1`: inner ones, and outer ones the node is on the eyes' side
    /// of.
    pub fn add_node(&mut self, key: NodeKey, faces: &ZoneFaces, e0: Vec3, e1: Vec3) {
        let b = faces.b as usize;
        let step = key.step();
        for axis in 0..3 {
            let (u, v) = other_axes(axis);
            let at = IVec2::new(key.index[u], key.index[v]) * b as i32;
            for plane in 0..=b {
                let c = key.min()[axis] + plane as i32 * self.side * step;
                let counts = match plane {
                    0 => e0[axis] > c as f32,
                    p if p == b => e1[axis] < c as f32,
                    _ => true,
                };
                if !counts {
                    continue;
                }
                let mut all = true;
                let mut runs = Vec::new();
                for iv in 0..b {
                    let mut start = None;
                    for iu in 0..=b {
                        let full = iu < b && faces.full(axis, plane, iu, iv);
                        if full {
                            self.set.insert(Wall { axis: axis as u8, level: key.level, c, q: at + IVec2::new(iu as i32, iv as i32) });
                            start.get_or_insert(iu);
                        } else {
                            all &= iu == b;
                            if let Some(s) = start.take() {
                                runs.push((s, iu, iv));
                            }
                        }
                    }
                }
                let rect = |iu0: usize, iu1: usize, iv0: usize, iv1: usize| {
                    let (lo, _) = self.rect(key.level, at + IVec2::new(iu0 as i32, iv0 as i32));
                    let (_, hi) = self.rect(key.level, at + IVec2::new(iu1 as i32 - 1, iv1 as i32 - 1));
                    (axis as u8, c, lo, hi)
                };
                if all {
                    self.rects.push(rect(0, b, 0, b));
                } else {
                    let r: Vec<_> = runs.into_iter().map(|(s, e, iv)| rect(s, e, iv, iv + 1)).collect();
                    self.rects.extend(r);
                }
            }
        }
    }

    /// Adds one wall (for tests).
    #[cfg(test)]
    fn add(&mut self, wall: Wall) {
        self.set.insert(wall);
        let (lo, hi) = self.rect(wall.level, wall.q);
        self.rects.push((wall.axis, wall.c, lo, hi));
    }

    /// The wall on plane `axis = c` holding point `p` (along the plane's
    /// axes), as its rectangle.
    fn at(&self, axis: u8, c: i32, p: Vec2) -> Option<(Vec2, Vec2)> {
        (0..LEVELS).find_map(|level| {
            let side = (self.side << level) as f32;
            let q = ((p - APRON as f32) / side).floor().as_ivec2();
            self.set.contains(&Wall { axis, level, c, q }).then(|| self.rect(level, q))
        })
    }

    /// Whether walls on plane `axis = c` hold the whole rectangle
    /// `lo..=hi`: the wall at its low corner, then what is left past it.
    fn hold(&self, axis: u8, c: i32, lo: Vec2, hi: Vec2) -> bool {
        let Some((_, top)) = self.at(axis, c, lo) else { return false };
        (hi.x < top.x || self.hold(axis, c, Vec2::new(top.x, lo.y), hi)) && (hi.y < top.y || self.hold(axis, c, Vec2::new(lo.x, top.y), Vec2::new(hi.x.min(top.x), hi.y)))
    }

    /// Zone faces held.
    pub fn len(&self) -> usize {
        self.set.len()
    }

    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
    }
}

/// The walls round an eye, drawn ([`mod@self`]).
pub struct ShadowMap {
    eye: Vec3,
    /// Where the eye may be while the answer is used, less `eye`.
    moves: (Vec3, Vec3),
    /// Per face, per pixel (`u + RES v`): the depth every line through it
    /// has passed a wall by (infinity: none known).
    depth: Vec<f32>,
}

impl ShadowMap {
    /// An empty map for an eye anywhere in `eye + moves.0 ..= eye + moves.1`.
    pub fn new(eye: Vec3, moves: (Vec3, Vec3)) -> ShadowMap {
        ShadowMap { eye, moves, depth: vec![f32::INFINITY; 6 * RES * RES] }
    }

    /// Draws every wall: per wall, the pixels it may cover, each covered if
    /// the walls on its plane hold every line through it.
    pub fn draw(&mut self, walls: &Walls) {
        let (e0, e1) = (self.eye + self.moves.0, self.eye + self.moves.1);
        let pixel_size = 2.0 / RES as f32;
        for &(wall_axis, wall_c, rlo, rhi) in &walls.rects {
            let (axis, c) = (wall_axis as usize, wall_c as f32);
            // Some eye on the plane, or eyes either side of it: no wall.
            if e0[axis] <= c && c <= e1[axis] {
                continue;
            }
            let ahead = (c - e0[axis]).signum();
            let (wu, wv) = other_axes(axis);
            for f in 0..6 {
                let (a, s, pu, pv) = face(f);
                // The part of the wall in front of every eye in this face
                // (depth is linear over it: its corners bound it).
                let (mut wlo, mut whi) = (rlo, rhi);
                if a == axis {
                    if s * (c - e0[a]) <= NEAR || s * (c - e1[a]) <= NEAR {
                        continue;
                    }
                } else {
                    let k = if a == wu { 0 } else { 1 };
                    if s > 0.0 {
                        wlo[k] = wlo[k].max(e1[a] + NEAR);
                    } else {
                        whi[k] = whi[k].min(e0[a] - NEAR);
                    }
                    if wlo[k] >= whi[k] {
                        continue;
                    }
                }
                // Where it lands on the face.
                let (mut lo_t, mut hi_t) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
                for e in corners(e0, e1) {
                    for k in 0..4 {
                        let mut w = Vec3::ZERO;
                        w[axis] = c;
                        w[wu] = if k & 1 == 0 { wlo.x } else { whi.x };
                        w[wv] = if k & 2 == 0 { wlo.y } else { whi.y };
                        let t = Vec2::new(w[pu] - e[pu], w[pv] - e[pv]) / (s * (w[a] - e[a]));
                        lo_t = lo_t.min(t);
                        hi_t = hi_t.max(t);
                    }
                }
                if lo_t.cmpgt(Vec2::ONE).any() || hi_t.cmplt(-Vec2::ONE).any() {
                    continue;
                }
                for j in pixel(lo_t.y)..=pixel(hi_t.y) {
                    for i in pixel(lo_t.x)..=pixel(hi_t.x) {
                        let (u0, v0) = (i as f32 * pixel_size - 1.0, j as f32 * pixel_size - 1.0);
                        // The box of every hit, over the four corner
                        // directions and the eye box; its farthest depth.
                        let (mut hlo, mut hhi, mut far) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY), f32::NEG_INFINITY);
                        let mut hits = true;
                        for k in 0..4 {
                            let mut r = Vec3::ZERO;
                            r[a] = s;
                            r[pu] = u0 + (k & 1) as f32 * pixel_size;
                            r[pv] = v0 + (k >> 1) as f32 * pixel_size;
                            // Ahead of every eye along the line.
                            if r[axis] * ahead <= 0.0 {
                                hits = false;
                                break;
                            }
                            // hit_w = e_w + (c − e_axis) r_w / r_axis, linear
                            // in the eye: its least and most over the box.
                            let range = |w: usize| {
                                let k = r[w] / r[axis];
                                let (ka, kb) = if k > 0.0 { (k * e1[axis], k * e0[axis]) } else { (k * e0[axis], k * e1[axis]) };
                                (e0[w] - ka + c * k, e1[w] - kb + c * k)
                            };
                            let (u, v) = (range(wu), range(wv));
                            hlo = hlo.min(Vec2::new(u.0, v.0));
                            hhi = hhi.max(Vec2::new(u.1, v.1));
                            let d = if a == axis {
                                s * (c - self.eye[a])
                            } else {
                                let h = range(a);
                                if s > 0.0 { h.1 - self.eye[a] } else { self.eye[a] - h.0 }
                            };
                            far = far.max(d);
                        }
                        if hits && walls.hold(wall_axis, wall_c, hlo, hhi) {
                            let slot = &mut self.depth[f * RES * RES + i + RES * j];
                            *slot = slot.min(far);
                        }
                    }
                }
            }
        }
    }

    /// Pixels some wall covers, of `6 · RES²`.
    pub fn covered(&self) -> usize {
        self.depth.iter().filter(|d| d.is_finite()).count()
    }

    /// Whether every line of sight to the box (world `lo..hi`), from any
    /// eye the map allows for, passes a wall before it.
    pub fn hides(&self, lo: Vec3, hi: Vec3) -> bool {
        let eye = self.eye;
        // Seen from an eye moved by `w`, the box is as if moved by `−w`.
        let (glo, ghi) = (lo - self.moves.1, hi - self.moves.0);
        if eye.clamp(glo, ghi).distance(eye) < 2.0 * NEAR {
            return false;
        }
        let mut shown = false;
        for f in 0..6 {
            let (a, s, pu, pv) = face(f);
            let (d0, d1) = (s * (glo[a] - eye[a]), s * (ghi[a] - eye[a]));
            let (near, far) = (d0.min(d1).max(NEAR), d0.max(d1));
            if near >= far {
                continue;
            }
            let (o0, o1) = (Vec2::new(glo[pu] - eye[pu], glo[pv] - eye[pv]), Vec2::new(ghi[pu] - eye[pu], ghi[pv] - eye[pv]));
            let (p0, p1) = ((o0 / near).min(o0 / far), (o1 / near).max(o1 / far));
            if p0.cmpgt(Vec2::ONE).any() || p1.cmplt(-Vec2::ONE).any() {
                continue;
            }
            shown = true;
            // The box's own nearest depth: every wall a line through these
            // pixels passes is before it.
            let nearest = (s * (lo[a] - eye[a])).min(s * (hi[a] - eye[a]));
            for j in pixel(p0.y)..=pixel(p1.y) {
                for i in pixel(p0.x)..=pixel(p1.x) {
                    if self.depth[f * RES * RES + i + RES * j] >= nearest {
                        return false;
                    }
                }
            }
        }
        shown
    }
}

/// The face shadows over what the walk reached: the map, the zone faces
/// in it, and the reached zones it hides.
pub struct Shadows {
    pub map: ShadowMap,
    pub walls: usize,
    pub hidden: HashMap<NodeKey, ZoneSet>,
}

impl Shadows {
    /// Whether zone `z` of `key` is hidden.
    pub fn hides_zone(&self, key: NodeKey, z: usize) -> bool {
        self.hidden.get(&key).is_some_and(|s| s.has(z))
    }
}

/// The face shadows from an eye anywhere in `eye + moves` (all of it in
/// open space): the full faces of every node the walk reached (`faces`:
/// their zone faces, `reach.b` a side), as walls; then which reached zones
/// they hide.
pub fn face_shadows(eye: Vec3, moves: (Vec3, Vec3), reach: &ZoneReach, faces: impl Fn(NodeKey) -> Option<ZoneFaces>) -> Shadows {
    let (e0, e1) = (eye + moves.0, eye + moves.1);
    let mut walls = Walls::new(reach.b);
    for &key in reach.reached.keys() {
        if let Some(f) = faces(key) {
            walls.add_node(key, &f, e0, e1);
        }
    }
    let mut map = ShadowMap::new(eye, moves);
    map.draw(&walls);
    let mut hidden: HashMap<NodeKey, ZoneSet> = HashMap::default();
    for (&key, zones) in &reach.reached {
        let mut h = ZoneSet::default();
        for z in zones.iter() {
            let (lo, hi) = zone_box(key, reach.b, z);
            if map.hides(lo.as_vec3(), hi.as_vec3()) {
                h.insert(z);
            }
        }
        if !h.is_empty() {
            hidden.insert(key, h);
        }
    }
    Shadows { map, walls: walls.len(), hidden }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        occlusion::{tests::flat, CullData, Tree},
        zones::{zone_walk, zones_of_cells},
    };
    use atlas_mesh::{flying_edges, transition::{add_patch, plane_axes, Sheet}, Masks, Surface};
    use atlas_voxel::{density_from_distance, Material, Sample, VoxelBuffer};
    use atlas_world::{lod::{ancestor, LEVELS}, terrain::CHUNK};
    use bevy_platform::collections::HashSet;

    #[test]
    fn a_wall_hides_what_is_behind_it() {
        // A wall on the plane x = 62, y and z 2..122: one zone face of
        // level 2, zones 30 cells.
        let at = |eye: Vec3, moves: (Vec3, Vec3)| {
            let mut walls = Walls::new(2);
            walls.add(Wall { axis: 0, level: 2, c: 62, q: IVec2::ZERO });
            let mut map = ShadowMap::new(eye, moves);
            map.draw(&walls);
            map
        };
        let eye = Vec3::new(52.5, 62.5, 62.5);
        let map = at(eye, (Vec3::ZERO, Vec3::ZERO));
        assert!(map.hides(Vec3::new(72.0, 60.0, 60.0), Vec3::new(74.0, 64.0, 64.0)));
        // In front of it, behind the eye, past its edge, or reaching in
        // front of it: in sight.
        assert!(!map.hides(Vec3::new(57.0, 60.0, 60.0), Vec3::new(58.0, 64.0, 64.0)));
        assert!(!map.hides(Vec3::new(30.0, 60.0, 60.0), Vec3::new(32.0, 64.0, 64.0)));
        assert!(!map.hides(Vec3::new(66.0, 200.0, 60.0), Vec3::new(68.0, 210.0, 64.0)));
        assert!(!map.hides(Vec3::new(61.0, 60.0, 60.0), Vec3::new(65.0, 64.0, 64.0)));
        // At a slant, seen in two faces of the map: still hidden.
        assert!(map.hides(Vec3::new(80.0, 100.0, 60.0), Vec3::new(82.0, 104.0, 64.0)));
        // An eye that may move: the box grows by it.
        let moving = at(eye, (Vec3::splat(-3.0), Vec3::splat(3.0)));
        assert!(moving.hides(Vec3::new(72.0, 60.0, 60.0), Vec3::new(74.0, 64.0, 64.0)));
        assert!(!moving.hides(Vec3::new(66.0, 200.0, 60.0), Vec3::new(68.0, 210.0, 64.0)));
        // An eye box across the plane draws nothing.
        assert!(at(Vec3::new(61.0, 62.5, 62.5), (Vec3::splat(-2.0), Vec3::splat(2.0))).depth.iter().all(|d| d.is_infinite()));
        // Two walls side by side cover together: a box behind their seam.
        let mut walls = Walls::new(2);
        walls.add(Wall { axis: 0, level: 0, c: 62, q: IVec2::new(0, 0) });
        walls.add(Wall { axis: 0, level: 0, c: 62, q: IVec2::new(1, 0) });
        let mut map = ShadowMap::new(Vec3::new(52.5, 32.0, 15.0), (Vec3::ZERO, Vec3::ZERO));
        map.draw(&walls);
        assert!(map.hides(Vec3::new(64.0, 30.0, 13.0), Vec3::new(65.0, 34.0, 17.0)));
    }

    /// The sample at `p` of a lattice `step` apart, from a signed distance.
    fn sample(p: IVec3, step: i32, rock: &impl Fn(Vec3) -> f32) -> Sample {
        Sample::new(density_from_distance(rock(p.as_vec3()) / step as f32), Material::Stone)
    }

    /// Node `key`'s buffer from a signed distance.
    fn lattice(key: NodeKey, rock: &impl Fn(Vec3) -> f32) -> VoxelBuffer {
        VoxelBuffer::from_fn(CHUNK, |i, j, k| sample(key.sample_origin() + IVec3::new(i as i32, j as i32, k as i32) * key.step(), key.step(), rock))
    }

    /// A scene of level-0 nodes `lo..hi` (indices) from a signed distance
    /// (positive in rock): their buffers, meshes (world positions) and cull
    /// data.
    pub(crate) struct Scene {
        pub(crate) nodes: Vec<(NodeKey, VoxelBuffer)>,
        pub(crate) data: HashMap<NodeKey, CullData>,
        /// World triangles, and per unit cell (`cell → triangles`) for rays.
        pub(crate) triangles: Vec<[Vec3; 3]>,
        /// Per triangle, its node (index into `nodes`), and whether it closes
        /// a seam.
        pub(crate) owner: Vec<(u32, bool)>,
        cells: HashMap<IVec3, Vec<u32>>,
    }

    impl Scene {
        pub(crate) fn new(lo: IVec3, hi: IVec3, rock: &impl Fn(Vec3) -> f32) -> Scene {
            let mut keys = Vec::new();
            for z in lo.z..hi.z {
                for y in lo.y..hi.y {
                    for x in lo.x..hi.x {
                        keys.push(NodeKey { level: 0, index: IVec3::new(x, y, z) });
                    }
                }
            }
            Scene::of_leaves(keys, rock, false)
        }

        /// Leaves of any level, each from its own lattice; with `patches`,
        /// the seams between levels are closed ([`Scene::patches`]).
        pub(crate) fn of_leaves(keys: impl IntoIterator<Item = NodeKey>, rock: &impl Fn(Vec3) -> f32, patches: bool) -> Scene {
            let mut scene = Scene { nodes: Vec::new(), data: HashMap::default(), triangles: Vec::new(), owner: Vec::new(), cells: HashMap::default() };
            let keys: Vec<NodeKey> = keys.into_iter().collect();
            let leaves: HashSet<NodeKey> = keys.iter().copied().collect();
            let mut patched = HashSet::default();
            for key in keys {
                let buffer = lattice(key, rock);
                let surface = flying_edges::mesh_chunk(&buffer);
                scene.data.insert(key, CullData::of_node(key, &buffer, &surface));
                for t in surface.triangles() {
                    scene.add(t.map(|p| key.to_world(p)), false);
                }
                if patches {
                    for t in Scene::patches(key, &leaves, rock, &mut patched) {
                        scene.add(t, true);
                    }
                }
                scene.nodes.push((key, buffer));
            }
            scene
        }

        /// Adds a triangle of the node pushed next.
        fn add(&mut self, t: [Vec3; 3], seam: bool) {
            let i = self.triangles.len() as u32;
            let (a, b) = (t[0].min(t[1]).min(t[2]).floor().as_ivec3(), t[0].max(t[1]).max(t[2]).floor().as_ivec3());
            for cz in a.z..=b.z {
                for cy in a.y..=b.y {
                    for cx in a.x..=b.x {
                        self.cells.entry(IVec3::new(cx, cy, cz)).or_default().push(i);
                    }
                }
            }
            self.triangles.push(t);
            self.owner.push((self.nodes.len() as u32, seam));
        }

        /// What closes `key`'s seams to coarser leaves: the transition patch
        /// to the lattice one level coarser, and if the leaf there is coarser
        /// still, that lattice's to the next, up to its own. The game only
        /// ever needs the first (leaves sharing a face are at most a level
        /// apart). `done`: the lattices' faces patched already.
        fn patches(key: NodeKey, leaves: &HashSet<NodeKey>, rock: &impl Fn(Vec3) -> f32, done: &mut HashSet<(NodeKey, usize)>) -> Vec<[Vec3; 3]> {
            let mut out = Vec::new();
            for face in 0..6 {
                let (axis, [u, v]) = (face / 2, plane_axes(face / 2));
                let mut k = key;
                loop {
                    let mut beyond = k;
                    beyond.index[axis] += if face % 2 == 0 { -1 } else { 1 };
                    if !(k.level + 1..LEVELS).any(|l| leaves.contains(&ancestor(beyond, l))) || !done.insert((k, face)) {
                        break;
                    }
                    let (n, step) = (30 + 1, k.step() * 2);
                    let mut samples = Vec::new();
                    for j in 0..n {
                        for i in 0..n {
                            let mut p = k.min();
                            p[axis] = if face % 2 == 0 { k.min()[axis] } else { k.max()[axis] };
                            p[u] += i * step;
                            p[v] += j * step;
                            samples.push(sample(p, step, rock));
                        }
                    }
                    let mut patch = Surface::default();
                    add_patch(&mut patch, &lattice(k, rock), face, &Sheet { n: n as usize, samples });
                    out.extend(patch.triangles().map(|t| t.map(|p| k.to_world(p))));
                    if leaves.contains(&ancestor(beyond, k.level + 1)) {
                        break;
                    }
                    k = ancestor(k, k.level + 1);
                }
            }
            out
        }

        /// Per node, its zone faces and the zones with triangles, `b` a side.
        fn zones(&self, b: usize) -> HashMap<NodeKey, (ZoneFaces, ZoneSet)> {
            self.nodes
                .iter()
                .map(|(k, buf)| {
                    let masks = Masks::of_buffer(buf);
                    (*k, (ZoneFaces::of_masks(&masks, b), zones_of_cells(&masks, b, |_, _| u64::MAX)))
                })
                .collect()
        }

        /// Whether the segment from `e` to `t` hits a triangle other than
        /// `skip` before reaching `t`.
        pub(crate) fn blocked(&self, e: Vec3, t: Vec3, skip: u32) -> bool {
            let d = t - e;
            let len = d.length();
            let mut tested = Vec::new();
            // The unit cells along it (a little wide: rounding at corners).
            let steps = (len / 0.25) as usize + 2;
            for s in 0..=steps {
                let p = e + d * (s as f32 / steps as f32);
                for c in 0..8 {
                    let q = (p + Vec3::new([-0.1, 0.1][c & 1], [-0.1, 0.1][c >> 1 & 1], [-0.1, 0.1][c >> 2])).floor().as_ivec3();
                    for &i in self.cells.get(&q).map_or(&[][..], |v| &v[..]) {
                        if i == skip || tested.contains(&i) {
                            continue;
                        }
                        tested.push(i);
                        if let Some(h) = ray_triangle(e, d, self.triangles[i as usize]) {
                            if h < 1.0 - 1e-3 {
                                return true;
                            }
                        }
                    }
                }
            }
            false
        }
    }

    /// Möller–Trumbore: where along `o + t d` the ray meets the triangle.
    pub(crate) fn ray_triangle(o: Vec3, d: Vec3, [a, b, c]: [Vec3; 3]) -> Option<f32> {
        let (e1, e2) = (b - a, c - a);
        let p = d.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-9 {
            return None;
        }
        let s = o - a;
        let u = s.dot(p) / det;
        let q = s.cross(e1);
        let v = d.dot(q) / det;
        let t = e2.dot(q) / det;
        (u >= -1e-5 && v >= -1e-5 && u + v <= 1.0 + 1e-5 && t > 1e-5).then_some(t)
    }

    /// Brute force: caves and ground; whenever the walk leaves a zone with
    /// triangles unreached, or the shadows hide it, lines from eyes over the
    /// eye box to its triangles all meet another triangle first. Octants
    /// and zones of 15.
    #[test]
    fn hidden_zones_hold_nothing_in_sight() {
        let mut seed = 2024u64;
        let mut rand = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f32 / (1u64 << 53) as f32
        };
        let (lo, hi) = (IVec3::new(0, 0, 0), IVec3::new(3, 2, 3));
        let extent = (hi * 60).as_vec3();
        let (mut checked, mut hidden_total, mut shadowed) = (0, 0, 0);
        for scene_kind in 0..3 {
            // Rock with caves (air balls and tubes); ground with a valley
            // over caves; and slabs pierced by shafts.
            let balls: Vec<(Vec3, f32)> = (0..30).map(|_| (Vec3::new(rand(), rand(), rand()) * extent, rand() * 10.0 + 3.0)).collect();
            let tubes: Vec<(Vec3, Vec3, f32)> = (0..10).map(|_| (Vec3::new(rand(), rand(), rand()) * extent, Vec3::new(rand(), rand(), rand()) * extent, rand() * 3.0 + 2.0)).collect();
            let caves = |p: Vec3| {
                let b = balls.iter().map(|(c, r)| p.distance(*c) - r).fold(f32::INFINITY, f32::min);
                let t = tubes
                    .iter()
                    .map(|(a, b, r)| {
                        let ab = *b - *a;
                        let h = ((p - *a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                        p.distance(*a + ab * h) - r
                    })
                    .fold(f32::INFINITY, f32::min);
                b.min(t)
            };
            let rock = |p: Vec3| match scene_kind {
                0 => caves(p),
                1 => caves(p).min(60.0 + 25.0 * (p.x * 0.03).sin() * (p.z * 0.02).cos() - p.y),
                _ => {
                    // Slabs x = 40..44 and z = 110..114, holed by shafts.
                    let slab = (2.0 - (p.x - 42.0).abs()).max(2.0 - (p.z - 112.0).abs());
                    let shaft = balls.iter().take(6).map(|(c, r)| Vec2::new(p.y - c.y, p.z - c.z).length().min(Vec2::new(p.y - c.y, p.x - c.x).length()) - r * 0.4).fold(f32::INFINITY, f32::min);
                    slab.min(-shaft).min(caves(p) + 1000.0)
                }
            };
            let scene = Scene::new(lo, hi, &rock);
            let (split, leaves) = flat(lo, hi);
            let tree = Tree { split: &split, leaves: &leaves };
            let grains = [(2, scene.zones(2)), (4, scene.zones(4))];
            for round in 0..12 {
                let (b, zones) = (grains[round % 2].0, &grains[round % 2].1);
                let moves = [(Vec3::ZERO, Vec3::ZERO), (Vec3::splat(-0.6), Vec3::splat(0.6)), (Vec3::new(-5.0, -0.3, -0.3), Vec3::new(0.0, 0.3, 0.3))][round % 3];
                // An eye whose whole box is in open space (no solid sample
                // at any corner of a cell it meets).
                let Some(eye) = (0..200).map(|_| Vec3::new(rand(), rand(), rand()) * (extent - 20.0) + 10.0).find(|&e| {
                    let (a, b) = ((e + moves.0).floor().as_ivec3(), (e + moves.1).floor().as_ivec3() + 1);
                    (a.z..=b.z).all(|z| (a.y..=b.y).all(|y| (a.x..=b.x).all(|x| rock(IVec3::new(x, y, z).as_vec3()) <= 0.0)))
                }) else {
                    continue;
                };
                let faces = |k: NodeKey| zones.get(&k).map(|z| z.0);
                let reach = zone_walk((eye + moves.0, eye + moves.1), &tree, b, faces).expect("in the scene");
                let shadows = face_shadows(eye, moves, &reach, faces);
                for (i, t) in scene.triangles.iter().enumerate() {
                    let centre = (t[0] + t[1] + t[2]) / 3.0;
                    let key = NodeKey::holding(centre.floor().as_ivec3(), 0);
                    let local = ((centre - key.min().as_vec3()) / zone_side(b) as f32).floor().as_uvec3().min(UVec3::splat(b as u32 - 1));
                    let z = crate::zones::zone_of(b, local);
                    let unreached = !reach.has(key, z);
                    if !unreached && !shadows.hides_zone(key, z) {
                        continue;
                    }
                    hidden_total += 1;
                    shadowed += !unreached as usize;
                    // A sample of them: every one would take long.
                    if i % 7 != 0 {
                        continue;
                    }
                    checked += 1;
                    for e in corners(eye + moves.0, eye + moves.1).into_iter().chain([eye]) {
                        assert!(scene.blocked(e, centre, i as u32), "scene {scene_kind} round {round} ({b} zones): triangle at {centre} called hidden ({}), but in sight from {e}", if unreached { "unreached" } else { "shadowed" });
                    }
                }
            }
        }
        assert!(checked > 500 && shadowed > 200, "only {checked} hidden triangles checked of {hidden_total} ({shadowed} by shadows): the test proves little");
    }

    /// The corridor of `docs/occluder/octant-walk.md`, at node scale: the walk
    /// reaches a node only through a narrow hole, the shadows hide what
    /// lies off to the side of it, and keep what is in line with the hole.
    #[test]
    fn the_corridor() {
        // Level-0 nodes 0..3 along x and z (one y row). Rock everywhere but:
        // the eye's hall along z through nodes (0, 0) and (0, 1), its +x
        // wall a few cells thick; a 4-cell hole through that wall into the
        // room in (1, 1), open to (1, 2) beyond it in z and (2, 1) beside it
        // in x.
        let n = |x: i32, z: i32| NodeKey { level: 0, index: IVec3::new(x, 0, z) };
        let cell = |k: NodeKey, p: Vec3| k.min().as_vec3() + p;
        let in_box = |p: Vec3, a: Vec3, b: Vec3| p.cmpge(a).all() && p.cmple(b).all();
        let rock = |p: Vec3| {
            let air = [
                // The hall: x 10..57 of nodes (0, 0) and (0, 1).
                (cell(n(0, 0), Vec3::new(10.0, 20.0, 5.0)), cell(n(0, 1), Vec3::new(57.0, 40.0, 58.0))),
                // The hole: z 30..34 of node (0, 1), through x = 60.
                (cell(n(0, 1), Vec3::new(56.0, 28.0, 30.0)), cell(n(1, 1), Vec3::new(3.0, 32.0, 34.0))),
                // The room, and on into (1, 2) and (2, 1).
                (cell(n(1, 1), Vec3::new(2.0, 20.0, 10.0)), cell(n(1, 1), Vec3::new(50.0, 40.0, 50.0))),
                (cell(n(1, 1), Vec3::new(10.0, 20.0, 50.0)), cell(n(1, 2), Vec3::new(50.0, 40.0, 40.0))),
                (cell(n(1, 1), Vec3::new(50.0, 22.0, 12.0)), cell(n(2, 1), Vec3::new(40.0, 38.0, 20.0))),
            ];
            if air.iter().any(|(a, b)| in_box(p, *a, *b)) {
                -1.5
            } else {
                1.5
            }
        };
        let (lo, hi) = (IVec3::ZERO, IVec3::new(3, 1, 3));
        let scene = Scene::new(lo, hi, &rock);
        let (split, leaves) = flat(lo, hi);
        let tree = Tree { split: &split, leaves: &leaves };
        let eye = cell(n(0, 0), Vec3::new(15.0, 30.0, 8.0));
        let moves = (Vec3::splat(-0.25), Vec3::splat(0.25));
        for b in [2, 4] {
            let zones = scene.zones(b);
            let faces = |k: NodeKey| zones.get(&k).map(|z| z.0);
            let reach = zone_walk((eye + moves.0, eye + moves.1), &tree, b, faces).unwrap();
            // The walk goes through the hole into the room, and on to both.
            assert!(!reach.of(n(1, 1)).is_empty() && !reach.of(n(1, 2)).is_empty() && !reach.of(n(2, 1)).is_empty(), "{b}");
            let shadows = face_shadows(eye, moves, &reach, faces);
            // Off to the side, past node (0, 0)'s full +x faces: hidden.
            let side = zones[&n(2, 1)].1;
            assert!(side.iter().all(|z| !reach.has(n(2, 1), z) || shadows.hides_zone(n(2, 1), z)), "{b}: the room beside");
            // Some of (1, 2) in line with the hole: kept.
            let ahead = zones[&n(1, 2)].1;
            assert!(ahead.iter().any(|z| reach.has(n(1, 2), z) && !shadows.hides_zone(n(1, 2), z)), "{b}: the room ahead");
        }
    }
}
