//! Zones and the zone walk (`docs/occluder/octant-walk.md`).
//!
//! A node is split into `b³` **zones**, `b` a side ([`zone_side`] cells:
//! `b` = 2 gives octants of 30, 4 zones of 15). Per zone face the node
//! records whether it is **full**: every sample on it, its edges included,
//! is solid. Such a plane lies wholly inside rock: a cell face with four
//! solid corners holds no surface. So a line of sight from an eye in open
//! space that crosses it has met a drawn triangle first. The bits come from
//! the masks its build already makes ([`ZoneFaces::of_masks`]).
//!
//! **The walk** ([`zone_walk`]) goes from the zones round the eye across
//! faces that aren't full, and only away from the eye: a straight line
//! crosses each plane across an axis at most once, moving away from the
//! eye, so the zones a line passes through form a chain the walk may take.
//! A zone it doesn't reach holds nothing in sight. With mixed levels a face
//! counts for the side whose node calls it full: the walk reads the bit of
//! the zone it leaves.

use bevy_math::prelude::*;
use bevy_platform::collections::HashMap;

use atlas_mesh::Masks;
use atlas_voxel::APRON;
use atlas_world::lod::NodeKey;

use crate::occlusion::{owned, Tree, CELLS};

/// Zones a node side, as the game keeps them: 15 cells each.
pub const ZONES: usize = 4;

/// The most zones a side a [`ZoneFaces`] holds.
pub const MAX_ZONES: usize = 6;

/// Cells a zone side, `b` zones a node side.
pub const fn zone_side(b: usize) -> usize {
    CELLS / b
}

/// The two axes other than `axis`, in x, y, z order: a zone face is at
/// (`u`, `v`) on its plane.
pub const fn other_axes(axis: usize) -> (usize, usize) {
    match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

/// Zone `z` of a node split `b` a side, as indices per axis
/// (`z = i + b (j + b k)`).
pub fn zone_index(b: usize, z: usize) -> UVec3 {
    UVec3::new((z % b) as u32, (z / b % b) as u32, (z / (b * b)) as u32)
}

/// The zone at indices `i`.
pub fn zone_of(b: usize, i: UVec3) -> usize {
    i.x as usize + b * (i.y as usize + b * i.z as usize)
}

/// Zone `z` of `key` as a box of world cells `lo..hi`.
pub fn zone_box(key: NodeKey, b: usize, z: usize) -> (IVec3, IVec3) {
    let side = zone_side(b) as i32 * key.step();
    let lo = key.min() + zone_index(b, z).as_ivec3() * side;
    (lo, lo + side)
}

/// A set of a node's zones, a bit per zone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ZoneSet(pub [u64; 4]);

impl ZoneSet {
    pub fn has(&self, z: usize) -> bool {
        self.0[z / 64] >> (z % 64) & 1 == 1
    }

    /// Adds `z`; whether it was new.
    pub fn insert(&mut self, z: usize) -> bool {
        let (w, m) = (&mut self.0[z / 64], 1u64 << (z % 64));
        let new = *w & m == 0;
        *w |= m;
        new
    }

    pub fn is_empty(&self) -> bool {
        self.0 == [0; 4]
    }

    pub fn len(&self) -> usize {
        self.0.iter().map(|w| w.count_ones() as usize).sum()
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(i, &word)| {
            let mut bits = word;
            std::iter::from_fn(move || {
                (bits != 0).then(|| {
                    let z = i * 64 + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    z
                })
            })
        })
    }
}

/// A node's zone faces, `b` zones a side: per face whether it is full,
/// and per zone whether it is all solid or has no solid sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneFaces {
    pub b: u8,
    /// Bit [`ZoneFaces::bit`]: axis × plane (0..=b, `zone_side` cells
    /// apart from the node's low corner) × place on it.
    faces: [u64; 12],
    pub solid: ZoneSet,
    pub empty: ZoneSet,
}

