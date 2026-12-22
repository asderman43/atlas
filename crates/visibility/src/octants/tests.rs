use super::*;
use crate::{
    occlusion::tests::{buffer, flat},
    regions::Regions,
    zones::ZoneFaces,
};
use atlas_mesh::flying_edges;
use atlas_voxel::{density_from_distance, Material, Sample, VoxelBuffer};
use atlas_world::terrain::CHUNK;
use bevy_platform::collections::HashSet;

fn rng(mut seed: u64) -> impl FnMut() -> f32 {
    move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f32 / (1u64 << 53) as f32
    }
}

/// Fields with many saddles: per-sample noise at two fills, smoothed blobs,
/// and a generated node with caves, and dense noise.
fn fields() -> Vec<VoxelBuffer> {
    let mut out = Vec::new();
    // Sparse, so some lines get through an octant.
    for (seed, fill) in [(7u64, 0.03f32), (11, 0.08)] {
        let mut r = rng(seed);
        out.push(VoxelBuffer::from_fn(CHUNK, |_, _, _| {
            let d = if r() < fill { 1.5 } else { -1.5 };
            Sample::new(density_from_distance(d), Material::Stone)
        }));
    }
    let mut r = rng(3);
    let blobs: Vec<(Vec3, f32)> = (0..90).map(|_| (Vec3::new(r(), r(), r()) * CHUNK as f32, 2.0 + 6.0 * r())).collect();
    out.push(VoxelBuffer::from_fn(CHUNK, |x, y, z| {
        let p = Vec3::new(x as f32, y as f32, z as f32);
        let d = blobs.iter().map(|(c, r)| p.distance(*c) - r).fold(f32::INFINITY, f32::min);
        Sample::new(density_from_distance(d.clamp(-2.0, 2.0) + 0.3 * (p.x * 1.7 + p.z * 2.3).sin()), Material::Stone)
    }));
    let mut r = rng(5);
    out.push(VoxelBuffer::from_fn(CHUNK, |_, _, _| Sample::new(density_from_distance(if r() < 0.5 { 1.5 } else { -1.5 }), Material::Stone)));
    let key = NodeKey { level: 0, index: IVec3::new(24, -1, 20) };
    let generator = atlas_world::generator::WorldGen::default();
    out.push(atlas_world::lod::node_buffer(key, &generator, &atlas_world::edits::Overlay::default(), &atlas_world::lod::BoundsCache::default()).expect("a node with caves"));
    out
}

/// Components against a flood fill of the empty samples, a step along one
/// axis at a time.
#[test]
fn components_are_the_six_connected_empty_samples() {
    for (f, b) in fields().iter().enumerate() {
        let masks = Masks::of_buffer(b);
        for (lo, n) in [(UVec3::splat(APRON as u32), HALF), (UVec3::new(APRON as u32 + 30, APRON as u32, APRON as u32 + 30), HALF), (UVec3::splat(APRON as u32), CELLS)] {
            let comps = Components::of_box(&masks, lo, n);
            let s = n + 1;
            let idx = |p: UVec3| p.x as usize + s * (p.y as usize + s * p.z as usize);
            let empty = |p: UVec3| !b.get((lo.x + p.x) as usize, (lo.y + p.y) as usize, (lo.z + p.z) as usize).is_solid();
            let mut label = vec![u32::MAX; s * s * s];
            let mut count = 0;
            for i in 0..s * s * s {
                let p = UVec3::new((i % s) as u32, (i / s % s) as u32, (i / (s * s)) as u32);
                if !empty(p) || label[i] != u32::MAX {
                    continue;
                }
                let mut faces = 0u8;
                label[i] = count;
                let mut stack = vec![p];
                while let Some(p) = stack.pop() {
                    for a in 0..3 {
                        faces |= ((p[a] == 0) as u8) << face(a, false) | ((p[a] == n as u32) as u8) << face(a, true);
                    }
                    // The fill's component is the labelling's, one for one.
                    let c = comps.at(p).expect("empty");
                    assert_eq!(c, comps.at(UVec3::new((i % s) as u32, (i / s % s) as u32, (i / (s * s)) as u32)).unwrap(), "field {f}: {p} split from its fill");
                    for a in 0..3 {
                        for d in [-1i32, 1] {
                            let q = p.as_ivec3() + IVec3::AXES[a] * d;
                            if q.cmplt(IVec3::ZERO).any() || q.cmpge(IVec3::splat(s as i32)).any() {
                                continue;
                            }
                            let q = q.as_uvec3();
                            if empty(q) && label[idx(q)] == u32::MAX {
                                label[idx(q)] = count;
                                stack.push(q);
                            }
                        }
                    }
                }
                assert_eq!(comps.faces[comps.at(p).unwrap() as usize], faces, "field {f}: faces of {p}");
                count += 1;
            }
            assert_eq!(comps.len(), count as usize, "field {f}: components");
        }
    }
}

