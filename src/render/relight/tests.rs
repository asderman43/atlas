//! Relighting on a real graphics card, held to what a build works out on the CPU: a world is
//! streamed, dug and built in, and the vertices are read back. It needs a card, and says so and
//! passes where there is none; with `ATLAS_NEED_GPU` set it fails there.
//!
//! `cargo test --release -p atlas --lib relit -- --nocapture` prints what it costs too
//! (`WGPU_BACKEND=dx12` for DirectX).

mod world;

use atlas_mesh::Packed;
use atlas_world::{edits::EditStore, terrain::CHUNK};
use bevy::{
    diagnostic::{DiagnosticPath, DiagnosticsStore},
    platform::collections::{HashMap, HashSet},
    render::renderer::RenderAdapterInfo,
};

use super::*;
use world::{app, edit, read_back, rest, start};

/// What a comparison found: vertices, and those whose `s` is a step or more from a build's.
#[derive(Clone, Copy, Debug, Default)]
struct Found {
    meshes: usize,
    vertices: usize,
    one_off: usize,
    more_off: usize,
    /// Vertices whose `s` is another than when last compared, in chunks not built since.
    rewritten: usize,
}

/// Per chunk its build, and every `s` of its ground.
type Suns = HashMap<NodeKey, (u32, Vec<u8>)>;

