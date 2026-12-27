//! Trees whose ground is out of sight, and so isn't there, get new light after an edit too.

use super::*;

use atlas_world::foliage::Tree;
use bevy::camera::primitives::Aabb;

use crate::{render::relight::Support, terrain::stream::relight::{relight_terrain, relight_trees, trees::Had}};

/// At rest, and nothing left to relight.
fn relit(app: &mut App, what: &str) {
    rest(app, what);
    let started = Instant::now();
    while !app.world().resource::<TerrainLod>().relight.idle() {
        app.update();
        std::thread::sleep(Duration::from_millis(1));
        assert!(started.elapsed() < Duration::from_secs(60), "{what}: never relit");
    }
}

/// Puts `sample` in a block round `middle`, high in the air.
fn block(app: &mut App, middle: IVec3, sample: Sample) {
    let w = app.world_mut();
    let (lo, hi) = (middle - 8, middle + 8);
    let mut edits = w.resource_mut::<EditStore>();
    for i in 0..17 * 17 * 17 {
        edits.set(lo + IVec3::new(i % 17, i / 17 % 17, i / (17 * 17)), sample);
    }
    w.resource_mut::<DirtyChunks>().0.extend(NodeKey::level_zero_reading(lo, hi));
    w.resource_mut::<TerrainLod>().edited(lo, hi);
}

#[test]
fn trees_without_their_chunk_are_lit_again_after_an_edit() {
    let mut app = world(793.4, 233.2, 3.0);
    // As with a card, though nothing takes what is meant for it.
    app.insert_resource(Support::Card).add_systems(Update, (relight_terrain, relight_trees).chain().after(stream_terrain));
    let check = |app: &App, what: &str, had: &mut Had| {
        let w = app.world();
        let lod = w.resource::<TerrainLod>();
        let meshes = lod.check_tree_meshes(w, what);
        eprintln!("{what}: {meshes} meshes have their trees' light");
        lod.check_trees(w.resource::<EditStore>(), what, had)
    };
    let mut had = Had::default();
    // Trees of chunks near none that counts go after a while: until only those are left that stay.
    let (mut stand, mut before) = (0, usize::MAX);
    for _ in 0..20 {
        if stand == before {
            break;
        }
        relit(&mut app, "waited");
        had.clear();
        before = std::mem::replace(&mut stand, check(&app, "waited", &mut had).alone.0);
    }
    assert!(stand == before && stand > 100, "{stand} trees stand without their chunk, {before} before: proves little");
    // Rock high over the land, toward the sun of the middle tree in each of the fullest such
    // woods, then gone again: so far off that it is in no chunk of theirs, or their trees would be
    // looked for anew. (An edit may leave a wood out of all sight: it goes. Not all do.)
    let w = app.world();
    let (lod, culling) = (w.resource::<TerrainLod>(), w.resource::<Culling>());
    // Those in the sun that are drawn: of the others no mesh is kept.
    let drawn = |key: NodeKey, trees: &[Tree]| {
        let boxes: Vec<_> = lod.trees_drawn(key, culling).map(|e| w.get::<Aabb>(e).expect("a box")).map(|b| (key.to_world(b.min().into()), key.to_world(b.max().into()))).collect();
        let lit = trees.iter().filter(|t| t.light.sun == 255).map(Tree::lit_at);
        lit.filter(|at| boxes.iter().any(|(lo, hi)| at.cmpge(*lo).all() && at.cmple(*hi).all())).collect::<Vec<Vec3>>()
    };
    let mut woods: Vec<_> = had.iter().filter(|(k, _)| lod.is_beyond(**k)).map(|(k, trees)| (drawn(*k, trees), k.index.to_array())).collect();
    woods.sort_by_key(|(trees, index)| (std::cmp::Reverse(trees.len()), *index));
    let blocks: Vec<IVec3> = woods.iter().take(5).filter(|w| !w.0.is_empty()).map(|(trees, _)| trees[trees.len() / 2].as_ivec3() + IVec3::new(-110, 110, 110)).collect();
    for (what, sample) in [("blocks in the sun", Sample::new(250, Material::Stone)), ("they are gone", Sample::AIR)] {
        let made = app.world().resource::<TerrainLod>().relight.tree_meshes;
        blocks.iter().for_each(|b| block(&mut app, *b, sample));
        relit(&mut app, what);
        let now = check(&app, what, &mut had);
        let made = app.world().resource::<TerrainLod>().relight.tree_meshes - made;
        assert!(made > 0 && now.alone.1 > 0, "{what}: {now:?}, {made} meshes made, though {} woods without their chunk are in their shade", blocks.len());
    }
}