/// A wall of samples on the diagonal x + y = c touches itself only at
/// corners: two components, which today's open cells join.
#[test]
fn a_diagonal_seam_splits_what_cells_join() {
    let a = APRON;
    let c = 2 * a + 30;
    let b = buffer(|x, y, _| x + y == c);
    let masks = Masks::of_buffer(&b);
    let comps = Components::of_box(&masks, UVec3::splat(a as u32), CELLS);
    assert_eq!(comps.len(), 2);
    assert_eq!(Regions::of_masks(&masks).spaces.len(), 1, "cells join both sides");
    let samples = crate::regions::SampleSpaces::of_masks(&masks);
    assert_eq!(samples.spaces.len(), 2, "samples keep them apart");
    assert_eq!(&*samples.meshed(&masks, crate::pieces::ALL_PIECES), &[0, 1], "the wall's triangles face both");
    // An eye's cell on the wall has corners on both sides: both spaces.
    let eye = samples.space_at(UVec3::new(10, 19, 5)).unwrap();
    assert!(eye.touches(0) && eye.touches(1));
    // Octant (0, 0, 0): the wall runs corner to corner; below it −x, −y,
    // above +x, +y. No line crosses it, but open squares straddle it.
    let (tight, touch, open) = (OctantLinks::of_masks(&masks, Rule::Tight), OctantLinks::of_masks(&masks, Rule::Touch), OctantLinks::of_masks(&masks, Rule::Open));
    for signs in [[true, true, true], [true, true, false]] {
        assert!(!tight.joins(0, signs, 0, 0) && !tight.joins(0, signs, 1, 1) && !tight.joins(0, signs, 0, 1) && !tight.joins(0, signs, 1, 0), "{signs:?}");
        assert!(!touch.joins(0, signs, 0, 0));
        assert!(open.joins(0, signs, 0, 0), "{signs:?}: open squares straddle the wall");
        // Along z on either side.
        assert!(tight.joins(0, signs, 2, 2));
    }
    // Octant (1, 0, 0) lies above the wall's end at x = a + 30: open.
    assert_eq!(tight.count_of(1), 36);
}

/// A tunnel from −x to +x that turns back along x: no monotone chain
/// joins its ends; a straight one does.
#[test]
fn a_line_cannot_turn_back() {
    let a = APRON;
    // Legs in octant (0, 0, 0), 4 cells wide in x and y, z 13..17 (local).
    let legs = [((0, 4), (14, 8)), ((10, 4), (14, 22)), ((2, 18), (14, 22)), ((2, 18), (6, 28)), ((2, 24), (70, 28))];
    let air = |x: usize, y: usize, z: usize, legs: &[((i32, i32), (i32, i32))]| {
        let (x, y, z) = (x as i32 - a as i32, y as i32 - a as i32, z as i32 - a as i32);
        (13..=17).contains(&z) && legs.iter().any(|&((x0, y0), (x1, y1))| (x0..=x1).contains(&x) && (y0..=y1).contains(&y)) || x < 0 && (13..=17).contains(&z) && (4..=8).contains(&y)
    };
    let u = Masks::of_buffer(&buffer(|x, y, z| !air(x, y, z, &legs)));
    let straight = Masks::of_buffer(&buffer(|x, y, z| !air(x, y, z, &[((0, 4), (32, 8))])));
    for rule in [Rule::Open, Rule::Tight] {
        let (u, s) = (OctantLinks::of_masks(&u, rule), OctantLinks::of_masks(&straight, rule));
        for set in 0..4 {
            let signs = [true, set & 1 == 0, set & 2 == 0];
            assert!(!u.joins(0, signs, 0, 0), "{rule:?} {signs:?}: the U joins −x to +x");
            assert!(s.joins(0, signs, 0, 0), "{rule:?} {signs:?}: the straight tunnel");
        }
        // Into octant (1, 0, 0) the last leg runs straight on.
        assert!(u.joins(1, [true; 3], 0, 0));
    }
}

