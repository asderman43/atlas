//! The streaming and the culling run together, without a window or a GPU: a
//! world is built round an eye, changed, and must come to rest with what is out
//! of sight hidden, and nothing else.

use super::*;

use std::time::{Duration, Instant};

use atlas_voxel::{Material, S_MAX};
use atlas_world::{edits::EditStore, generator::WorldGen, lod::Window, terrain::{brush, Terrain}};

use crate::terrain::{
    stream::stream_terrain,
    window::{build_window, remesh_dirty_chunks, DirtyChunks, WORLD_CHUNKS},
};

/// A world with its eye `above` the ground at (x, z), at rest.
pub(super) fn world(x: f32, z: f32, above: f32) -> App {
    let gen = WorldGen::default();
    let eye = Vec3::new(x, gen.shape(x, z).height + above, z);
    let window = Window::at_origin(WORLD_CHUNKS);
    let edits = EditStore::default();
    let terrain = build_window(&gen, &edits, window.origin, None);
    let mut app = App::new();
    app.add_plugins(TaskPoolPlugin::default())
        .init_resource::<Assets<Mesh>>()
        .init_resource::<Time>()
        .init_resource::<DirtyChunks>()
        .add_systems(Update, (remesh_dirty_chunks, stream_terrain, cull_terrain).chain());
    let mut lod = TerrainLod::new(gen, window, Handle::default());
    let mut culling = Culling::default();
    culling.look_far(&lod.gen, eye);
    lod.start_all(&terrain, &edits, &culling, eye);
    app.insert_resource(culling).insert_resource(lod).insert_resource(terrain).insert_resource(edits);
    app.world_mut().spawn((Camera3d::default(), GlobalTransform::from_translation(eye)));
    rest(&mut app, "starting");
    app
}

/// Runs frames until nothing is left to build or remesh, and enough more for
/// every chunk to be looked at.
pub(super) fn rest(app: &mut App, what: &str) {
    let started = Instant::now();
    let mut still = 0;
    while still < 400 {
        app.world_mut().resource_mut::<Time>().advance_by(Duration::from_millis(16));
        app.update();
        let w = app.world();
        let (lod, culling) = (w.resource::<TerrainLod>(), w.resource::<Culling>());
        let (built, wanted) = lod.start_progress();
        let busy = culling.far.task.is_some() || !culling.settled() || built < wanted || lod.building() > 0 || lod.stale_count() > 0 || lod.remeshing() || !w.resource::<DirtyChunks>().0.is_empty();
        still = if busy { 0 } else { still + 1 };
        if busy {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            started.elapsed() < Duration::from_secs(180),
            "{what}: never at rest: {built} of {wanted} nodes, {} building, {} stale, {} stand-ins",
            lod.building(),
            lod.stale_count(),
            lod.stand_in_count()
        );
    }
}

/// Digs a sphere, as the dig tool does.
pub(super) fn dig(app: &mut App, at: Vec3, radius: f32) {
    let w = app.world_mut();
    let mut terrain = w.remove_resource::<Terrain>().unwrap();
    let origin = terrain.origin();
    let (lo, hi) = brush(&mut terrain, at - origin.as_vec3(), radius, true, Material::Stone, S_MAX as f32);
    w.resource_mut::<EditStore>().record(&terrain, lo, hi);
    w.insert_resource(terrain);
    let (lo, hi) = (lo + origin, hi + origin);
    w.resource_mut::<DirtyChunks>().0.extend(NodeKey::level_zero_reading(lo, hi));
    w.resource_mut::<TerrainLod>().edited(lo, hi);
}

/// Of a hidden chunk hardly a point is in sight; of a drawn one some was; and
/// the hidden ones' ground, and nothing else, is on the culled layer. Returns
/// how many are hidden and drawn.
fn check(app: &mut App, what: &str) -> (usize, usize) {
    let eye = app.world_mut().query_filtered::<&GlobalTransform, MainCamera>().single(app.world()).unwrap().translation();
    let w = app.world();
    let (lod, culling) = (w.resource::<TerrainLod>(), w.resource::<Culling>());
    let solids = Solids::new(&culling.chunks, eye);
    let mut points = Seen::default();
    let (mut hidden, mut drawn) = (0, 0);
    for (key, parts) in lod.shown_parts() {
        let hides = culling.hides(key);
        *if hides { &mut hidden } else { &mut drawn } += 1;
        if hides {
            let tried = points.points(key, &culling.chunks[&key], 1500);
            let seen = tried.iter().filter(|p| solids.clear(eye, **p, 1.5 * key.step() as f32)).count();
            assert!(seen * 50 <= tried.len(), "{what}: {key:?} is hidden, and {seen} of {} points of it are in sight", tried.len());
        } else {
            let home = key.contains(NodeKey::holding(eye.floor().as_ivec3(), 0));
            assert!(home || culling.seen.point(key).is_some(), "{what}: {key:?} is drawn, and no point of it in sight");
        }
        for p in parts {
            assert_eq!(w.get::<RenderLayers>(p.entity).is_some_and(|l| *l == RenderLayers::layer(CULLED_LAYER)), hides && !p.tree, "{what}: the layer of {key:?}");
        }
    }
    (hidden, drawn)
}

