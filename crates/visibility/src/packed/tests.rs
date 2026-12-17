use super::*;
use crate::{
    occlusion::{cave_walk, sky_spaces, tests::flat, Occlusion},
    regions::SampleSpaces,
};
use atlas_mesh::Masks;
use atlas_voxel::{density_from_distance, Material, Sample, VoxelBuffer};
use atlas_world::{lod::ancestor, terrain::CHUNK};
use bevy_platform::collections::HashSet;

pub(crate) fn rng(mut seed: u64) -> impl FnMut() -> f32 {
    move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f32 / (1u64 << 53) as f32
    }
}

fn random_face(r: &mut impl FnMut() -> f32, density: f32) -> Face {
    std::array::from_fn(|_| (0..CELLS).filter(|_| r() < density).fold(0, |a, b| a | 1 << b))
}

#[test]
fn tiles_round_up_and_expand_back() {
    let mut r = rng(5);
    for t in [1, 2, 3, 4, 5, 6] {
        for density in [0.0, 0.0005, 0.01, 0.3] {
            let face = random_face(&mut r, density);
            let bits = tiles(&face, t);
            let back = expand(bits, t);
            // Every square still set, and the tiles of the expansion are
            // the tiles.
            assert!(face.iter().zip(&back).all(|(a, b)| a & !b == 0), "t {t}");
            assert_eq!(tiles(&back, t), bits);
            assert_eq!(bits == 0, face.iter().all(|&row| row == 0));
        }
    }
    // One square sets exactly its tile.
    let mut face = [0u64; CELLS];
    face[16] = 1 << 31;
    assert_eq!(tiles(&face, 4), 1 << (4 + 2));
    assert_eq!(tiles(&face, 6), 1 << (6 + 3));
}

fn check_packing<P: PackedSpace>(r: &mut impl FnMut() -> f32) {
    for round in 0..200 {
        let touched = round % 7;
        let space = Space { faces: std::array::from_fn(|f| if f < touched { random_face(r, 0.002) } else { [0; CELLS] }), pieces: (r() * (1 << 27) as f32) as PieceSet };
        let p = P::pack(&space);
        for f in 0..FACES {
            assert_eq!(p.face(f), tiles(&space.faces[f], P::T), "face {f}");
        }
        assert_eq!(p.pieces(), space.pieces);
        assert_eq!(p.dead_end(), touched_faces(&space) == 1);
    }
    let all = P::pack(&Space::ALL);
    assert!((0..FACES).all(|f| all.face(f) == (1u64 << (P::T * P::T)) - 1));
    assert_eq!(all.pieces(), crate::pieces::ALL_PIECES);
}

#[test]
fn spaces_pack_and_unpack() {
    let mut r = rng(11);
    check_packing::<PackedSpace16>(&mut r);
    check_packing::<PackedSpace32>(&mut r);
    assert_eq!(std::mem::size_of::<PackedSpace16>(), 16);
    assert_eq!(std::mem::size_of::<PackedSpace32>(), 32);
}