/// Tight ⊆ Touch ⊆ Open, and a full face links nothing.
#[test]
fn rules_nest_and_full_faces_block() {
    for b in fields().iter().chain([&buffer(|x, _, _| x == APRON + 30), &buffer(|_, _, _| true), &buffer(|_, _, _| false)]) {
        let masks = Masks::of_buffer(b);
        let [tight, touch, open] = [Rule::Tight, Rule::Touch, Rule::Open].map(|r| OctantLinks::of_masks(&masks, r));
        let full = ZoneFaces::of_masks(&masks, 2);
        for o in 0..8 {
            assert_eq!(tight.0[o] & !touch.0[o], 0);
            assert_eq!(touch.0[o] & !open.0[o], 0);
            for set in 0..8 {
                let signs = [set & 1 == 1, set & 2 == 2, set & 4 == 4];
                for e in 0..3 {
                    for x in 0..3 {
                        let entry_face = face(e, !signs[e]);
                        let exit_face = face(x, signs[x]);
                        if full.face_full(o, entry_face) || full.face_full(o, exit_face) {
                            assert!(!open.joins(o, signs, e, x), "octant {o} {signs:?}: a link through a full face");
                        }
                    }
                }
            }
        }
    }
}

/// Soundness, brute force: lines through an octant from an empty sample,
/// both ways, that meet no triangle of the node's mesh: the octant links
/// the face where the line enters to the face where it leaves.
#[test]
fn open_lines_are_linked() {
    let mut r = rng(99);
    let mut tested = 0;
    for (f, b) in fields().iter().enumerate() {
        let masks = Masks::of_buffer(b);
        let links = OctantLinks::of_masks(&masks, Rule::Tight);
        let surface = flying_edges::mesh_chunk(b);
        let tris: Vec<[Vec3; 3]> = surface.triangles().collect();
        let mut cells: HashMap<IVec3, Vec<u32>> = HashMap::default();
        for (i, t) in tris.iter().enumerate() {
            let (lo, hi) = (t[0].min(t[1]).min(t[2]).floor().as_ivec3(), t[0].max(t[1]).max(t[2]).floor().as_ivec3());
            for z in lo.z..=hi.z {
                for y in lo.y..=hi.y {
                    for x in lo.x..=hi.x {
                        cells.entry(IVec3::new(x, y, z)).or_default().push(i as u32);
                    }
                }
            }
        }
        // Whether the segment p..q meets a triangle (generously).
        let blocked = |p: Vec3, q: Vec3| {
            let d = q - p;
            let steps = (d.length() / 0.25) as usize + 2;
            let mut seen: HashSet<u32> = HashSet::default();
            for s in 0..=steps {
                let at = p + d * (s as f32 / steps as f32);
                for c in 0..8 {
                    let cell = (at + Vec3::new([-0.1, 0.1][c & 1], [-0.1, 0.1][c >> 1 & 1], [-0.1, 0.1][c >> 2])).floor().as_ivec3();
                    for &i in cells.get(&cell).map_or(&[][..], |v| &v[..]) {
                        if seen.insert(i) && crate::shadows::tests::ray_triangle(p, d, tris[i as usize]).is_some_and(|t| t < 1.0 + 1e-4) {
                            return true;
                        }
                    }
                }
            }
            false
        };
        let mut found = 0;
        for _ in 0..4000 {
            let o = (r() * 8.0) as usize % 8;
            let lo = (UVec3::splat(APRON as u32) + zone_index(2, o) * HALF as u32).as_vec3();
            let hi = lo + HALF as f32;
            let s0 = lo + Vec3::new((1.0 + r() * 29.0).floor(), (1.0 + r() * 29.0).floor(), (1.0 + r() * 29.0).floor());
            if b.get(s0.x as usize, s0.y as usize, s0.z as usize).is_solid() {
                continue;
            }
            let d = Vec3::new(r() - 0.5, r() - 0.5, r() - 0.5).normalize();
            // How far the line runs inside the box each way.
            let out = |d: Vec3| (0..3).map(|a| if d[a] > 0.0 { (hi[a] - s0[a]) / d[a] } else { (lo[a] - s0[a]) / d[a] }).fold(f32::INFINITY, f32::min);
            let axis_of = |d: Vec3| (0..3).min_by(|&a, &b| {
                let t = |a: usize| if d[a] > 0.0 { (hi[a] - s0[a]) / d[a] } else { (lo[a] - s0[a]) / d[a] };
                t(a).total_cmp(&t(b))
            }).unwrap();
            let (p, q) = (s0 - d * out(-d), s0 + d * out(d));
            if blocked(s0, p) || blocked(s0, q) {
                continue;
            }
            found += 1;
            let signs = [d.x > 0.0, d.y > 0.0, d.z > 0.0];
            let (entry, exit) = (axis_of(-d), axis_of(d));
            assert!(links.joins(o, signs, entry, exit), "field {f}, octant {o}: an open line from {p} to {q} ({signs:?}, axis {entry} to {exit}) unlinked");
        }
        println!("field {f}: {found} open lines");
        tested += found;
    }
    assert!(tested > 1000, "{tested} lines");
}

