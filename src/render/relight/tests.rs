//! Relighting on a real graphics card, held to what a build works out on the CPU: a world is
//! streamed, dug and built in, and the vertices are read back. It needs a card, and says so and
//! passes where there is none; with `ATLAS_NEED_GPU` set it fails there.
//!
//! `cargo test --release -p atlas --lib relit -- --nocapture` prints what it costs too
//! (`WGPU_BACKEND=dx12` for DirectX).

mod borders;
mod plain;
mod shade;
mod world;

use atlas_world::{edits::EditStore, terrain::CHUNK};
use bevy::{
    diagnostic::{DiagnosticPath, DiagnosticsStore},
    platform::collections::{HashMap, HashSet},
    render::renderer::RenderAdapterInfo,
};

use super::*;
use crate::{render::light::torches::Torches, terrain::stream::relight::trees::Had};
use plain::Lighting;
use world::{app, edit, read_back, rest, start};

/// What a comparison found: vertices, and those whose `s` is a step or more from a build's.
/// Then their sky light (of 126 steps) and torch light (of 15) against the plain way
/// ([`plain`]): how many are off, and by how much at most; caps' sky light apart, whose occlusion
/// is only nearly the ground's.
#[derive(Clone, Copy, Debug, Default)]
struct Found {
    meshes: usize,
    vertices: usize,
    one_off: usize,
    more_off: usize,
    /// Vertices whose `s` is another than when last compared, in chunks not built since.
    rewritten: usize,
    sky_off: (usize, u8),
    cap_sky_off: (usize, u8),
    torch_off: (usize, u8),
    /// Vertices torches light, and those with other sky light than their chunk alone gives them.
    torch_lit: usize,
    over_borders: usize,
    /// Vertices two chunks of a level share on a face, in the sun of either, and those of them whose
    /// `s` is off by over a quarter.
    seams: (usize, usize),
    /// Chunks other chunks shade.
    shaded: usize,
}

impl Found {
    /// Panics if any light is off by more than rounding.
    fn check(&self, what: &str) {
        assert!(self.more_off == 0 && self.one_off * 1000 < self.vertices, "{what}, the sun: {self:?}");
        assert!(self.seams.1 * 100 <= self.seams.0, "{what}, the sun over borders: {self:?}");
        assert!(self.sky_off.1 <= 1 && self.sky_off.0 * 1000 < self.vertices, "{what}, the sky: {self:?}");
        assert!(self.torch_off.1 <= 1 && self.torch_off.0 * 1000 < self.vertices, "{what}, torches: {self:?}");
        assert!(self.cap_sky_off.1 <= 40, "{what}, caps: {self:?}");
    }
}

fn note(off: &mut (usize, u8), by: u8) {
    *off = (off.0 + (by > 0) as usize, off.1.max(by));
}

/// One world on the card at a time: they take a GB each.
static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Per chunk its build, and every `s` of its ground.
type Suns = HashMap<NodeKey, (u32, Vec<u8>)>;

