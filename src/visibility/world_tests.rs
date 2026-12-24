//! The streaming and the culling run together, without a window or a GPU: a
//! world is built round an eye, changed, and must come to rest with all that is in sight
//! drawn, and most of the rest not there.

use super::*;

use std::{sync::atomic::{AtomicUsize, Ordering}, time::{Duration, Instant}};

use atlas_mesh::Masks;
use atlas_voxel::{Material, Sample, S_MAX};
use atlas_world::{edits::EditStore, generator::WorldGen, lod::{node_buffer, BoundsCache, Window, LEVELS}, terrain::{brush, Terrain, CHUNK}};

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
        .add_systems(Update, (remesh_dirty_chunks, stream_terrain, cull_terrain).chain());
    let mut lod = TerrainLod::new(gen, window, Handle::default());
    let culling = Culling::default();
    lod.start_all(eye);
    app.insert_resource(culling).insert_resource(lod).insert_resource(terrain).insert_resource(edits);
    app.world_mut().spawn((Camera3d::default(), GlobalTransform::from_translation(eye)));
    rest(&mut app, "starting");
    app
}

/// Runs frames until nothing is left to build or remesh, and enough more for
/// every chunk to be looked at.
fn rest(app: &mut App, what: &str) {
    let started = Instant::now();
    let mut still = 0;
    while still < 400 {
        app.world_mut().resource_mut::<Time>().advance_by(Duration::from_millis(16));
        app.update();
        let w = app.world();
        let (lod, culling) = (w.resource::<TerrainLod>(), w.resource::<Culling>());
        let (built, wanted) = lod.start_progress();
        let busy = !culling.sight().settled() || built < wanted || lod.building() > 0 || lod.stale_count() > 0 || lod.remeshing() || !w.resource::<DirtyChunks>().0.is_empty();
        still = if busy { 0 } else { still + 1 };
        if busy {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            started.elapsed() < Duration::from_secs(180),
            "{what}: never at rest: {built} of {wanted} nodes, {} building, {} stale",
            lod.building(),
            lod.stale_count()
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

/// The world's samples, made afresh: what the culling is held to shares nothing with it.
struct Samples(HashMap<NodeKey, Result<Masks, bool>>);

impl Samples {
    fn of(lod: &TerrainLod, edits: &EditStore) -> Samples {
        let keys: Vec<NodeKey> = lod.wanted().iter().copied().collect();
        let (next, cache) = (AtomicUsize::new(0), BoundsCache::default());
        let work = || {
            let mut out = Vec::new();
            while let Some(&k) = keys.get(next.fetch_add(1, Ordering::Relaxed)) {
                let lo = k.sample_origin();
                let buffer = node_buffer(k, &lod.gen, &edits.overlay(lo, lo + CHUNK as i32 * k.step()), &cache);
                out.push((k, buffer.map(|b| Masks::of_buffer(&b)).ok_or_else(|| cache.known_uniform(k).unwrap_or(false))));
            }
            out
        };
        Samples(std::thread::scope(|s| (0..4).map(|_| s.spawn(work)).collect::<Vec<_>>().into_iter().flat_map(|h| h.join().unwrap()).collect()))
    }

    /// Whether a line from `a` gets to within `short` of `b`, half a sample at a time.
    fn clear(&self, a: Vec3, b: Vec3, short: f32) -> bool {
        let (way, length) = ((b - a).normalize(), a.distance(b) - short);
        let (mut t, mut level) = (0.0, 0);
        while t < length {
            let p = a + way * t;
            let at = p.floor().as_ivec3();
            let Some((key, of)) = (level..LEVELS).chain(0..level).find_map(|l| self.0.get_key_value(&NodeKey::holding(at, l))) else { return true };
            level = key.level;
            match of {
                Err(true) => return false,
                Err(false) => {}
                Ok(m) => {
                    let s = ((p - key.sample_origin().as_vec3()) / key.step() as f32).round().as_uvec3();
                    if m.row(s.y as usize & 63, s.z as usize & 63) >> (s.x & 63) & 1 != 0 {
                        return false;
                    }
                }
            }
            t += key.step() as f32 * 0.5;
        }
        true
    }
}

/// Every chunk not drawn has hardly a place in sight; and one that isn't there has no mesh.
/// How many are drawn, and not there.
fn check(app: &mut App, what: &str) -> (usize, usize) {
    let eye = app.world_mut().query_filtered::<&GlobalTransform, MainCamera>().single(app.world()).unwrap().translation();
    let w = app.world();
    let (lod, culling) = (w.resource::<TerrainLod>(), w.resource::<Culling>());
    let samples = Samples::of(lod, w.resource::<EditStore>());
    let drawn = |k: NodeKey| lod.is_shown(k) && !culling.hides(k) && !lod.is_beyond(k);
    let mut random = 7u32;
    let mut next = |n: usize| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (random >> 8) as usize % n
    };
    for (&key, of) in samples.0.iter().filter(|(k, _)| !drawn(**k)) {
        let Ok(m) = of else { continue };
        let (mut tried, mut seen) = (0, 0);
        for i in 0..6000 {
            // The top of a column, or anywhere.
            let (x, z) = (2 + next(60), 2 + next(60));
            let y = if i % 2 == 0 { (2..62).rev().find(|&y| m.cut(y, z) >> x & 1 != 0) } else { Some(2 + next(60)).filter(|&y| m.cut(y, z) >> x & 1 != 0) };
            let Some(y) = y else { continue };
            let p = key.to_world(Vec3::new(x as f32, y as f32, z as f32) + 0.5);
            tried += 1;
            seen += samples.clear(eye, p, 1.5 * key.step() as f32) as usize;
            if tried == 400 {
                break;
            }
        }
        assert!(seen * 50 <= tried.max(50), "{what}: {key:?} is not drawn, and {seen} of {tried} places of it are in sight");
    }
    let away: Vec<NodeKey> = lod.wanted().iter().filter(|k| lod.is_beyond(**k)).copied().collect();
    assert!(away.iter().all(|k| !lod.parts().contains_key(k)), "{what}: parts kept of a chunk not there");
    for (key, parts) in lod.shown_parts() {
        for p in parts {
            assert_eq!(w.get::<RenderLayers>(p.entity).is_some_and(|l| *l == RenderLayers::layer(CULLED_LAYER)), culling.hides(key) && !p.tree, "{what}: the layer of {key:?}");
        }
    }
    (lod.wanted().iter().filter(|k| drawn(**k)).count(), away.len())
}

/// Built, dug into, loaded over and seen from elsewhere, all in sight is drawn each time
/// and most of the rest isn't there.
#[test]
fn a_world_changed_comes_to_rest_with_all_in_sight_drawn() {
    let mut app = world(150.0, 120.0, 3.0);
    let (drawn, away) = check(&mut app, "built");
    assert!(drawn > 30 && away > 300, "{drawn} drawn, {away} not there: the view proves little");
    let gen = app.world().resource::<TerrainLod>().gen.clone();
    let top = gen.shape(165.0, 131.0).height;
    for i in 0..12 {
        dig(&mut app, Vec3::new(165.0, top - 3.0 * i as f32, 131.0), 3.0);
    }
    rest(&mut app, "dug");
    check(&mut app, "dug");
    // Another world loaded over it: the hole gone, a wall before the eye, a cavern far off
    // under the ground. What was known of the old one mustn't stay.
    let mut other = EditStore::default();
    for i in 0..60 * 40 * 6 {
        let p = IVec3::new(180 + i % 6, top as i32 - 10 + i / 6 % 40, 90 + i / 240);
        other.set(p, Sample::new(255, Material::Stone));
    }
    app.insert_resource(other);
    app.world_mut().resource_mut::<TerrainLod>().rebuild_all();
    let (gen2, origin) = (gen.clone(), app.world().resource::<TerrainLod>().window.origin);
    let terrain = crate::terrain::window::build_window(&gen2, app.world().resource::<EditStore>(), origin, None);
    app.insert_resource(terrain);
    rest(&mut app, "loaded");
    check(&mut app, "loaded");
    let eye = Vec3::new(120.0, gen.shape(120.0, 100.0).height + 60.0, 100.0);
    *app.world_mut().query_filtered::<&mut GlobalTransform, MainCamera>().single_mut(app.world_mut()).unwrap() = GlobalTransform::from_translation(eye);
    rest(&mut app, "moved");
    let (more, _) = check(&mut app, "moved");
    assert!(more > drawn, "{more} drawn from high up, {drawn} from the ground");
}

/// Far trees are cards, whose mesh says nothing of their height: they are met all the same.
#[test]
fn far_trees_stand_up_too() {
    use atlas_world::{edits::Overlay, foliage::{place, Felled}};
    let gen = WorldGen::default();
    let (key, trees) = (-3..3).flat_map(|z| (-3..3).map(move |x| NodeKey { level: 4, index: IVec3::new(x, 0, z) })).find_map(|k| {
        let b = node_buffer(k, &gen, &Overlay::default(), &BoundsCache::default())?;
        let trees = place(&gen, k, &b, &Felled::default());
        (!trees.is_empty()).then_some((k, trees))
    }).expect("trees");
    let extents = [Vec2::splat(4.0); crate::render::foliage::impostors::KINDS.len()];
    let (mesh, ..) = crate::render::foliage::impostors::cards_mesh(&trees, key.sample_origin().as_vec3(), key.step(), 1.0, &extents).unwrap();
    let boxes = sight::foliage_boxes(key, &mesh, Some(&trees));
    assert!(boxes.len() == trees.len() && boxes.iter().all(|(lo, hi)| hi.y > lo.y));
    assert!(atlas_visibility::canopy::Canopy::of(boxes.into_iter(), key.step() as f32).is_some());
}