/// Across one, two and three levels, every face, every place a fine node
/// can sit on a coarse one's face: each fine tile lies on exactly one
/// coarse tile, and the coarse tile holds it back.
#[test]
fn tiles_nest_across_levels() {
    for t in [1, 2, 3, 4, 5, 6] {
        for gap in 1..=3u8 {
            let coarse = NodeKey { level: gap, index: IVec3::new(1, -1, 2) };
            let n = 1 << gap;
            for f in 0..FACES {
                let axis = f / 2;
                let (u, v) = face_axes(f);
                for a in 0..n {
                    for b in 0..n {
                        // The fine node just past `coarse`'s face `f`.
                        let mut index = coarse.index * n;
                        index[u] += a;
                        index[v] += b;
                        index[axis] = if f % 2 == 0 { coarse.index[axis] * n - 1 } else { (coarse.index[axis] + 1) * n };
                        let fine = NodeKey { level: 0, index };
                        let up = tile_map(fine, coarse, opposite(f), t);
                        let down = tile_map(coarse, fine, f, t);
                        for (i, on) in up.iter().enumerate().take(t * t) {
                            assert_eq!(on.count_ones(), 1, "t {t} gap {gap} face {f} at {a},{b}: fine tile {i}");
                            let c = on.trailing_zeros() as usize;
                            assert!(down[c] >> i & 1 == 1, "t {t} gap {gap} face {f}: coarse {c} doesn't hold fine {i}");
                        }
                        // And holds no fine tile that isn't on it.
                        for (c, &held) in down.iter().enumerate().take(t * t) {
                            let mut held = held;
                            while held != 0 {
                                let i = held.trailing_zeros() as usize;
                                held &= held - 1;
                                assert_eq!(up[i], 1 << c);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// A tree of mixed levels over level-0 nodes `0..8 × 0..4 × 0..4`: a
/// level-2 leaf (gap 2 to the level-0 leaves beside it), four level-1
/// leaves, the rest level 0.
pub(crate) fn mixed_tree() -> (HashSet<NodeKey>, HashSet<NodeKey>) {
    let (mut split, mut leaves) = flat(IVec3::ZERO, IVec3::new(8, 4, 4));
    let merge = |split: &mut HashSet<NodeKey>, leaves: &mut HashSet<NodeKey>, p: NodeKey| {
        let inside = |k: &NodeKey| k.level < p.level && ancestor(*k, p.level) == p;
        leaves.retain(|k| !inside(k));
        split.retain(|k| !inside(k) && *k != p);
        leaves.insert(p);
    };
    merge(&mut split, &mut leaves, NodeKey { level: 2, index: IVec3::new(1, 0, 0) });
    for i in [IVec3::new(0, 0, 0), IVec3::new(1, 0, 1), IVec3::new(0, 1, 1), IVec3::new(1, 1, 0)] {
        merge(&mut split, &mut leaves, NodeKey { level: 1, index: i });
    }
    (split, leaves)
}

/// Each leaf's buffer, on its own lattice, from a signed distance (positive
/// in rock); its spaces by samples as its data. All-air leaves are the sky
/// (no surface), and one leaf has no data (still building).
pub(crate) fn mixed_scene(rock: &impl Fn(Vec3) -> f32, leaves: &HashSet<NodeKey>) -> (HashMap<NodeKey, CullData>, HashMap<NodeKey, SampleSpaces>) {
    let (mut data, mut samples) = (HashMap::default(), HashMap::default());
    let mut keys: Vec<NodeKey> = leaves.iter().copied().collect();
    keys.sort_by_key(|k| (k.level, k.index.to_array()));
    for (i, &k) in keys.iter().enumerate() {
        let (o, step) = (k.sample_origin(), k.step());
        let buffer = VoxelBuffer::from_fn(CHUNK, |x, y, z| Sample::new(density_from_distance(rock((o + IVec3::new(x as i32, y as i32, z as i32) * step).as_vec3()) / step as f32), Material::Stone));
        let masks = Masks::of_buffer(&buffer);
        if i == 7 {
            continue;
        }
        if (0..CHUNK * CHUNK).all(|r| masks.row(r % CHUNK, r / CHUNK) == 0) {
            data.insert(k, CullData::uniform(false));
            continue;
        }
        let s = SampleSpaces::of_masks(&masks);
        let mut d = CullData::uniform(false);
        d.occlusion = Occlusion { spaces: std::sync::Arc::new(crate::graph::Spaces::pack(&s.spaces)), ..Occlusion::open() };
        d.bounds = Some((Vec3::ZERO, Vec3::ONE));
        data.insert(k, d);
        samples.insert(k, s);
    }
    (data, samples)
}

fn coarsened_data(data: &HashMap<NodeKey, CullData>, t: usize) -> HashMap<NodeKey, CullData> {
    data.iter()
        .map(|(k, d)| {
            let mut d = d.clone();
            let spaces: Vec<Space> = d.occlusion.spaces.dense().iter().map(|s| coarsened(s, t)).collect();
            d.occlusion.spaces = std::sync::Arc::new(crate::graph::Spaces::pack(&spaces));
            (*k, d)
        })
        .collect()
}

fn same_as_the_walk<P: PackedSpace>(tree: &Tree, data: &HashMap<NodeKey, CullData>, samples: &HashMap<NodeKey, SampleSpaces>, eyes: &[Vec3]) -> (usize, usize) {
    let flat = FlatSpaces::<P>::new(tree, data);
    let coarse = coarsened_data(data, P::T);
    let coarse_dense = crate::occlusion::dense_spaces(&coarse);
    let (mut compared, mut more) = (0, 0);
    for &eye in eyes {
        let home = tree.leaf_at(eye.floor().as_ivec3()).expect("in the tree");
        let start = samples.get(&home).and_then(|s| s.space_at(((eye.floor().as_ivec3() - home.min()) / home.step()).as_uvec3()));
        for start in [start, None] {
            let want = cave_walk(eye, tree, &coarse_dense, start.map(|s| coarsened(&s, P::T))).expect("in the tree");
            let got = flat.cave_walk(eye, start, false).expect("in the tree");
            let got_r = flat.to_reached(&got);
            assert_eq!(got_r.nodes, want.nodes, "T {} eye {eye}: leaves", P::T);
            assert_eq!(got_r.spaces, want.spaces, "T {} eye {eye}: spaces", P::T);
            // Every arrival reaches all the first arrival does.
            let every = flat.to_reached(&flat.cave_walk(eye, start, true).expect("in the tree"));
            assert!(got_r.spaces.is_subset(&every.spaces) && got_r.nodes.is_subset(&every.nodes));
            more += every.spaces.len() - got_r.spaces.len();
            compared += 1;
        }
    }
    let sky = flat.to_reached(&flat.sky_walk()).spaces;
    assert_eq!(sky, sky_spaces(tree, &coarse, &coarse_dense), "T {}: sky", P::T);
    (compared, more)
}

/// The flat walk on packed spaces reaches exactly what today's walk reaches
/// on masks expanded back from the same tiles, across changes of one and
/// two levels, sky leaves and a leaf without data; and the sky walk too.
#[test]
fn the_flat_walk_is_the_walk_on_coarsened_masks() {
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
    assert!(data.values().any(|d| d.bounds.is_none()), "no sky leaves");
    let eyes: Vec<Vec3> = (0..40).map(|_| Vec3::new(r(), r(), r()) * (extent - 2.0) + 1.0).collect();
    let (a, more_16) = same_as_the_walk::<PackedSpace16>(&tree, &data, &samples, &eyes);
    let (b, more_32) = same_as_the_walk::<PackedSpace32>(&tree, &data, &samples, &eyes);
    println!("{} walks compared; every arrival entered {more_16} / {more_32} more spaces", a + b);
}

/// Brute force, in the scenes of the sample spaces' test (thin tunnels that
/// pinch diagonally, caves, ground): a node the packed walk leaves unreached
/// in all its meshed spaces has every triangle behind another from the eye.
#[test]
fn packed_walks_hide_only_what_is_hidden() {
    use crate::shadows::tests::Scene;
    let mut r = rng(77);
    let (lo, hi) = (IVec3::new(0, 0, 0), IVec3::new(3, 2, 3));
    let extent = (hi * 60).as_vec3();
    let (mut checked, mut hidden_nodes) = (0, 0);
    for kind in 0..2 {
        let tubes: Vec<(Vec3, Vec3, f32)> = (0..40).map(|_| (Vec3::new(r(), r(), r()) * extent, Vec3::new(r(), r(), r()) * extent, if kind == 0 { 0.6 + 0.6 * r() } else { 2.0 + 3.0 * r() })).collect();
        let rock = |p: Vec3| {
            let t = tubes
                .iter()
                .map(|(a, b, r)| {
                    let ab = *b - *a;
                    let h = ((p - *a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                    p.distance(*a + ab * h) - r
                })
                .fold(f32::INFINITY, f32::min);
            match kind {
                1 => t.min(70.0 + 20.0 * (p.x * 0.03).sin() * (p.z * 0.02).cos() - p.y),
                _ => t.min(95.0 - p.y),
            }
        };
        let scene = Scene::new(lo, hi, &rock);
        let (split, leaves) = flat(lo, hi);
        let tree = Tree { split: &split, leaves: &leaves };
        let samples: HashMap<NodeKey, (SampleSpaces, Box<[u16]>)> = scene
            .nodes
            .iter()
            .map(|(k, b)| {
                let masks = Masks::of_buffer(b);
                let s = SampleSpaces::of_masks(&masks);
                let m = s.meshed(&masks, crate::pieces::ALL_PIECES);
                (*k, (s, m))
            })
            .collect();
        let data: HashMap<NodeKey, CullData> = scene
            .data
            .iter()
            .map(|(k, d)| {
                let mut d = d.clone();
                d.occlusion.spaces = std::sync::Arc::new(crate::graph::Spaces::pack(&samples[k].0.spaces));
                (*k, d)
            })
            .collect();
        let flat16 = FlatSpaces::<PackedSpace16>::new(&tree, &data);
        let flat32 = FlatSpaces::<PackedSpace32>::new(&tree, &data);
        for round in 0..10 {
            let Some(eye) = (0..400).map(|_| Vec3::new(r(), r(), r()) * (extent - 20.0) + 10.0).find(|&e| {
                let a = e.floor().as_ivec3();
                (0..8).all(|c| rock((a + IVec3::new(c & 1, c >> 1 & 1, c >> 2)).as_vec3()) <= 0.0) && (round % 2 == 0 || rock(e + Vec3::Y * 8.0) > 0.0)
            }) else {
                continue;
            };
            let home = NodeKey::holding(eye.floor().as_ivec3(), 0);
            let start = samples[&home].0.space_at((eye.floor().as_ivec3() - home.min()).as_uvec3());
            let (w16, w32) = (flat16.cave_walk(eye, start, false).unwrap(), flat32.cave_walk(eye, start, false).unwrap());
            for (k, (_, meshed)) in &samples {
                let (h16, h32) = (!flat16.sees_any(&w16, *k, meshed), !flat32.sees_any(&w32, *k, meshed));
                if !(h16 || h32) {
                    continue;
                }
                hidden_nodes += 1;
                for (i, t) in scene.triangles.iter().enumerate() {
                    let centre = (t[0] + t[1] + t[2]) / 3.0;
                    if NodeKey::holding(centre.floor().as_ivec3(), 0) != *k || i % 3 != 0 {
                        continue;
                    }
                    checked += 1;
                    assert!(scene.blocked(eye, centre, i as u32), "scene {kind} round {round}: {k:?} hidden (16 B {h16}, 32 B {h32}), but its triangle at {centre} is in sight from {eye}");
                }
            }
        }
    }
    println!("{checked} triangles checked in {hidden_nodes} hidden nodes");
    assert!(checked > 1000, "{checked} triangles checked: the test proves little");
}