impl ZoneFaces {
    /// All air (no face full, every zone empty), or all rock.
    pub fn uniform(b: usize, solid: bool) -> ZoneFaces {
        let mut out = ZoneFaces { b: b as u8, faces: [0; 12], solid: ZoneSet::default(), empty: ZoneSet::default() };
        for z in 0..b * b * b {
            if solid {
                out.solid.insert(z);
            } else {
                out.empty.insert(z);
            }
        }
        if solid {
            for bit in 0..Self::bits(b) {
                out.faces[bit / 64] |= 1 << (bit % 64);
            }
        }
        out
    }

    /// Face bits for `b` zones a side.
    const fn bits(b: usize) -> usize {
        3 * (b + 1) * b * b
    }

    const fn bit(b: usize, axis: usize, plane: usize, u: usize, v: usize) -> usize {
        ((axis * (b + 1) + plane) * b + v) * b + u
    }

    fn set(&mut self, axis: usize, plane: usize, u: usize, v: usize) {
        let bit = Self::bit(self.b as usize, axis, plane, u, v);
        self.faces[bit / 64] |= 1 << (bit % 64);
    }

    /// Whether the face at (`u`, `v`) of plane `plane` across `axis` is full.
    pub fn full(&self, axis: usize, plane: usize, u: usize, v: usize) -> bool {
        let bit = Self::bit(self.b as usize, axis, plane, u, v);
        self.faces[bit / 64] >> (bit % 64) & 1 == 1
    }

    /// Whether face `f` (`−x +x −y +y −z +z`) of zone `z` is full.
    pub fn face_full(&self, z: usize, f: usize) -> bool {
        let (axis, i) = (f / 2, zone_index(self.b as usize, z));
        let (u, v) = other_axes(axis);
        self.full(axis, i[axis] as usize + f % 2, i[u] as usize, i[v] as usize)
    }

    /// Faces full, of all.
    pub fn full_count(&self) -> (usize, usize) {
        (self.faces.iter().map(|w| w.count_ones() as usize).sum(), Self::bits(self.b as usize))
    }

    /// From a chunk buffer's masks, `b` zones a side: per place on each
    /// plane, the rows over it ANDed.
    pub fn of_masks(masks: &Masks, b: usize) -> ZoneFaces {
        assert!((1..=MAX_ZONES).contains(&b) && CELLS.is_multiple_of(b), "{b} zones a side");
        let (a, g) = (APRON, zone_side(b));
        // The g + 1 samples of zone `i` along an axis, and as x bits.
        let range = |i: usize| a + g * i..=a + g * i + g;
        let xs = |i: usize| ((1u64 << (g + 1)) - 1) << (a + g * i);
        let mut out = ZoneFaces { b: b as u8, faces: [0; 12], solid: ZoneSet::default(), empty: ZoneSet::default() };
        for k in 0..b {
            for j in 0..b {
                let (mut and, mut or) = (u64::MAX, 0u64);
                for z in range(k) {
                    for y in range(j) {
                        let r = masks.row(y, z);
                        and &= r;
                        or |= r;
                    }
                }
                // x planes: the bit at each plane's x.
                for p in 0..=b {
                    if and >> (a + g * p) & 1 == 1 {
                        out.set(0, p, j, k);
                    }
                }
                // The zones along x over this (y, z) place.
                for i in 0..b {
                    let z = zone_of(b, UVec3::new(i as u32, j as u32, k as u32));
                    if and & xs(i) == xs(i) {
                        out.solid.insert(z);
                    }
                    if or & xs(i) == 0 {
                        out.empty.insert(z);
                    }
                }
            }
        }
        for p in 0..=b {
            let plane = a + g * p;
            for h in 0..b {
                // y planes: rows (plane, z) over z's zone; at (x, z).
                let y_and = range(h).fold(u64::MAX, |m, z| m & masks.row(plane, z));
                // z planes: rows (y, plane) over y's zone; at (x, y).
                let z_and = range(h).fold(u64::MAX, |m, y| m & masks.row(y, plane));
                for i in 0..b {
                    if y_and & xs(i) == xs(i) {
                        out.set(1, p, i, h);
                    }
                    if z_and & xs(i) == xs(i) {
                        out.set(2, p, i, h);
                    }
                }
            }
        }
        out
    }
}