/// A tunnel along x through nodes (0..4, 0, 1) turns −z into node
/// (3, 0, 0), then back −x towards the eye: a U (as the zone walk's test).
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
    let of = |buf: &VoxelBuffer| OctantLinks::of_masks(&Masks::of_buffer(buf), Rule::Tight);
    let mut links: HashMap<NodeKey, OctantLinks> = leaves.iter().map(|&k| (k, OctantLinks::uniform(true))).collect();
    let at = |x: i32, z: i32| NodeKey { level: 0, index: IVec3::new(x, 0, z) };
    for x in 0..3 {
        links.insert(at(x, 1), of(&straight));
        links.insert(at(x, 0), of(&straight));
    }
    links.insert(at(3, 1), of(&corner));
    links.insert(at(3, 0), of(&back));
    let eye = at(0, 1).min().as_vec3() + Vec3::new(10.0, 30.0, 30.0);
    let r = Vec3::splat(0.25);
    let reach = link_walk((eye - r, eye + r), &tree, |k| links.get(&k).copied()).expect("in the tree");
    assert!(!reach.of(at(2, 1)).is_empty() && !reach.of(at(3, 1)).is_empty() && !reach.of(at(3, 0)).is_empty());
    assert!(reach.of(at(2, 0)).is_empty() && reach.of(at(1, 0)).is_empty() && reach.of(at(3, 2)).is_empty());
    // Along the straight tunnel only the octants it runs through (y and z
    // straddle the middle: all four round the axis, none other).
    assert_eq!(reach.of(at(1, 1)).len(), 8);
    assert!(link_walk((Vec3::splat(-500.0), Vec3::splat(-499.0)), &tree, |k| links.get(&k).copied()).is_none());
}

/// Two caves in one octant, side by side: one joins −x to +y, the other −y
/// to +x. The zone walk passes from −x to +x; the links don't.
#[test]
fn links_keep_caves_apart_where_full_faces_cannot() {
    let (split, leaves) = flat(IVec3::new(0, 0, 0), IVec3::new(3, 1, 1));
    let tree = Tree { split: &split, leaves: &leaves };
    let a = APRON;
    // Node (1, 0, 0), octant (0, 0, 0), z 10..14: a cave in from −x
    // turning up out through +y at x 4..8, and one in from −y turning out
    // through +x at y 4..8 (the bend at x 20..24). The middle x plane is
    // open at y 4..8; the low x plane at y 20..24.
    let air = |x: usize, y: usize, z: usize| {
        let (x, y, z) = (x as i32 - a as i32, y as i32 - a as i32, z as i32 - a as i32);
        let band = (10..=14).contains(&z);
        let one = (x <= 8 && (20..=24).contains(&y)) || ((4..=8).contains(&x) && y >= 20);
        let two = ((20..=24).contains(&x) && y <= 8) || (x >= 20 && (4..=8).contains(&y));
        band && (one || two)
    };
    let mid = buffer(|x, y, z| !air(x, y, z));
    // Nodes 0 and 2: a hall open along x over the whole octant row.
    let hall = buffer(|_, y, z| !((a + 2..a + 28).contains(&y) && (a + 2..a + 28).contains(&z)));
    let at = |x: i32| NodeKey { level: 0, index: IVec3::new(x, 0, 0) };
    let tight: HashMap<NodeKey, OctantLinks> = [(at(0), &hall), (at(1), &mid), (at(2), &hall)].into_iter().map(|(k, b)| (k, OctantLinks::of_masks(&Masks::of_buffer(b), Rule::Tight))).collect();
    let zones: HashMap<NodeKey, ZoneFaces> = [(at(0), &hall), (at(1), &mid), (at(2), &hall)].into_iter().map(|(k, b)| (k, ZoneFaces::of_masks(&Masks::of_buffer(b), 2))).collect();
    let eye = at(0).min().as_vec3() + Vec3::new(10.0, 15.0, 15.0);
    let r = Vec3::splat(0.25);
    let by_links = link_walk((eye - r, eye + r), &tree, |k| tight.get(&k).copied()).unwrap();
    let by_faces = crate::zones::zone_walk((eye - r, eye + r), &tree, 2, |k| zones.get(&k).copied()).unwrap();
    assert!(by_faces.has(at(2), 0), "full faces: open on both sides, so through");
    assert!(!by_links.has(at(2), 0), "links: no cave joins −x to +x");
    assert!(by_links.has(at(1), 0));
}

