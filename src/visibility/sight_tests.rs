//! The streaming and the fan of lines run together, as `world_tests.rs` runs the lines
//! through samples. `ATLAS_EXP` is read once a process, so each way has one of its own.
//! Half a minute each, so only when asked for:
//! `cargo test --release --lib sight_tests -- --ignored`.

use super::{sight::way, world_tests::{dig, rest, world}, *};

use std::sync::{atomic::{AtomicUsize, Ordering}, Arc};

use atlas_mesh::Masks;
use atlas_visibility::solids::Fill;
use atlas_world::{edits::EditStore, generator::WorldGen, lod::{node_buffer, BoundsCache}, terrain::CHUNK};

/// Every near chunk not drawn has hardly a point in sight, by lines through samples made
/// afresh; and one that isn't there has no mesh. How many are drawn, and not there.
fn check(app: &mut App, what: &str) -> (usize, usize) {
    let eye = app.world_mut().query_filtered::<&GlobalTransform, MainCamera>().single(app.world()).unwrap().translation();
    let w = app.world();
    let (lod, culling, edits) = (w.resource::<TerrainLod>(), w.resource::<Culling>(), w.resource::<EditStore>());
    let keys: Vec<NodeKey> = lod.wanted().iter().filter(|k| k.level < 3).copied().collect();
    let (next, cache) = (AtomicUsize::new(0), BoundsCache::default());
    let work = || {
        let mut out = Vec::new();
        while let Some(&k) = keys.get(next.fetch_add(1, Ordering::Relaxed)) {
            let lo = k.sample_origin();
            out.push((k, match node_buffer(k, &lod.gen, &edits.overlay(lo, lo + CHUNK as i32 * k.step()), &cache) {
                Some(b) => Chunk { fill: Fill::Samples(Arc::new(Masks::of_buffer(&b))), bounds: None },
                None => Chunk::uniform(cache.known_uniform(k).unwrap_or(false)),
            }));
        }
        out
    };
    let chunks: HashMap<NodeKey, Chunk> = std::thread::scope(|s| (0..4).map(|_| s.spawn(work)).collect::<Vec<_>>().into_iter().flat_map(|h| h.join().unwrap()).collect());
    let solids = Solids::new(&chunks, eye);
    let mut points = Seen::default();
    let drawn = |k: NodeKey| lod.is_shown(k) && !culling.hides(k) && !lod.is_beyond(k);
    for (&key, chunk) in chunks.iter().filter(|(k, _)| !drawn(**k)) {
        let tried = points.points(key, chunk, 1500);
        let seen = tried.iter().filter(|p| solids.clear(eye, **p, 1.5 * key.step() as f32)).count();
        assert!(seen * 50 <= tried.len(), "{what}: {key:?} is not drawn, and {seen} of {} points of it are in sight", tried.len());
    }
    let away: Vec<NodeKey> = lod.wanted().iter().filter(|k| lod.is_beyond(**k)).copied().collect();
    assert!(away.iter().all(|k| !lod.parts().contains_key(k)), "{what}: parts kept of a chunk not there");
    (lod.wanted().iter().filter(|k| drawn(**k)).count(), away.len())
}

/// Built, dug into, loaded over and seen from elsewhere, all in sight is drawn each time
/// and most of the rest isn't there. (Run by the test below.)
#[test]
fn child() {
    if way().is_none() {
        return;
    }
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
        other.set(p, atlas_voxel::Sample::new(255, atlas_voxel::Material::Stone));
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
    assert!(atlas_visibility::meta::canopy::Canopy::of(boxes.into_iter(), key.step() as f32).is_some());
}

fn run(way: &str) {
    let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "visibility::sight_tests::child", "--nocapture"]).env("ATLAS_EXP", way).output().unwrap();
    assert!(out.status.success(), "{way}: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
#[ignore = "half a minute"]
fn words_draw_all_that_is_in_sight() {
    run("words");
}

#[test]
#[ignore = "half a minute"]
fn tiers_draw_all_that_is_in_sight() {
    run("tiers");
}