/// The zones holding a cut cell that `wanted` keeps (per owned row
/// (y, z), the cells meshed, as bits from owned cell 0): where the node's
/// mesh has triangles.
pub fn zones_of_cells(masks: &Masks, b: usize, wanted: impl Fn(usize, usize) -> u64) -> ZoneSet {
    let g = zone_side(b);
    let run = (1u64 << g) - 1;
    let mut out = ZoneSet::default();
    for z in 0..CELLS {
        for y in 0..CELLS {
            let cut = owned(masks.cut(APRON + y, APRON + z)) & wanted(y, z);
            if cut == 0 {
                continue;
            }
            for i in 0..b {
                if cut >> (g * i) & run != 0 {
                    out.insert(zone_of(b, UVec3::new(i as u32, (y / g) as u32, (z / g) as u32)));
                }
            }
        }
    }
    out
}

/// What the zone walk reached: per leaf, its zones.
#[derive(Clone, Debug, Default)]
pub struct ZoneReach {
    pub b: usize,
    pub reached: HashMap<NodeKey, ZoneSet>,
}

impl ZoneReach {
    pub fn has(&self, key: NodeKey, z: usize) -> bool {
        self.reached.get(&key).is_some_and(|s| s.has(z))
    }

    pub fn of(&self, key: NodeKey) -> ZoneSet {
        self.reached.get(&key).copied().unwrap_or_default()
    }

    /// Whether a reached zone of `key` meets the world box `lo..hi`.
    pub fn meets(&self, key: NodeKey, lo: Vec3, hi: Vec3) -> bool {
        self.of(key).iter().any(|z| {
            let (a, c) = zone_box(key, self.b, z);
            a.as_vec3().cmplt(hi).all() && c.as_vec3().cmpgt(lo).all()
        })
    }