#[test]
fn across_a_change_of_level_every_exit_is_open() {
    // A level-1 node beside level-0 ones. Its octants facing them are rock
    // but for a cave along z: nothing links from −x. Entered from the fine
    // side they are entered from anywhere, and left through +x into the
    // open octants beyond and the next node.
    let mut leaves = HashSet::default();
    let mut split = HashSet::default();
    let coarse = NodeKey { level: 1, index: IVec3::new(1, 0, 0) };
    leaves.insert(coarse);
    leaves.insert(NodeKey { level: 1, index: IVec3::new(2, 0, 0) });
    let parent = NodeKey { level: 1, index: IVec3::ZERO };
    leaves.extend(parent.children());
    split.insert(parent);
    for start in [parent, coarse, NodeKey { level: 1, index: IVec3::new(2, 0, 0) }] {
        let mut k = start;
        while k.level < atlas_world::lod::LEVELS - 1 {
            k = atlas_world::lod::ancestor(k, k.level + 1);
            split.insert(k);
        }
    }
    let tree = Tree { split: &split, leaves: &leaves };
    let a = APRON;
    let cave = OctantLinks::of_masks(&Masks::of_buffer(&buffer(|x, y, _| x < a + 30 && !((a + 10..a + 14).contains(&x) && (a + 10..a + 14).contains(&y)))), Rule::Tight);
    assert!(!cave.joins(0, [true; 3], 0, 0));
    let links = |k: NodeKey| if k == coarse { Some(cave) } else { Some(OctantLinks::uniform(false)) };
    let r = Vec3::splat(0.25);
    let fine_eye = NodeKey { level: 0, index: IVec3::ZERO }.min().as_vec3() + 20.0;
    let reach = link_walk((fine_eye - r, fine_eye + r), &tree, links).unwrap();
    assert!(reach.has(coarse, 0) && !reach.of(NodeKey { level: 1, index: IVec3::new(2, 0, 0) }).is_empty());
}

