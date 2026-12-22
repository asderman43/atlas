use super::*;
use crate::{
    occlusion::{cave_walk, dense_spaces, masks_meet, sky_spaces, tests::flat, Face},
    packed::tests::{mixed_scene, mixed_tree, rng},
    regions::SampleSpaces,
};
use bevy_platform::collections::HashSet;

fn random_face(r: &mut impl FnMut() -> f32, density: f32) -> Face {
    std::array::from_fn(|_| (0..CELLS).filter(|_| r() < density).fold(0, |a, b| a | 1 << b))
}

/// Bits gathered by [`compact`] are the coarse cells of the fine ones.
#[test]
fn compact_gathers_fine_bits_onto_coarse_cells() {
    let mut r = rng(3);
    for g in 1..=3u32 {
        for off in [0u32, 60, 120, 180, 240, 300, 360, 420].into_iter().filter(|&o| o < 60 << g) {
            for _ in 0..50 {
                let row = random_face(&mut r, 0.05)[0];
                let want = (0..CELLS).filter(|j| row >> j & 1 != 0).fold(0u64, |a, j| a | 1 << ((off + j as u32) >> g));
                assert_eq!(compact(row, off, g), want, "g {g} off {off} row {row:x}");
            }
        }
    }
}

/// A fine face projected onto a coarse one meets a coarse mask exactly when
/// `masks_meet` says so, at gaps 1–3, on every face and offset.
#[test]
fn projection_meets_as_masks_meet() {
    let mut r = rng(9);
    let mut scratch = [0u64; CELLS];
    let (mut yes, mut no) = (0, 0);
    for gap in 1..=3u8 {
        let coarse = NodeKey { level: gap, index: IVec3::new(-1, 0, 2) };
        let n = 1 << gap;
        for f in 0..FACES {
            let (axis, (u, v)) = (f / 2, face_axes(f));
            for _ in 0..12 {
                let mut index = coarse.index * n;
                index[u] += (r() * n as f32) as i32;
                index[v] += (r() * n as f32) as i32;
                index[axis] = if f % 2 == 0 { coarse.index[axis] * n - 1 } else { (coarse.index[axis] + 1) * n };
                let fine = NodeKey { level: 0, index };
                let (a, b) = (random_face(&mut r, 0.02), random_face(&mut r, 0.02));
                let Some(r0) = a.iter().position(|&x| x != 0) else { continue };
                let r1 = CELLS - a.iter().rev().position(|&x| x != 0).unwrap();
                let range = project(Rows { r0, rows: &a[r0..r1] }, fine, coarse, opposite(f), &mut scratch);
                let got = Rows { r0: range.start, rows: &scratch[range] }.meets(Rows { r0: 0, rows: &b });
                assert_eq!(got, masks_meet(fine, opposite(f), &a, coarse, &b), "gap {gap} face {f}");
                if got { yes += 1 } else { no += 1 }
            }
        }
    }
    assert!(yes > 10 && no > 10, "{yes} meeting, {no} not: the test proves little");
}

fn same_as_the_walk(tree: &Tree, data: &HashMap<NodeKey, CullData>, starts: &[(Vec3, Option<Space>)]) {
    let g = SpaceGraph::new(tree, data);
    let dense = dense_spaces(data);
    for &(eye, start) in starts {
        let want = cave_walk(eye, tree, &dense, start).expect("in the tree");
        let got = g.to_reached(&g.cave_walk(eye, start).expect("in the tree"));
        assert_eq!(got.nodes, want.nodes, "eye {eye}: leaves");
        assert_eq!(got.spaces, want.spaces, "eye {eye}: spaces");
    }
    assert_eq!(g.to_reached(&g.sky_walk()).spaces, sky_spaces(tree, data, &dense), "sky");
}