/// Every chunk that can be relit and its caps, held to a build from the same edits. All but
/// `s` is to be the same to the bit.
fn compare(app: &App, what: &str, last: &mut Suns) -> Found {
    let lod = app.world().resource::<TerrainLod>();
    let edits = app.world().resource::<EditStore>();
    let chunks = lod.relightable();
    let ids: Vec<AssetId<Mesh>> = chunks.iter().flat_map(|c| c.2.iter().map(|m| m.1)).collect();
    let mut on_card = read_back(app, &ids).into_iter();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let fresh: HashMap<NodeKey, (Packed, [Option<Packed>; 6])> = std::thread::scope(|s| {
        let work = || std::iter::from_fn(|| chunks.get(next.fetch_add(1, Ordering::Relaxed))).map(|c| (c.0, lod.built_afresh(c.0, edits))).collect::<Vec<_>>();
        let threads: Vec<_> = (0..4).map(|_| s.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    let mut found = Found::default();
    for (key, build, meshes) in &chunks {
        let (ground, caps) = &fresh[key];
        for (face, _) in meshes {
            let got = on_card.next().unwrap();
            let want = face.map_or(ground, |f| caps[f].as_ref().expect("a cap where there is one"));
            assert_eq!(got.len(), want.positions.len(), "{what}: vertices of {key:?}, cap {face:?}");
            found.meshes += 1;
            if face.is_none() {
                let suns: Vec<u8> = got.iter().map(|v| (v[5] >> 24 & 15) as u8).collect();
                let had = last.insert(*key, (*build, suns.clone())).filter(|h| h.0 == *build);
                found.rewritten += had.map_or(0, |h| h.1.iter().zip(&suns).filter(|(a, b)| a != b).count());
            }
            for (v, got) in got.iter().enumerate() {
                let want = want.vertex(v);
                assert_eq!((&got[..5], got[5] & 0xf0ff_ffff), (&want[..5], want[5] & 0xf0ff_ffff), "{what}: {key:?}, cap {face:?}, vertex {v}: more than its sun is another");
                let off = (got[5] >> 24 & 15).abs_diff(want[5] >> 24 & 15);
                found.vertices += 1;
                found.one_off += (off == 1) as usize;
                found.more_off += (off > 1) as usize;
                if off > 1 && found.more_off <= 5 {
                    let at = key.to_world(Vec3::from_array([0, 1, 2].map(|i| f32::from_bits(got[i]))));
                    eprintln!("{what}: {key:?}, cap {face:?}, at {at}: s {} on the card, {} built", got[5] >> 24 & 15, want[5] >> 24 & 15);
                }
            }
        }
    }
    eprintln!("{what}: {found:?}");
    found
}

/// How far from `foot` the shadow of what stands there goes, over the ground straight away from
/// the sun, and over how many chunks: from the vertices on the card.
fn shadow(app: &App, foot: Vec3) -> (f32, usize) {
    let lod = app.world().resource::<TerrainLod>();
    let chunks: Vec<_> = lod.relightable().into_iter().filter(|c| c.0.level == 0).collect();
    let ids: Vec<AssetId<Mesh>> = chunks.iter().map(|c| c.2[0].1).collect();
    let away = Vec2::new(1.0, -1.0).normalize();
    let mut dark = Vec::new();
    for ((key, ..), vertices) in chunks.iter().zip(read_back(app, &ids)) {
        for v in vertices {
            let p = key.to_world(Vec3::from_array([0, 1, 2].map(|i| f32::from_bits(v[i]))));
            let (along, off) = ((p - foot).xz().dot(away), (p - foot).xz().perp_dot(away));
            let ground = (p.y - lod.gen.shape(p.x, p.z).height).abs() < 2.0;
            if off.abs() < 1.5 && (6.0..90.0).contains(&along) && ground && v[5] >> 24 & 15 < 8 {
                dark.push((along, *key));
            }
        }
    }
    dark.sort_by(|a, b| a.0.total_cmp(&b.0));
    // As far as it goes on: other shade may lie beyond it.
    let end = dark.windows(2).position(|w| w[1].0 - w[0].0 > 3.0).map_or(dark.len(), |i| i + 1);
    let over: HashSet<NodeKey> = dark[..end].iter().map(|d| d.1).collect();
    (dark[..end].last().map_or(0.0, |d| d.0), over.len())
}

#[test]
fn a_relit_chunk_is_as_a_build_after_the_same_edits() {
    let Some(mut app) = app() else { return };
    let card = app.world().resource::<RenderAdapterInfo>();
    eprintln!("on {} by {:?}", card.name, card.backend);
    let (x, z) = (150.0, 120.0);
    start(&mut app, x, z);
    rest(&mut app, "built");
    let gen = app.world().resource::<TerrainLod>().gen.clone();
    let video = |app: &App| app.sub_app(RenderApp).world().resource::<card::Card>().video_bytes();
    let [solid, edits] = video(&app);
    assert!(solid > 0 && edits == 0, "before any edit: {solid} bytes of chunks, {edits} of edits");
    let mut suns = Suns::default();
    assert!(compare(&app, "built", &mut suns).more_off == 0);

    let builds = |app: &App| app.world().resource::<TerrainLod>().relightable().into_iter().map(|c| (c.0, c.1)).collect::<HashMap<_, _>>();
    let ground = |x: f32, z: f32| gen.shape(x, z).height;
    let foot = Vec3::new(104.0, ground(104.0, 170.0), 170.0);
    let tower = |app: &mut App, dig: bool| {
        // 40 high: 36.5 to the middle of the topmost ball.
        for i in 0..14 {
            edit(app, foot + Vec3::Y * 2.8 * i as f32, if dig { 5.0 } else { 3.5 }, dig);
            // Some frames between: plans, remeshes and builds cross one another.
            if i % 3 == 0 {
                app.update();
            }
        }
    };
    // How many vertices of chunks that aren't built again have other light then, at least.
    for (what, tool, rewritten) in [
        ("a tower", (&|app: &mut App| tower(app, false)) as &dyn Fn(&mut App), 200),
        ("a pit in its shade", &|app| (0..5).for_each(|i| edit(app, Vec3::new(140.0, ground(140.0, 134.0) - 2.5 * i as f32, 134.0), 4.0, true)), 0),
        ("a wall by a chunk's border", &|app| (0..30).for_each(|i| edit(app, Vec3::new(138.0 + (i % 6) as f32 * 3.0, ground(146.0, 130.0) + (i / 6) as f32 * 4.0, 130.0), 3.0, false)), 50),
        ("sixty edits anywhere, one after another", &|app| {
            let mut random = 5u32;
            let mut next = |n: u32| {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (random >> 8) % n
            };
            for _ in 0..60 {
                let (x, z) = (20.0 + next(200) as f32, 20.0 + next(200) as f32);
                let up = next(24) as f32 - 6.0;
                edit(app, Vec3::new(x, ground(x, z) + up, z), 3.0 + next(4) as f32, next(2) == 0);
                (0..next(4)).for_each(|_| app.update());
            }
        }, 20),
        ("the tower dug away", &|app| tower(app, true), 200),
    ] {
        let had = builds(&app);
        let stamp = app.world().resource::<EditStore>().stamp();
        let before = app.world().resource::<TerrainLod>().relight.relit;
        tool(&mut app);
        rest(&mut app, what);
        let found = compare(&app, what, &mut suns);
        assert!(found.more_off == 0 && found.one_off * 1000 < found.vertices, "{what}: {found:?}");
        let relit = app.world().resource::<TerrainLod>().relight.relit - before;
        let now = builds(&app);
        let rebuilt: Vec<NodeKey> = now.iter().filter(|(k, b)| had.get(*k).is_some_and(|h| h != *b)).map(|(k, _)| *k).collect();
        for key in &rebuilt {
            let lo = key.sample_origin();
            let changed = app.world().resource::<EditStore>().edited_in_since(lo, lo + CHUNK as i32 * key.step(), stamp);
            assert!(changed, "{what}: {key:?} was meshed again, and no sample of it is another");
        }
        let coarse = app.world().resource::<TerrainLod>().relightable().iter().filter(|c| c.0.level > 0).count();
        eprintln!("{what} ({coarse} chunks of level 1): {relit} chunks relit, {} of {} built again", rebuilt.len(), now.len());
        assert!(found.rewritten >= rewritten, "{what}: only {found:?}");
        if what == "a tower" {
            let (long, chunks) = shadow(&app, foot);
            eprintln!("its shadow is {long:.0} long, over {chunks} chunks");
            assert!((long - 57.0).abs() <= 8.0 && chunks > 1, "a shadow {long} long, over {chunks} chunks");
        }
    }
    let [solid, edits] = video(&app);
    eprintln!("on the card: {} KB of chunks, {} KB of edits", solid / 1024, edits / 1024);
    assert!(solid + edits < 15 << 20, "{solid} and {edits} bytes on the card");
    let passes = &app.sub_app(RenderApp).world().resource::<card::Card>().passes;
    let (n, meshes, vertices) = passes.iter().fold((0, 0, 0), |(n, m, v), p| (n + 1, m + p.0, v + p.1));
    // What a pass costs whatever is in it, and a mesh more, by least squares.
    let mean = |f: &dyn Fn(&(usize, u32, f64)) -> f64| passes.iter().map(f).sum::<f64>() / n as f64;
    let (x, y) = (mean(&|p| p.0 as f64), mean(&|p| p.2));
    let each = mean(&|p| (p.0 as f64 - x) * (p.2 - y)) / mean(&|p| (p.0 as f64 - x).powi(2)).max(1e-9);
    eprintln!("{n} passes, {meshes} meshes, {vertices} vertices; CPU {:.0} us a pass and {each:.1} a mesh", y - each * x);
    let times: Vec<f64> = app.world().resource::<DiagnosticsStore>().iter().filter(|d| *d.path() == DiagnosticPath::from_components(["render", "relight", "elapsed_gpu"])).flat_map(|d| d.values().copied()).collect();
    // (Bevy keeps the last 120.)
    let of: u32 = passes.iter().rev().take(times.len()).map(|p| p.1).sum();
    let ms: f64 = times.iter().sum();
    eprintln!("the card took {ms:.1} ms for {} passes of {of} vertices: {:.2} ms for 10 000", times.len(), ms * 1e4 / of as f64);
}