/// Brute force over the scenes of the zone walk's test (caves, ground over
/// caves, pierced slabs): a triangle in an octant the walk doesn't reach
/// is behind another triangle from every eye of the box.
#[test]
fn unreached_octants_hold_nothing_in_sight() {
    use crate::shadows::tests::Scene;
    let mut r = rng(2024);
    let (lo, hi) = (IVec3::new(0, 0, 0), IVec3::new(3, 2, 3));
    let extent = (hi * 60).as_vec3();
    let (mut checked, mut unreached_total) = (0, 0);
    for kind in 0..3 {
        let balls: Vec<(Vec3, f32)> = (0..30).map(|_| (Vec3::new(r(), r(), r()) * extent, r() * 10.0 + 3.0)).collect();
        let tubes: Vec<(Vec3, Vec3, f32)> = (0..10).map(|_| (Vec3::new(r(), r(), r()) * extent, Vec3::new(r(), r(), r()) * extent, r() * 3.0 + 2.0)).collect();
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
        let rock = |p: Vec3| match kind {
            0 => caves(p),
            1 => caves(p).min(60.0 + 25.0 * (p.x * 0.03).sin() * (p.z * 0.02).cos() - p.y),
            _ => {
                let slab = (2.0 - (p.x - 42.0).abs()).max(2.0 - (p.z - 112.0).abs());
                let shaft = balls.iter().take(6).map(|(c, r)| Vec2::new(p.y - c.y, p.z - c.z).length().min(Vec2::new(p.y - c.y, p.x - c.x).length()) - r * 0.4).fold(f32::INFINITY, f32::min);
                slab.min(-shaft).min(caves(p) + 1000.0)
            }
        };
        let scene = Scene::new(lo, hi, &rock);
        let (split, leaves) = flat(lo, hi);
        let tree = Tree { split: &split, leaves: &leaves };
        let links: HashMap<NodeKey, OctantLinks> = scene.nodes.iter().map(|(k, b)| (*k, OctantLinks::of_masks(&Masks::of_buffer(b), Rule::Tight))).collect();
        for round in 0..8 {
            let moves = [(Vec3::ZERO, Vec3::ZERO), (Vec3::splat(-0.6), Vec3::splat(0.6)), (Vec3::new(-5.0, -0.3, -0.3), Vec3::new(0.0, 0.3, 0.3))][round % 3];
            let Some(eye) = (0..200).map(|_| Vec3::new(r(), r(), r()) * (extent - 20.0) + 10.0).find(|&e| {
                let (a, b) = ((e + moves.0).floor().as_ivec3(), (e + moves.1).floor().as_ivec3() + 1);
                (a.z..=b.z).all(|z| (a.y..=b.y).all(|y| (a.x..=b.x).all(|x| rock(IVec3::new(x, y, z).as_vec3()) <= 0.0)))
            }) else {
                continue;
            };
            let reach = link_walk((eye + moves.0, eye + moves.1), &tree, |k| links.get(&k).copied()).expect("in the scene");
            for (i, t) in scene.triangles.iter().enumerate() {
                let centre = (t[0] + t[1] + t[2]) / 3.0;
                let key = NodeKey::holding(centre.floor().as_ivec3(), 0);
                let local = ((centre - key.min().as_vec3()) / HALF as f32).floor().as_uvec3().min(UVec3::ONE);
                if reach.has(key, zone_of(2, local)) {
                    continue;
                }
                unreached_total += 1;
                if i % 7 != 0 {
                    continue;
                }
                checked += 1;
                let (a, b) = (eye + moves.0, eye + moves.1);
                for c in 0..9 {
                    let e = if c == 8 { eye } else { Vec3::new([a.x, b.x][c & 1], [a.y, b.y][c >> 1 & 1], [a.z, b.z][c >> 2]) };
                    assert!(scene.blocked(e, centre, i as u32), "scene {kind} round {round}: triangle at {centre} unreached, but in sight from {e}");
                }
            }
        }
    }
    assert!(checked > 500, "only {checked} unreached triangles checked of {unreached_total}: the test proves little");
}

