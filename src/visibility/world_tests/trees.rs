//! Trees by their own rule, with the streaming running: all in sight are drawn, whether their
//! ground is, or was ever built; and few of the rest.

use super::*;

use bevy::camera::{primitives::Aabb, visibility::NoAutoAabb};

use atlas_world::{foliage::{place, Tree}, terrain::VOXEL};

/// The trees of a wanted chunk as they stand, from its samples made afresh.
fn trees_of(lod: &TerrainLod, edits: &EditStore, key: NodeKey) -> Vec<Tree> {
    let lo = key.sample_origin();
    let buffer = node_buffer(key, &lod.gen, &edits.overlay(lo, lo + CHUNK as i32 * key.step()), &BoundsCache::default());
    buffer.map_or(Vec::new(), |b| place(&lod.gen, key, &b, &lod.felled))
}

/// Every tree near the eye whose crown is in sight is drawn. How many are in sight, how many of
/// those stand in a chunk whose ground isn't drawn, and how many trees are hidden.
fn check_trees(app: &mut App, what: &str) -> [usize; 3] {
    let eye = app.world_mut().query_filtered::<&GlobalTransform, MainCamera>().single(app.world()).unwrap().translation();
    let w = app.world();
    let (lod, culling, edits) = (w.resource::<TerrainLod>(), w.resource::<Culling>(), w.resource::<EditStore>());
    let samples = Samples::of(lod, edits);
    let [mut seen, mut over, mut hidden] = [0; 3];
    for key in lod.wanted().iter().copied().filter(|k| k.level < 4 && k.distance(eye) < 700.0) {
        // The boxes its groups are drawn in, in the world.
        let boxes: Vec<(Vec3, Vec3)> = lod.trees_drawn(key, culling).map(|e| {
            let b = w.get::<Aabb>(e).expect("a box");
            assert!(w.get::<RenderLayers>(e).is_none(), "{what}: trees of {key:?} are said to be drawn, and hidden");
            (key.to_world(Vec3::from(b.min())), key.to_world(Vec3::from(b.max())))
        }).collect();
        let ground = lod.is_shown(key) && !culling.hides(key) && !lod.is_beyond(key);
        for t in trees_of(lod, edits, key) {
            let at = |part: f32| t.root + Vec3::new(t.lean.x, 1.0, t.lean.y) * t.height() * part;
            let drawn = boxes.iter().any(|(lo, hi)| at(0.6).cmpge(*lo).all() && at(0.6).cmple(*hi).all());
            if !samples.clear(eye, at(0.9), 0.0) || !samples.clear(eye, at(0.6), 0.0) {
                hidden += !drawn as usize;
                continue;
            }
            assert!(drawn, "{what}: {t:?} of {key:?} is in sight from {eye} and not drawn (its ground: {ground})");
            seen += 1;
            over += !ground as usize;
        }
    }
    [seen, over, hidden]
}

/// Digs a box out of the ground, in the window or not.
fn dig_far(app: &mut App, at: IVec3, half: i32) {
    let at = at.div_euclid(IVec3::splat(VOXEL)) * VOXEL;
    let (lo, hi) = (at - half, at + half);
    let w = app.world_mut();
    let mut edits = w.resource_mut::<EditStore>();
    // Samples a side.
    let n = 2 * half / VOXEL + 1;
    for i in 0..n.pow(3) {
        edits.set(lo + IVec3::new(i % n, i / n % n, i / (n * n)) * VOXEL, Sample::AIR);
    }
    w.resource_mut::<DirtyChunks>().0.extend(NodeKey::level_zero_reading(lo, hi));
    w.resource_mut::<TerrainLod>().edited(lo, hi);
}

/// A mesh's box is the stream's own, and Bevy leaves it alone: from a far tree's mesh, its roots
/// alone, it would make one with no height, and the tree would go at the screen's edge.
#[test]
fn every_mesh_keeps_the_box_it_was_given() {
    let mut app = world(793.4, 233.2, 3.0);
    let w = app.world_mut();
    let kept = w.query_filtered::<(), (With<Mesh3d>, With<Aabb>, With<NoAutoAabb>)>().iter(w).count();
    let all = w.query_filtered::<(), With<Mesh3d>>().iter(w).count();
    assert!(all > 100 && kept == all, "{kept} of {all}");
}

/// Over a ridge trees show whose ground doesn't. Felled, dug under and seen from elsewhere, all that
/// is in sight is drawn each time.
#[test]
fn trees_in_sight_are_drawn_whatever_hides_their_ground() {
    let mut app = world(793.4, 233.2, 3.0);
    let [seen, over, hidden] = check_trees(&mut app, "built");
    assert!(seen > 20 && over > 0 && hidden > 200, "{seen} in sight, {over} of them over hidden ground, {hidden} hidden: the view proves little");
    // The nearest is felled, and the ground goes from under the next.
    let eye = app.world_mut().query_filtered::<&GlobalTransform, MainCamera>().single(app.world()).unwrap().translation();
    let nearest = |app: &App| {
        let (lod, edits) = (app.world().resource::<TerrainLod>(), app.world().resource::<EditStore>());
        let near = lod.wanted().iter().copied().filter(|k| k.level == 0 && k.distance(eye) < 150.0);
        let trees = near.flat_map(|k| trees_of(lod, edits, k).into_iter().map(move |t| (k, t)));
        trees.min_by(|a, b| a.1.root.distance(eye).total_cmp(&b.1.root.distance(eye))).expect("trees near")
    };
    let gone = |app: &App, (key, tree): (NodeKey, Tree)| {
        let w = app.world();
        let boxes = w.resource::<TerrainLod>().trees_drawn(key, w.resource::<Culling>()).count();
        assert!(!trees_of(w.resource(), w.resource(), key).iter().any(|t| t.cell == tree.cell), "it still stands");
        let hit = w.resource::<TerrainLod>().tree_hit(tree.root + Vec3::new(3.0, 1.0, 0.0), Vec3::NEG_X, 6.0);
        assert!(hit.is_none_or(|h| h.1.cell != tree.cell), "{tree:?} is there to be felled again, in one of {boxes}");
    };
    let first = nearest(&app);
    assert!(app.world_mut().resource_mut::<TerrainLod>().fell(&first.1));
    app.world_mut().resource_mut::<DirtyChunks>().0.insert(first.0);
    rest(&mut app, "felled");
    gone(&app, first);
    let second = nearest(&app);
    assert!(second.1.cell != first.1.cell);
    dig_far(&mut app, second.1.root.as_ivec3(), 4);
    rest(&mut app, "dug");
    gone(&app, second);
    check_trees(&mut app, "dug");
    let gen = app.world().resource::<TerrainLod>().gen.clone();
    for (x, z) in [(900.0, 330.0), (640.0, 100.0)] {
        let eye = Vec3::new(x, gen.shape(x, z).height + 4.0, z);
        *app.world_mut().query_filtered::<&mut GlobalTransform, MainCamera>().single_mut(app.world_mut()).unwrap() = GlobalTransform::from_translation(eye);
        rest(&mut app, "moved");
        let [seen, ..] = check_trees(&mut app, "moved");
        assert!(seen > 20, "{seen} in sight from {eye}");
    }
}
