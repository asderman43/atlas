use super::*;
use crate::{edits::EditStore, lod::node_buffer, lod::BoundsCache};
use bevy_platform::collections::HashSet;
use crate::{generator::WorldGen, lod::NodeKey, terrain::CHUNK};

fn trees_of(gen: &WorldGen, key: NodeKey, felled: &Felled) -> Vec<Tree> {
    let edits = EditStore::default();
    let lo = key.sample_origin();
    let overlay = edits.overlay(lo, lo + CHUNK as i32 * key.step());
    match node_buffer(key, gen, &overlay, &BoundsCache::default()) {
        Some(b) => place(gen, key, &b, felled),
        None => Vec::new(),
    }
}

/// Nodes round the start, level 0, on the surface row.
fn surface_nodes(level: u8, r: i32) -> Vec<NodeKey> {
    let mut keys = Vec::new();
    for z in -r..=r {
        for x in -r..=r {
            keys.push(NodeKey { level, index: IVec3::new(x, 0, z) });
        }
    }
    keys
}

#[test]
fn trees_stand_on_grass_and_in_their_node() {
    let gen = WorldGen::default();
    let mut total = 0;
    for key in surface_nodes(0, 3) {
        for t in trees_of(&gen, key, &Felled::default()) {
            total += 1;
            let (lo, hi) = (key.min().as_vec3(), key.max().as_vec3());
            assert!(t.root.cmpge(lo).all() && t.root.cmplt(hi).all(), "{t:?} outside {key:?}");
            let shape = gen.shape(t.root.x, t.root.z);
            assert!((t.root.y - shape.height).abs() < 2.5, "{t:?} not on the generator's ground ({})", shape.height);
        }
    }
    assert!(total > 50, "only {total} trees round the start");
}

#[test]
fn placement_is_the_same_every_time_and_coarse_nodes_keep_a_subset() {
    let gen = WorldGen::default();
    let fine: Vec<Tree> = surface_nodes(0, 3).into_iter().flat_map(|k| trees_of(&gen, k, &Felled::default())).collect();
    let again: Vec<Tree> = surface_nodes(0, 3).into_iter().flat_map(|k| trees_of(&gen, k, &Felled::default())).collect();
    assert_eq!(fine, again);
    // Level 3 keeps every second cell each way: those of the fine trees
    // on that lattice it also places, at about the same spot.
    let coarse: Vec<Tree> = [IVec3::new(0, 0, 0), IVec3::new(-1, 0, 0), IVec3::new(0, 0, -1), IVec3::new(-1, 0, -1)]
        .into_iter()
        .flat_map(|index| trees_of(&gen, NodeKey { level: 3, index }, &Felled::default()))
        .collect();
    let cells: HashSet<IVec2> = coarse.iter().map(|t| t.cell).collect();
    let lattice: Vec<&Tree> = fine.iter().filter(|t| t.cell.x.rem_euclid(2) == 0 && t.cell.y.rem_euclid(2) == 0).collect();
    let shared = lattice.iter().filter(|t| cells.contains(&t.cell)).count();
    assert!(shared * 10 >= lattice.len() * 7, "{shared} of {} lattice trees kept coarse", lattice.len());
    assert!(coarse.iter().all(|t| t.cell.x.rem_euclid(2) == 0 && t.cell.y.rem_euclid(2) == 0));
}

#[test]
fn felled_trees_stay_gone() {
    let gen = WorldGen::default();
    let key = surface_nodes(0, 3).into_iter().max_by_key(|&k| trees_of(&gen, k, &Felled::default()).len()).unwrap();
    let trees = trees_of(&gen, key, &Felled::default());
    let mut felled = Felled::default();
    felled.insert(trees[0].cell);
    let after = trees_of(&gen, key, &felled);
    assert_eq!(after.len(), trees.len() - 1);
    assert!(after.iter().all(|t| t.cell != trees[0].cell));
}

#[test]
fn forests_thin_toward_the_tree_line_and_on_steep_ground() {
    let p = Vec2::new(1234.0, -567.0);
    let seed = 7;
    let wet = |h: f32, slope: f32| (0..200).map(|i| forest(seed, p + Vec2::new(i as f32 * 37.0, 0.0), h, slope, 0.0).0).sum::<f32>();
    assert!(wet(40.0, 0.1) > wet(130.0, 0.1));
    assert_eq!(wet(170.0, 0.1), 0.0);
    assert!(wet(40.0, 0.1) > wet(40.0, 0.6));
    assert_eq!(wet(40.0, 0.8), 0.0);
}

#[test]
fn grass_grows_in_its_node() {
    let gen = WorldGen::default();
    let edits = EditStore::default();
    let mut total = 0;
    for key in surface_nodes(0, 2) {
        let lo = key.sample_origin();
        let Some(b) = node_buffer(key, &gen, &edits.overlay(lo, lo + CHUNK as i32 * key.step()), &BoundsCache::default()) else { continue };
        for t in grass(&gen, key, &b) {
            total += 1;
            assert!(t.root.cmpge(key.min().as_vec3()).all() && t.root.cmplt(key.max().as_vec3()).all());
            // On the ground of its buffer: solid a sample under the root, open one over it.
            let l = (t.root - key.sample_origin().as_vec3()) / key.step() as f32;
            let (x, z) = (l.x.round() as usize, l.z.round() as usize);
            let (under, over) = ((l.y - 1.0).floor() as usize, (l.y + 1.0).ceil() as usize);
            assert!(b.get(x, under, z).is_solid() && !b.get(x, over, z).is_solid(), "{t:?} of {key:?} is off the ground");
        }
    }
    assert!(total > 10_000, "{total} tufts round the start");
}

#[test]
fn mushrooms_glow_on_cave_floors_under_rock() {
    let gen = WorldGen::default();
    let edits = EditStore::default();
    let mut total = 0;
    for y in [-1, 0] {
        for z in -4..=4 {
            for x in -4..=4 {
                let key = NodeKey { level: 0, index: IVec3::new(x, y, z) };
                let lo = key.sample_origin();
                let Some(b) = node_buffer(key, &gen, &edits.overlay(lo, lo + CHUNK as i32 * key.step()), &BoundsCache::default()) else { continue };
                for t in mushrooms(&gen, key, &b) {
                    total += 1;
                    assert!(t.glow.is_some() && t.flower.is_none());
                    assert!(t.root.cmpge(key.min().as_vec3()).all() && t.root.cmplt(key.max().as_vec3()).all());
                    // Under the generated surface: rock over it.
                    assert!(t.root.y < gen.shape(t.root.x, t.root.z).height - 1.0, "{t:?} under the sky");
                }
            }
        }
    }
    assert!(total > 50, "{total} mushroom clusters round the start");
}