/// Brute force for spaces by samples: in scenes of thin tunnels (a sample
/// or two wide, slanted, so they pinch diagonally), caves and ground, a
/// node whose meshed spaces the cave walk doesn't reach has every triangle
/// behind another from the eye. Today's spaces by cells too, as a control;
/// samples must hide at least as much.
#[test]
fn spaces_by_samples_hide_only_what_is_hidden() {
    use crate::{
        occlusion::cave_walk,
        regions::SampleSpaces,
        shadows::tests::Scene,
    };
    let mut r = rng(77);
    let (lo, hi) = (IVec3::new(0, 0, 0), IVec3::new(3, 2, 3));
    let extent = (hi * 60).as_vec3();
    let (mut checked, mut more) = (0, 0);
    for kind in 0..3 {
        let tubes: Vec<(Vec3, Vec3, f32)> = (0..40).map(|_| (Vec3::new(r(), r(), r()) * extent, Vec3::new(r(), r(), r()) * extent, if kind == 0 { 0.6 + 0.6 * r() } else { 2.0 + 3.0 * r() })).collect();
        let balls: Vec<(Vec3, f32)> = (0..25).map(|_| (Vec3::new(r(), r(), r()) * extent, r() * 8.0 + 3.0)).collect();
        let caves = |p: Vec3| {
            let t = tubes
                .iter()
                .map(|(a, b, r)| {
                    let ab = *b - *a;
                    let h = ((p - *a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                    p.distance(*a + ab * h) - r
                })
                .fold(f32::INFINITY, f32::min);
            let b = balls.iter().map(|(c, r)| p.distance(*c) - r).fold(f32::INFINITY, f32::min);
            if kind == 0 { t.min(b) } else { t }
        };
        // Thin tunnels and rooms under ground; thick ones with ground; and
        // thin tunnels in rock with a few rooms.
        let rock = |p: Vec3| match kind {
            1 => caves(p).min(70.0 + 20.0 * (p.x * 0.03).sin() * (p.z * 0.02).cos() - p.y),
            _ => caves(p).min(95.0 - p.y),
        };
        let scene = Scene::new(lo, hi, &rock);
        let (split, leaves) = flat(lo, hi);
        let tree = Tree { split: &split, leaves: &leaves };
        let samples: HashMap<NodeKey, (SampleSpaces, Box<[u16]>, Box<[u16]>)> = scene
            .nodes
            .iter()
            .map(|(k, b)| {
                let masks = Masks::of_buffer(b);
                let s = SampleSpaces::of_masks(&masks);
                let m = s.meshed(&masks, crate::pieces::ALL_PIECES);
                (*k, (s, m, Regions::of_masks(&masks).meshed(&masks, crate::pieces::ALL_PIECES)))
            })
            .collect();
        // Today's spaces by cells and spaces by samples, dense, for the
        // reference walk.
        let by_cells: crate::occlusion::DenseSpaces = scene.nodes.iter().map(|(k, b)| (*k, Regions::of_buffer(b).spaces.clone().into())).collect();
        let by_samples: crate::occlusion::DenseSpaces = samples.iter().map(|(k, s)| (*k, crate::graph::Spaces::pack(&s.0.spaces).with_mouths(&s.0.mouths).dense())).collect();
        for round in 0..10 {
            let Some(eye) = (0..400).map(|_| Vec3::new(r(), r(), r()) * (extent - 20.0) + 10.0).find(|&e| {
                let a = e.floor().as_ivec3();
                (0..8).all(|c| rock((a + IVec3::new(c & 1, c >> 1 & 1, c >> 2)).as_vec3()) <= 0.0) && (round % 2 == 0 || rock(e + Vec3::Y * 8.0) > 0.0)
            }) else {
                continue;
            };
            let home = NodeKey::holding(eye.floor().as_ivec3(), 0);
            let cell = (eye.floor().as_ivec3() - home.min()).as_uvec3();
            let cells_start = Regions::of_buffer(&scene.nodes.iter().find(|n| n.0 == home).unwrap().1).space_at(cell);
            let walk_cells = cave_walk(eye, &tree, &by_cells, cells_start).expect("in the scene");
            let walk_samples = cave_walk(eye, &tree, &by_samples, samples[&home].0.space_at(cell)).expect("in the scene");
            for (k, (_, by_s, by_c)) in &samples {
                let hidden_s = !walk_samples.sees_any(*k, by_s);
                let hidden_c = !walk_cells.sees_any(*k, by_c);
                assert!(!hidden_c || hidden_s, "scene {kind} round {round}: {k:?} hidden by cells, not samples");
                more += (hidden_s && !hidden_c) as usize;
                if !(hidden_s || hidden_c) {
                    continue;
                }
                for (i, t) in scene.triangles.iter().enumerate() {
                    let centre = (t[0] + t[1] + t[2]) / 3.0;
                    if NodeKey::holding(centre.floor().as_ivec3(), 0) != *k || i % 3 != 0 {
                        continue;
                    }
                    checked += 1;
                    assert!(scene.blocked(eye, centre, i as u32), "scene {kind} round {round}: {k:?} hidden (by {}), but its triangle at {centre} is in sight from {eye}", if hidden_c { "cells" } else { "samples" });
                }
            }
        }
    }
    println!("{checked} triangles checked, {more} nodes hidden only by samples");
    assert!(checked > 2000 && more > 0, "{checked} triangles checked, {more} nodes hidden only by samples: the test proves little");
}