/// The graph's walk reaches exactly what today's walk reaches, on exact
/// spaces by samples: across changes of one and two levels, with sky
/// leaves and a leaf without data, from the eye's space and from none.
#[test]
fn the_graph_walk_is_todays_walk() {
    let (split, leaves) = mixed_tree();
    let tree = Tree { split: &split, leaves: &leaves };
    let mut r = rng(31);
    let extent = Vec3::new(480.0, 240.0, 240.0);
    let tubes: Vec<(Vec3, Vec3, f32)> = (0..24).map(|_| (Vec3::new(r(), r(), r()) * extent, Vec3::new(r(), r(), r()) * extent, 1.0 + 4.0 * r())).collect();
    let balls: Vec<(Vec3, f32)> = (0..12).map(|_| (Vec3::new(r(), r(), r()) * extent, r() * 14.0 + 4.0)).collect();
    let rock = |p: Vec3| {
        let t = tubes
            .iter()
            .map(|(a, b, r)| {
                let ab = *b - *a;
                let h = ((p - *a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                p.distance(*a + ab * h) - r
            })
            .fold(f32::INFINITY, f32::min);
        let b = balls.iter().map(|(c, r)| p.distance(*c) - r).fold(f32::INFINITY, f32::min);
        t.min(b).min(150.0 + 25.0 * (p.x * 0.02).sin() * (p.z * 0.03).cos() - p.y)
    };
    let (data, samples) = mixed_scene(&rock, &leaves);
    let mut starts = Vec::new();
    for _ in 0..60 {
        let eye = Vec3::new(r(), r(), r()) * (extent - 8.0) + 4.0;
        let home = tree.leaf_at(eye.floor().as_ivec3()).expect("in the tree");
        let start = samples.get(&home).and_then(|s| s.space_at(((eye.floor().as_ivec3() - home.min()) / home.step()).as_uvec3()));
        starts.push((eye, start));
        starts.push((eye, None));
    }
    same_as_the_walk(&tree, &data, &starts);
}

/// The same on level-0 nodes of noise: many spaces, many links.
#[test]
fn the_graph_walk_is_todays_walk_in_noise() {
    let (lo, hi) = (IVec3::ZERO, IVec3::new(3, 2, 3));
    let (split, leaves) = flat(lo, hi);
    let tree = Tree { split: &split, leaves: &leaves };
    let mut r = rng(8);
    let blobs: Vec<(Vec3, f32)> = (0..400).map(|_| (Vec3::new(r() * 180.0, r() * 120.0, r() * 180.0), 1.0 + r() * 5.0)).collect();
    let rock = |p: Vec3| blobs.iter().map(|(c, r)| r - p.distance(*c)).fold(f32::NEG_INFINITY, f32::max).max(1.5 - (p.y - 60.0).abs()) ;
    let leaves_set: HashSet<NodeKey> = leaves.clone();
    let (data, samples) = mixed_scene(&|p| -rock(p), &leaves_set);
    let starts: Vec<(Vec3, Option<Space>)> = (0..40)
        .map(|_| {
            let eye = Vec3::new(r() * 172.0 + 4.0, r() * 112.0 + 4.0, r() * 172.0 + 4.0);
            let home = NodeKey::holding(eye.floor().as_ivec3(), 0);
            (eye, samples.get(&home).and_then(|s: &SampleSpaces| s.space_at((eye.floor().as_ivec3() - home.min()).as_uvec3())))
        })
        .collect();
    same_as_the_walk(&tree, &data, &starts);
}

/// Updates: leaves rebuilt (other spaces, a new `Arc`), the level-2 leaf
/// split into level 1, a block of level-0 leaves merged into level 1, and
/// back, round after round (so dead blocks are compacted): after each, the
/// walk and the sky walk are today's on the tree and data as they are.
#[test]
fn updates_walk_as_today() {
    use atlas_world::lod::ancestor;
    let base_tree = mixed_tree();
    let split_two = {
        let (mut split, mut leaves) = base_tree.clone();
        let p = NodeKey { level: 2, index: IVec3::new(1, 0, 0) };
        leaves.remove(&p);
        split.insert(p);
        leaves.extend(p.children());
        (split, leaves)
    };
    let merged_one = {
        let (mut split, mut leaves) = base_tree.clone();
        let p = NodeKey { level: 1, index: IVec3::new(1, 1, 1) };
        leaves.retain(|k| !(k.level == 0 && ancestor(*k, 1) == p));
        split.remove(&p);
        leaves.insert(p);
        (split, leaves)
    };
    let trees = [base_tree, split_two, merged_one];
    let all: HashSet<NodeKey> = trees.iter().flat_map(|t| t.1.iter().copied()).collect();
    let mut r = rng(57);
    let extent = Vec3::new(480.0, 240.0, 240.0);
    let tubes: Vec<(Vec3, Vec3, f32)> = (0..20).map(|_| (Vec3::new(r(), r(), r()) * extent, Vec3::new(r(), r(), r()) * extent, 1.0 + 4.0 * r())).collect();
    let rock = |p: Vec3| {
        tubes
            .iter()
            .map(|(a, b, r)| {
                let ab = *b - *a;
                let h = ((p - *a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                p.distance(*a + ab * h) - r
            })
            .fold(f32::INFINITY, f32::min)
            .min(150.0 + 25.0 * (p.x * 0.02).sin() * (p.z * 0.03).cos() - p.y)
    };
    let (base, samples) = mixed_scene(&rock, &all);
    let mut current: HashMap<NodeKey, CullData> = base.clone();
    let mut graph = SpaceGraph::default();
    let (mut compacted, mut kept) = (0, 0);
    for round in 0..18 {
        let (split, leaves) = &trees[round % 3];
        let tree = Tree { split, leaves };
        // Some leaves rebuilt: their spaces rounded to tiles, or back.
        for (j, k) in leaves.iter().enumerate() {
            if (j * 7 + round * 3) % 11 == 0 {
                if let Some(d) = base.get(k) {
                    let mut d = d.clone();
                    if round % 2 == 0 {
                        let spaces: Vec<Space> = d.occlusion.spaces.dense().iter().map(|s| crate::packed::coarsened(s, 4)).collect();
                        d.occlusion.spaces = Arc::new(Spaces::pack(&spaces));
                    }
                    current.insert(*k, d);
                }
            }
        }
        let data: HashMap<NodeKey, CullData> = leaves.iter().filter_map(|k| current.get(k).map(|d| (*k, d.clone()))).collect();
        let stats = graph.update(&tree, &data);
        compacted += stats.compacted as usize;
        kept += leaves.len() - stats.packed;
        let dense = dense_spaces(&data);
        assert_eq!(graph.to_reached(&graph.sky_walk()).spaces, sky_spaces(&tree, &data, &dense), "round {round}: sky");
        for _ in 0..8 {
            let eye = Vec3::new(r(), r(), r()) * (extent - 8.0) + 4.0;
            let home = tree.leaf_at(eye.floor().as_ivec3()).expect("in the tree");
            let start = samples.get(&home).and_then(|s| s.space_at(((eye.floor().as_ivec3() - home.min()) / home.step()).as_uvec3()));
            let want = cave_walk(eye, &tree, &dense, start).expect("in the tree");
            let got = graph.to_reached(&graph.cave_walk(eye, start).expect("in the tree"));
            assert_eq!(got.nodes, want.nodes, "round {round} eye {eye}: leaves");
            assert_eq!(got.spaces, want.spaces, "round {round} eye {eye}: spaces");
        }
    }
    assert!(compacted > 0 && kept > 100, "compacted {compacted} times, {kept} leaves kept: the test proves little");
}

/// A leaf rebuilt with the spaces it had (a new `Arc`) is left alone, once
/// and for all; one with other spaces is linked again with those round it.
#[test]
fn leaves_rebuilt_the_same_keep_their_links() {
    let (split, leaves) = mixed_tree();
    let tree = Tree { split: &split, leaves: &leaves };
    let rock = |p: Vec3| (p.distance(Vec3::new(200.0, 60.0, 100.0)) - 30.0).min(150.0 - p.y);
    let (mut data, _) = mixed_scene(&rock, &leaves);
    let mut graph = SpaceGraph::new(&tree, &data);
    let before = (graph.recs.len(), graph.links.clone(), graph.portals.clone());
    for d in data.values_mut() {
        d.occlusion.spaces = Arc::new((*d.occlusion.spaces).clone());
    }
    let stats = graph.update(&tree, &data);
    assert_eq!((stats.packed, stats.relinked, stats.same), (0, 0, data.len()));
    assert_eq!((graph.recs.len(), graph.links.clone(), graph.portals.clone()), before);
    // Known by its new `Arc` from then on.
    assert_eq!(graph.update(&tree, &data).same, 0);
    // One made solid.
    let key = *data.iter().find(|(_, d)| !d.occlusion.spaces.is_empty()).expect("an open leaf").0;
    data.get_mut(&key).unwrap().occlusion.spaces = Spaces::none();
    let stats = graph.update(&tree, &data);
    assert_eq!((stats.packed, stats.same), (1, 0));
    assert!(stats.relinked > 1);
    let dense = dense_spaces(&data);
    assert_eq!(graph.to_reached(&graph.sky_walk()).spaces, sky_spaces(&tree, &data, &dense));
}
