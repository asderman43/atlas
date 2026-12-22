//! The streaming and the culling run together, without a window or a GPU: a
//! world is built round an eye, changed, and must come to rest with exactly
//! what a pass from scratch hides hidden.

use super::*;

use std::time::{Duration, Instant};

use atlas_voxel::{Material, S_MAX};
use atlas_world::{edits::EditStore, generator::WorldGen, lod::Window, terrain::brush};

use crate::terrain::{
    stream::stream_terrain,
    window::{build_window, remesh_dirty_chunks, DirtyChunks, WORLD_CHUNKS},
};

/// A world with its eye `above` the ground at (x, z), at rest.
fn world(x: f32, z: f32, above: f32) -> App {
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
        .init_resource::<Culling>()
        .add_systems(Update, (remesh_dirty_chunks, stream_terrain, cull_terrain).chain());
    let mut lod = TerrainLod::new(gen, window, Handle::default());
    lod.start_all(&terrain, &edits, eye);
    app.insert_resource(lod).insert_resource(terrain).insert_resource(edits);
    app.world_mut().spawn((Camera3d::default(), GlobalTransform::from_translation(eye)));
    rest(&mut app, "starting");
    app
}

/// Runs frames until nothing is left to build, remesh or cull again.
fn rest(app: &mut App, what: &str) {
    let started = Instant::now();
    let mut still = 0;
    while still < 5 {
        app.world_mut().resource_mut::<Time>().advance_by(Duration::from_millis(16));
        app.update();
        std::thread::sleep(Duration::from_millis(1));
        let w = app.world();
        let (lod, culling) = (w.resource::<TerrainLod>(), w.resource::<Culling>());
        let (built, wanted) = lod.start_progress();
        let busy = built < wanted || lod.building() > 0 || lod.stale_count() > 0 || lod.remeshing() || !w.resource::<DirtyChunks>().0.is_empty() || culling.task.is_some() || culling.dirty;
        still = if busy { 0 } else { still + 1 };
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
fn dig(app: &mut App, at: Vec3, radius: f32) {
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

/// The hidden parts are those a pass from scratch hides, on the culled
/// layer; nothing else is. Returns how many are hidden and drawn.
fn check(app: &mut App, what: &str) -> (usize, usize) {
    let eye = app.world_mut().query_filtered::<&GlobalTransform, MainCamera>().single(app.world()).unwrap().translation();
    let w = app.world();
    let (lod, culling, terrain) = (w.resource::<TerrainLod>(), w.resource::<Culling>(), w.resource::<Terrain>());
    let tree = Tree { split: lod.split(), leaves: lod.wanted() };
    let graph = SpaceGraph::new(&tree, &culling.data);
    let home = tree.leaf_at(eye.floor().as_ivec3()).unwrap();
    let cells = SampleSpaces::of_masks(&Masks::of_buffer(&terrain.chunk_buffer(lod.window.local(home))));
    let eyes = EyeBox::new(eye, EYE_SLACK);
    let cell = |p: IVec3| p - home.min();
    let (lo, hi) = eyes.cells();
    let at = cell(eye.floor().as_ivec3()).as_uvec3();
    let space = cells.space_at(at);
    let sight = graph.sight_walk_out(eye, eyes, space, cells.exits_from(at, cell(lo), cell(hi)).as_ref()).unwrap();
    let walk = graph.cave_walk(eye, space).unwrap();
    let (mut hidden, mut drawn) = (0, 0);
    for (key, parts) in lod.shown_parts() {
        for p in parts {
            let want = !p.tree && (!graph.sees_any(&walk, key, &p.spaces) || !sight.sees(&graph, key, &p.spaces, culling.data[&key].bounds));
            assert_eq!(culling.hides(p.entity), want, "{what}: {key:?}, ground {}", p.is_ground());
            assert_eq!(w.get::<RenderLayers>(p.entity).is_some_and(|l| *l == RenderLayers::layer(CULLED_LAYER)), want, "{what}: the layer of {key:?}");
            if p.is_ground() {
                *if want { &mut hidden } else { &mut drawn } += 1;
            }
        }
    }
    (hidden, drawn)
}

/// Built, dug into and loaded over, the world comes to rest each time, and
/// what is hidden is what a pass from scratch hides.
#[test]
fn a_world_changed_comes_to_rest_and_hides_the_same_as_from_scratch() {
    let mut app = world(150.0, 120.0, 3.0);
    let (hidden, drawn) = check(&mut app, "built");
    assert!(hidden > 50 && drawn > 50, "{hidden} hidden, {drawn} drawn: the view proves little");
    assert!(app.world().resource::<TerrainLod>().stand_in_count() > 0, "no stand-ins: the load below proves little");

    // A hole beside the eye, deep into whatever caves there are.
    let gen = WorldGen::default();
    let (x, z) = (165.0, 131.0);
    let top = gen.shape(x, z).height;
    for i in 0..12 {
        dig(&mut app, Vec3::new(x, top - 3.0 * i as f32, z), 3.0);
    }
    rest(&mut app, "dug");
    let dug = app.world().resource::<Culling>().data.values().filter(|d| d.inside.is_some()).count();
    assert!(dug > 0, "no dug chunk kept its inside");
    check(&mut app, "dug");

    // Every node marked stale at once, stand-ins too, as a load does.
    app.world_mut().resource_mut::<TerrainLod>().rebuild_all();
    rest(&mut app, "loaded");
    check(&mut app, "loaded");

    // From over the land much of what was hidden shows again.
    let eye = Vec3::new(120.0, gen.shape(120.0, 100.0).height + 60.0, 100.0);
    *app.world_mut().query_filtered::<&mut GlobalTransform, MainCamera>().single_mut(app.world_mut()).unwrap() = GlobalTransform::from_translation(eye);
    let before = app.world().resource::<Culling>().culled.clone();
    rest(&mut app, "moved");
    check(&mut app, "moved");
    let culling = app.world().resource::<Culling>();
    let again = before.iter().filter(|e| !culling.hides(**e) && app.world().get_entity(**e).is_ok()).count();
    assert!(again > 0, "nothing hidden came back: the move proves little");

    // Culling off: nothing is hidden, nor left on the culled layer.
    app.world_mut().resource_mut::<Culling>().set_on(false);
    rest(&mut app, "culling off");
    let w = app.world();
    assert!(w.resource::<Culling>().culled.is_empty());
    assert!(w.resource::<TerrainLod>().parts().values().flatten().all(|p| w.get::<RenderLayers>(p.entity).is_none()));
}