/// Far nodes are there if the horizon walk wants them, and, once it hasn't
/// for a while, only then.
fn check_far(app: &mut App, what: &str) {
    let far = |app: &App| {
        let (lod, culling) = (app.world().resource::<TerrainLod>(), app.world().resource::<Culling>());
        let far = lod.wanted().iter().filter(|k| k.level >= atlas_visibility::far::FAR_LEVEL);
        far.map(|&k| (k, culling.wants(k), lod.is_beyond(k))).collect::<Vec<_>>()
    };
    for (k, wants, beyond) in far(app) {
        assert!(!(wants && beyond), "{what}: {k:?} is in sight and not there");
    }
    app.world_mut().resource_mut::<Time>().advance_by(Duration::from_secs(4));
    rest(app, what);
    let nodes = far(app);
    for (k, wants, beyond) in &nodes {
        assert_eq!(*wants, !beyond, "{what}: {k:?}");
    }
    let beyond = nodes.iter().filter(|n| n.2).count();
    assert!(beyond > 20 && beyond < nodes.len(), "{what}: {beyond} of {} far nodes not there: it proves little", nodes.len());
    let lod = app.world().resource::<TerrainLod>();
    assert!(nodes.iter().filter(|n| n.2).all(|(k, ..)| !lod.parts().contains_key(k)), "{what}: parts kept of a node not there");
}

/// Built, dug into, loaded over, and seen from elsewhere, the world comes to
/// rest each time with what is out of sight hidden.
#[test]
fn a_world_changed_comes_to_rest_with_what_is_out_of_sight_hidden() {
    let mut app = world(150.0, 120.0, 3.0);
    let (hidden, drawn) = check(&mut app, "built");
    assert!(hidden > 50 && drawn > 30, "{hidden} hidden, {drawn} drawn: the view proves little");
    assert!(app.world().resource::<TerrainLod>().stand_in_count() > 0, "no stand-ins: the load below proves little");
    check_far(&mut app, "built");

    // A hole beside the eye, deep into whatever caves there are.
    let gen = WorldGen::default();
    let (x, z) = (165.0, 131.0);
    let top = gen.shape(x, z).height;
    for i in 0..12 {
        dig(&mut app, Vec3::new(x, top - 3.0 * i as f32, z), 3.0);
    }
    rest(&mut app, "dug");
    check(&mut app, "dug");

    // Every node marked stale at once, stand-ins too, as a load does. The
    // foliage off meanwhile: what is built has it hidden from the start.
    app.world_mut().resource_mut::<TerrainLod>().rebuild_all();
    app.world_mut().resource_mut::<TerrainLod>().foliage = false;
    rest(&mut app, "loaded");
    check(&mut app, "loaded");
    let w = app.world();
    let trees: Vec<Entity> = w.resource::<TerrainLod>().parts().values().flatten().filter(|p| p.tree).map(|p| p.entity).collect();
    assert!(trees.len() > 50 && trees.iter().all(|&e| w.get::<Visibility>(e) == Some(&Visibility::Hidden)), "foliage shown while it is off");

    // From over the land much of what was hidden shows again.
    let eye = Vec3::new(120.0, gen.shape(120.0, 100.0).height + 60.0, 100.0);
    *app.world_mut().query_filtered::<&mut GlobalTransform, MainCamera>().single_mut(app.world_mut()).unwrap() = GlobalTransform::from_translation(eye);
    let before = app.world().resource::<Culling>().hidden.clone();
    rest(&mut app, "moved");
    check(&mut app, "moved");
    check_far(&mut app, "moved");
    let (lod, culling) = (app.world().resource::<TerrainLod>(), app.world().resource::<Culling>());
    assert!(before.iter().any(|k| lod.is_shown(*k) && !culling.hides(*k)), "nothing hidden came back: the move proves little");

    // Culling off: nothing is hidden, nor left on the culled layer.
    app.world_mut().resource_mut::<Culling>().on = false;
    app.update();
    app.update();
    let w = app.world();
    assert!(w.resource::<Culling>().hidden.is_empty());
    assert!(w.resource::<TerrainLod>().parts().values().flatten().all(|p| w.get::<RenderLayers>(p.entity).is_none()));
}