    /// Zones reached, over all leaves.
    pub fn len(&self) -> usize {
        self.reached.values().map(ZoneSet::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The zones (`b` a side) a line of sight from any eye in `eyes` (a box, all
/// of it in open space) can reach, through faces that aren't full, moving
/// only away from the eyes ([`mod@self`]). `faces` gives a leaf's zone faces
/// (of `b` a side); leaves without (still building) are open. `None` if
/// some of the box is in no leaf: then the walk can't say anything.
pub fn zone_walk(eyes: (Vec3, Vec3), tree: &Tree, b: usize, faces: impl Fn(NodeKey) -> Option<ZoneFaces>) -> Option<ZoneReach> {
    let (elo, ehi) = (eyes.0.floor().as_ivec3(), eyes.1.floor().as_ivec3());
    for c in 0..8 {
        let p = IVec3::new([elo.x, ehi.x][c & 1], [elo.y, ehi.y][c >> 1 & 1], [elo.z, ehi.z][c >> 2]);
        tree.leaf_at(p)?;
    }
    let open = ZoneFaces::uniform(b, false);
    let mut reach = ZoneReach { b, reached: HashMap::default() };
    let mut queue: Vec<(NodeKey, usize)> = Vec::new();
    // The zones of `key` meeting the box of cells `lo..hi`.
    let meeting = |key: NodeKey, lo: IVec3, hi: IVec3| {
        let side = zone_side(b) as i32 * key.step();
        let at = |p: IVec3| ((p - key.min()).div_euclid(IVec3::splat(side))).clamp(IVec3::ZERO, IVec3::splat(b as i32 - 1));
        let (a, c) = (at(lo), at(hi - 1));
        (a.z..=c.z).flat_map(move |k| (a.y..=c.y).flat_map(move |j| (a.x..=c.x).map(move |i| zone_of(b, UVec3::new(i as u32, j as u32, k as u32)))))
    };
    let mut near = Vec::new();
    tree.leaves_in(elo, ehi + 1, &mut near);
    for &key in &near {
        for z in meeting(key, elo.max(key.min()), (ehi + 1).min(key.max())) {
            if reach.reached.entry(key).or_default().insert(z) {
                queue.push((key, z));
            }
        }
    }
    while let Some((key, z)) = queue.pop() {
        let bits = faces(key).unwrap_or(open);
        debug_assert_eq!(bits.b as usize, b);
        let (lo, hi) = zone_box(key, b, z);
        for f in 0..6 {
            let (axis, plus) = (f / 2, f % 2 == 1);
            // Away from every eye only: some eye must have the plane ahead.
            let plane = if plus { hi[axis] } else { lo[axis] };
            if (plus && (plane as f32) < eyes.0[axis]) || (!plus && plane as f32 > eyes.1[axis]) {
                continue;
            }
            if bits.face_full(z, f) {
                continue;
            }
            // The cells just past the face.
            let (mut plo, mut phi) = (lo, hi);
            if plus {
                plo[axis] = plane;
                phi[axis] = plane + 1;
            } else {
                plo[axis] = plane - 1;
                phi[axis] = plane;
            }
            near.clear();
            tree.leaves_in(plo, phi, &mut near);
            for &next in &near {
                for q in meeting(next, plo.max(next.min()), phi.min(next.max())) {
                    if reach.reached.entry(next).or_default().insert(q) {
                        queue.push((next, q));
                    }
                }
            }
        }
    }
    Some(reach)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::occlusion::tests::{buffer, flat};
    use bevy_platform::collections::HashSet;

    /// Every face and zone, against the samples one by one.
    fn brute(b: &atlas_voxel::VoxelBuffer, n: usize) -> ZoneFaces {
        let (a, g) = (APRON, zone_side(n));
        let solid = |p: [usize; 3]| b.get(p[0], p[1], p[2]).is_solid();
        let mut out = ZoneFaces { b: n as u8, faces: [0; 12], solid: ZoneSet::default(), empty: ZoneSet::default() };
        for axis in 0..3 {
            let (u, v) = other_axes(axis);
            for plane in 0..=n {
                for (iu, iv) in (0..n).flat_map(|v| (0..n).map(move |u| (u, v))) {
                    let full = (0..=g).all(|s| {
                        (0..=g).all(|t| {
                            let mut p = [0; 3];
                            p[axis] = a + g * plane;
                            p[u] = a + g * iu + s;
                            p[v] = a + g * iv + t;
                            solid(p)
                        })
                    });
                    if full {
                        out.set(axis, plane, iu, iv);
                    }
                }
            }
        }
        for z in 0..n * n * n {
            let i = zone_index(n, z).to_array().map(|v| a + g * v as usize);
            let all: Vec<bool> = (0..=g).flat_map(|z| (0..=g).flat_map(move |y| (0..=g).map(move |x| [i[0] + x, i[1] + y, i[2] + z]))).map(solid).collect();
            if all.iter().all(|&s| s) {
                out.solid.insert(z);
            }
            if all.iter().all(|&s| !s) {
                out.empty.insert(z);
            }
        }
        out
    }

    #[test]
    fn faces_follow_the_samples() {
        let a = APRON;
        let mut cases = vec![
            buffer(|_, _, _| false),
            buffer(|_, _, _| true),
            // Ground to the middle y plane, then one sample over it.
            buffer(|_, y, _| y <= a + 30),
            buffer(|_, y, _| y <= a + 31),
            // A slab on the middle x plane with a hole in the middle of a
            // face (every edge solid), and one a sample from an edge.
            buffer(|x, y, z| x == a + 30 && !(y == a + 7 && z == a + 8)),
            buffer(|x, y, z| x == a + 30 && !(y == a + 1 && z == a + 44)),
            buffer(|x, _, _| x == a + 30),
        ];
        // Mostly solid noise: some faces full, some not.
        cases.push(buffer(|x, y, z| (((x * 73_856_093) ^ (y * 19_349_663) ^ (z * 83_492_791)) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56 != 0));
        let key = NodeKey { level: 0, index: IVec3::new(24, -1, 20) };
        let gen = atlas_world::generator::WorldGen::default();
        cases.push(atlas_world::lod::node_buffer(key, &gen, &atlas_world::edits::Overlay::default(), &atlas_world::lod::BoundsCache::default()).expect("a node with caves"));
        for n in [2, 3, 4, 5, 6] {
            for (c, b) in cases.iter().enumerate() {
                assert_eq!(ZoneFaces::of_masks(&Masks::of_buffer(b), n), brute(b, n), "{n} zones, case {c}");
            }
            assert_eq!(ZoneFaces::of_masks(&Masks::of_buffer(&cases[0]), n), ZoneFaces::uniform(n, false));
            assert_eq!(ZoneFaces::of_masks(&Masks::of_buffer(&cases[1]), n), ZoneFaces::uniform(n, true));
        }
        // The holed slab, 2 a side: the middle x plane full but where the
        // hole is (y and z low: (0, 0)); the other hole is y low, z high.
        let holed = ZoneFaces::of_masks(&Masks::of_buffer(&cases[4]), 2);
        assert!(!holed.full(0, 1, 0, 0) && holed.full(0, 1, 1, 0) && holed.full(0, 1, 0, 1) && holed.full(0, 1, 1, 1));
        let edge = ZoneFaces::of_masks(&Masks::of_buffer(&cases[5]), 2);
        assert!(edge.full(0, 1, 0, 0) && !edge.full(0, 1, 0, 1));
        // 4 a side: the hole at (7, 8) breaks only the face at (0, 0).
        let holed = ZoneFaces::of_masks(&Masks::of_buffer(&cases[4]), 4);
        assert!(!holed.full(0, 2, 0, 0) && (1..16).all(|q| holed.full(0, 2, q % 4, q / 4)));
    }

    #[test]
    fn zones_of_cells_are_where_the_cut_cells_are() {
        // Ground to y = 40 cells: the cut cells are in the upper octants;
        // 4 a side, in the zones of y index 2 (cells 30..45).
        let masks = Masks::of_buffer(&buffer(|_, y, _| y <= APRON + 40));
        let octants = zones_of_cells(&masks, 2, |_, _| u64::MAX);
        assert_eq!(octants.iter().collect::<Vec<_>>(), vec![2, 3, 6, 7]);
        assert_eq!(zones_of_cells(&masks, 2, |_, _| (1 << 30) - 1).iter().collect::<Vec<_>>(), vec![2, 6]);
        let zones = zones_of_cells(&masks, 4, |_, _| u64::MAX);
        assert_eq!(zones.len(), 16);
        assert!(zones.iter().all(|z| zone_index(4, z).y == 2));
    }

    /// A tunnel along x through nodes (0..4, 0, 1) turns −z into node
    /// (3, 0, 0), then back −x towards the eye: a U.
    #[test]
    fn the_walk_goes_only_away_from_the_eye() {
        let (split, leaves) = flat(IVec3::new(0, 0, 0), IVec3::new(4, 1, 3));
        let tree = Tree { split: &split, leaves: &leaves };
        let a = APRON;
        let tunnel = |y: usize, z: usize| (a + 28..a + 32).contains(&y) && (a + 28..a + 32).contains(&z);
        let shaft = |x: usize, y: usize| (a + 28..a + 32).contains(&x) && (a + 28..a + 32).contains(&y);
        let straight = buffer(|_, y, z| !tunnel(y, z));
        let corner = buffer(|x, y, z| !((tunnel(y, z) && x <= a + 32) || (shaft(x, y) && z <= a + 32)));
        let back = buffer(|x, y, z| !(shaft(x, y) && z >= a + 28) && !(tunnel(y, z) && x <= a + 32));
        for b in [2, 4] {
            let of = |buf: &atlas_voxel::VoxelBuffer| ZoneFaces::of_masks(&Masks::of_buffer(buf), b);
            let mut faces: HashMap<NodeKey, ZoneFaces> = leaves.iter().map(|&k| (k, ZoneFaces::uniform(b, true))).collect();
            let at = |x: i32, z: i32| NodeKey { level: 0, index: IVec3::new(x, 0, z) };
            for x in 0..3 {
                faces.insert(at(x, 1), of(&straight));
                faces.insert(at(x, 0), of(&straight));
            }
            faces.insert(at(3, 1), of(&corner));
            faces.insert(at(3, 0), of(&back));
            let eye = at(0, 1).min().as_vec3() + Vec3::new(10.0, 30.0, 30.0);
            let r = Vec3::splat(0.25);
            let reach = zone_walk((eye - r, eye + r), &tree, b, |k| faces.get(&k).copied()).expect("in the tree");
            // Along the tunnel, and round the corner into (3, 0, 0).
            assert!(!reach.of(at(2, 1)).is_empty() && !reach.of(at(3, 1)).is_empty() && !reach.of(at(3, 0)).is_empty(), "{b}");
            // Not back along −x: the far leg behind the wall.
            assert!(reach.of(at(2, 0)).is_empty() && reach.of(at(1, 0)).is_empty(), "{b}");
            assert!(reach.of(at(3, 2)).is_empty(), "{b}");
            // Finer zones follow the tunnel closer: fewer of the tunnel's
            // node are reached.
            if b == 4 {
                assert!(reach.of(at(1, 1)).len() < 64 / 2, "{}", reach.of(at(1, 1)).len());
            }
            assert!(zone_walk((Vec3::splat(-500.0), Vec3::splat(-499.0)), &tree, b, |k| faces.get(&k).copied()).is_none());
        }
        let none: HashSet<NodeKey> = HashSet::default();
        assert!(zone_walk((Vec3::ZERO, Vec3::ONE), &Tree { split: &none, leaves: &none }, 2, |_| None).is_none());
    }

    #[test]
    fn a_face_counts_for_the_side_that_calls_it_full() {
        // A level-1 node calls its −x face full; the level-0 nodes beside it
        // are open. From the fine side the walk crosses into it; from inside
        // the coarse node it stops at the face.
        let mut leaves = HashSet::default();
        let mut split = HashSet::default();
        let coarse = NodeKey { level: 1, index: IVec3::new(1, 0, 0) };
        leaves.insert(coarse);
        let parent = NodeKey { level: 1, index: IVec3::ZERO };
        leaves.extend(parent.children());
        split.insert(parent);
        let mut k = parent;
        while k.level < atlas_world::lod::LEVELS - 1 {
            k = atlas_world::lod::ancestor(k, k.level + 1);
            split.insert(k);
        }
        let tree = Tree { split: &split, leaves: &leaves };
        for b in [2, 4] {
            let wall = ZoneFaces::of_masks(&Masks::of_buffer(&buffer(|x, _, _| x == APRON)), b);
            let faces = |k: NodeKey| if k == coarse { Some(wall) } else { Some(ZoneFaces::uniform(b, false)) };
            let r = Vec3::splat(0.25);
            let fine_eye = NodeKey { level: 0, index: IVec3::ZERO }.min().as_vec3() + 20.0;
            let reach = zone_walk((fine_eye - r, fine_eye + r), &tree, b, faces).unwrap();
            assert!(!reach.of(coarse).is_empty(), "{b}: from the fine side the walk crosses");
            let coarse_eye = coarse.min().as_vec3() + Vec3::new(80.0, 20.0, 20.0);
            let reach = zone_walk((coarse_eye - r, coarse_eye + r), &tree, b, faces).unwrap();
            assert!(parent.children().iter().all(|c| reach.of(*c).is_empty()), "{b}: from the coarse side it stops");
        }
    }
}