/// Every chunk that can be relit and its caps, held to a build from the same edits, and their sky
/// and torch light to the plain way. All else is to be the same to the bit.
fn compare(app: &App, what: &str, last: &mut Suns) -> Found {
    let lod = app.world().resource::<TerrainLod>();
    let edits = app.world().resource::<EditStore>();
    let chunks = lod.relightable();
    let ids: Vec<AssetId<Mesh>> = chunks.iter().flat_map(|c| c.2.iter().map(|m| m.1)).collect();
    let mut on_card = read_back(app, &ids).into_iter();
    let samples = lod.light_sources(edits);
    let rock = lod.relight.suns.sources();
    // Per level and place, `s` of vertices on chunks' faces.
    let mut on_faces: HashMap<(u8, [u32; 3]), (NodeKey, u8)> = HashMap::default();
    let torches = app.world().get_resource::<Torches>().map_or(&[][..], |t| &t.0);
    let lighting = Lighting { gen: &lod.gen, world: &samples, torches };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let one = |key: NodeKey| {
        let shade = shade::from_others(&samples, &rock, key);
        let (mut ground, caps) = lod.built_afresh(key, edits, &shade);
        let alone: Vec<i8> = ground.normals.iter().map(|n| n[3]).collect();
        let levels = lighting.levels(key, &lod.light_sources_of(key));
        ground.light_by(samples[&key].as_ref().unwrap(), [1.5, 0.75][key.level as usize], |p| levels.at(&levels.sky, p) / 15.0);
        let over = ground.normals.iter().zip(alone).filter(|(n, a)| n[3].abs_diff(*a) > 1).count();
        (ground, caps, levels, over, shade.iter().any(|row| *row != 0))
    };
    let fresh: HashMap<NodeKey, _> = std::thread::scope(|s| {
        let work = || std::iter::from_fn(|| chunks.get(next.fetch_add(1, Ordering::Relaxed))).map(|c| (c.0, one(c.0))).collect::<Vec<_>>();
        let threads: Vec<_> = (0..4).map(|_| s.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    let mut found = Found::default();
    let mut told = 0;
    for (key, build, meshes) in &chunks {
        let (ground, caps, levels, over, shaded) = &fresh[key];
        found.over_borders += over;
        found.shaded += *shaded as usize;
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
            let lights = match face {
                Some(face) => levels.cap(want, face / 2, ground),
                None => ground.positions.iter().zip(&ground.normals).map(|(p, n)| Some((n[3].unsigned_abs(), levels.at(&levels.torch, Vec3::from(*p)).round() as u8))).collect(),
            };
            for (v, got) in got.iter().enumerate() {
                let want = want.vertex(v);
                let sign = |n: u32| (n as i32) < 0;
                assert_eq!((&got[..3], got[3] & 0xff_ffff, sign(got[3]), got[4], got[5] & 0xff_ffff), (&want[..3], want[3] & 0xff_ffff, sign(want[3]), want[4], want[5] & 0xff_ffff), "{what}: {key:?}, cap {face:?}, vertex {v}: more than its light is another");
                let (sun, torch) = ((got[5] >> 24 & 15) as u8, (got[5] >> 28) as u8);
                let sky = ((got[3] >> 24) as u8 as i8).unsigned_abs();
                let (sky_want, torch_want) = lights[v].unwrap_or((sky, torch));
                let off = (sun.abs_diff((want[5] >> 24 & 15) as u8), sky.abs_diff(sky_want), torch.abs_diff(torch_want));
                found.vertices += 1;
                let p = [0, 1, 2].map(|i| f32::from_bits(got[i]));
                if face.is_none() && p.iter().any(|v| *v == 2.0 || *v == 62.0) {
                    let (other, had) = *on_faces.entry((key.level, key.to_world(p.into()).to_array().map(f32::to_bits))).or_insert((*key, sun));
                    if other != *key {
                        found.seams.0 += (sun > 0 || had > 0) as usize;
                        found.seams.1 += (sun.abs_diff(had) > 3) as usize;
                    }
                }
                found.one_off += (off.0 == 1) as usize;
                found.more_off += (off.0 > 1) as usize;
                note(if face.is_some() { &mut found.cap_sky_off } else { &mut found.sky_off }, off.1);
                note(&mut found.torch_off, off.2);
                found.torch_lit += (torch > 0) as usize;
                if (off.0 > 1 || off.1 > 1 && face.is_none() || off.2 > 1) && told < 8 {
                    told += 1;
                    let at = key.to_world(Vec3::from_array([0, 1, 2].map(|i| f32::from_bits(got[i]))));
                    eprintln!("{what}: {key:?}, cap {face:?}, at {at}: on the card s {sun}, sky {sky}, torch {torch}; s {} built, sky {sky_want} and torch {torch_want} the plain way", want[5] >> 24 & 15);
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
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut app) = app() else { return };
    let card = app.world().resource::<RenderAdapterInfo>();
    eprintln!("on {} by {:?}", card.name, card.backend);
    let (x, z) = (150.0, 120.0);
    start(&mut app, x, z);
    rest(&mut app, "built");
    let gen = app.world().resource::<TerrainLod>().gen.clone();
    let video = |app: &App| app.sub_app(RenderApp).world().resource::<card::Card>().video_bytes();
    let [solid, edits] = video(&app);
    assert!(solid > 0 && edits < 1 << 20, "before any edit: {solid} bytes of chunks, {edits} of edits and shade");
    let mut suns = Suns::default();
    compare(&app, "built", &mut suns).check("built");
    let mut wood = Had::default();
    let trees = |app: &App, what: &str, had: &mut Had| app.world().resource::<TerrainLod>().check_trees(app.world().resource::<EditStore>(), what, had);
    trees(&app, "built", &mut wood);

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
        found.check(what);
        let wood = trees(&app, what, &mut wood);
        assert!(what != "a tower" || wood.there.1 > 0, "{what}: no tree in its shade");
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
    let s = &app.world().resource::<TerrainLod>().relight.suns;
    eprintln!("{} chunks built, {} of them shaded by others, {} chunks again", s.built, s.lit_new, s.lit_again);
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
