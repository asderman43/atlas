//! Timing harness for the mesher, the generator, LOD and culling.
//!
//! ```bash
//! cargo run --release --example isosurface_bench
//! cargo run --release --example isosurface_bench -- --json=/tmp/b.json   # also every timing as JSON (ms)
//! ```
//!
//! Release only: the dev profile builds this crate at `opt-level = 1`.
//! `scripts/perf.py bench` runs builds of it against each other.

use std::time::{Duration, Instant};

/// The app's allocator, so the numbers match what the app pays.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use bevy::{
    math::{IVec3, UVec3, Vec2, Vec3},
    platform::collections::HashSet,
};
use atlas_voxel::{Material, VoxelBuffer};
use atlas_mesh::{flying_edges, test_maps, MeshOptions};
use atlas_world::{edits::{EditStore, Overlay}, generator::WorldGen, lod::{node_buffer, node_surface, select, BoundsCache, NodeKey, Window}, terrain::{Terrain, CHUNK}};
use atlas_visibility::{occluder::{Blocks, DepthCube, RockMap}, occlusion::{cave_walk, horizon_hidden, CullData, Tree}, pieces::{mesh_options, surface_pieces, ALL_PIECES}, regions::Regions, shadows::face_shadows, zones::{zone_walk, zones_of_cells, ZoneFaces, ZoneSet}};
use atlas::terrain::window::{build_window, WORLD_CHUNKS};

/// Timings for `--json`: name, mean ms.
static METRICS: std::sync::Mutex<Vec<(String, f64)>> = std::sync::Mutex::new(Vec::new());

/// Keeps a timing for `--json`.
fn metric(name: impl Into<String>, d: Duration) {
    METRICS.lock().unwrap().push((name.into(), d.as_secs_f64() * 1000.0));
}

/// Writes the timings to `--json=path`, if given: `{"metrics": {name: ms}}`.
fn write_json() {
    let Some(path) = std::env::args().find_map(|a| a.strip_prefix("--json=").map(str::to_string)) else { return };
    let metrics = METRICS.lock().unwrap();
    let body: Vec<String> = metrics.iter().map(|(k, v)| format!("  \"{}\": {v:.6}", k.replace('\\', "\\\\").replace('"', "\\\""))).collect();
    std::fs::write(&path, format!("{{\"metrics\": {{\n{}\n}}}}\n", body.join(",\n"))).expect("writing --json");
}

fn time<T>(runs: usize, mut f: impl FnMut() -> T) -> (Duration, Duration, T) {
    let mut out = f();
    let (mut total, mut best) = (Duration::ZERO, Duration::MAX);
    for _ in 0..runs {
        let start = Instant::now();
        out = f();
        let d = start.elapsed();
        total += d;
        best = best.min(d);
    }
    (total / runs as u32, best, out)
}

/// One chunk meshed on a pool's threads in bands (`flying_edges::mesh_parallel`)
/// against the sequential walk. `-- bands`: this section alone.
fn bands() {
    use bevy::tasks::{ComputeTaskPool, TaskPool};
    let pool = ComputeTaskPool::get_or_init(TaskPool::default);
    println!("-- one chunk in bands, pool of {} threads --", pool.thread_num());
    let terrain = {
        let mut t = Terrain::new(WORLD_CHUNKS);
        WorldGen::default().generate(&mut t);
        t
    };
    let maps = [
        ("sphere, grass", test_maps::sphere(64, 28.0, Material::Grass)),
        ("hills, grass", test_maps::hills(64, Material::Grass)),
        ("world chunk [0, 0, 0]", terrain.chunk_buffer(UVec3::new(0, 0, 0))),
        ("world chunk [1, 0, 2]", terrain.chunk_buffer(UVec3::new(1, 0, 2))),
        ("noise (worst case)", test_maps::pseudo_random(64, 1)),
    ];
    for (name, buffer) in &maps {
        let (one, _, _) = time(20, || flying_edges::mesh_chunk(buffer));
        metric(format!("bands {name}: 1"), one);
        print!("{name:<24} 1: {one:>8.2?}");
        for k in [2, 4, 8, 16, 30] {
            let (t, _, s) = time(20, || atlas::terrain::stream::mesh_chunk_on_pool(buffer, &atlas_mesh::Masks::of_buffer(buffer), &MeshOptions::chunk(64), k));
            assert!(s == flying_edges::mesh_chunk(buffer), "bands differ");
            metric(format!("bands {name}: {k}"), t);
            print!("  {k}: {t:>8.2?}");
        }
        let (serial, _, _) = time(20, || flying_edges::mesh_parallel(buffer, &atlas_mesh::Masks::of_buffer(buffer), &MeshOptions::chunk(64), 8, |f, k| (0..k).for_each(f)));
        println!("  8 bands on one thread: {serial:>8.2?}");
    }
}

fn mesh_row(name: &str, buffer: &VoxelBuffer, options: &MeshOptions) {
    let (mean, best, s) = time(20, || flying_edges::mesh(buffer, options));
    metric(format!("mesh {name}"), mean);
    println!(
        "{name:<28} {:>4}³  mean {:>8.2?}  best {:>8.2?}  {:>7} tris  {:>7} verts",
        buffer.size(),
        mean,
        best,
        s.triangle_count(),
        s.vertex_count()
    );
}

/// What a node build spends past its buffer, on one thread, summed over
/// the nodes selected round a camera (`docs/visibility.md`): the mesh, and
/// what the culling reads of the node. `-- build`: this section alone.
fn node_build(generator: &WorldGen) {
    println!("-- node build --");
    let window = Window::at_origin(WORLD_CHUNKS);
    let cache = BoundsCache::default();
    let mut leaves: Vec<NodeKey> = select(Vec3::new(-400.0, 60.0, 500.0), window, &HashSet::default()).leaves.into_iter().collect();
    leaves.sort_by_key(|k| (k.level, k.index.y, k.index.x, k.index.z));
    let nodes: Vec<(NodeKey, VoxelBuffer)> = leaves.iter().filter_map(|&k| node_buffer(k, generator, &Overlay::default(), &cache).map(|b| (k, b))).collect();
    let surfaces: Vec<_> = nodes.iter().map(|(_, b)| flying_edges::mesh_chunk(b)).collect();
    let (mesh, _, _) = time(3, || nodes.iter().map(|(_, b)| flying_edges::mesh_chunk(b).triangle_count()).sum::<usize>());
    let (cull, _, _) = time(3, || nodes.iter().zip(&surfaces).map(|((k, b), s)| CullData::of_node(*k, b, s).occlusion.spaces.len()).sum::<usize>());
    metric("node build: mesh", mesh);
    metric("node build: cull data", cull);
    println!("{} nodes with a surface: mesh {mesh:.2?}, cull data {cull:.2?} ({:.1?} a node)", nodes.len(), (mesh + cull) / nodes.len() as u32);
    // As a build does it: the masks once, read by the mesher and the culling.
    let (once, _, _) = time(3, || {
        nodes
            .iter()
            .map(|(k, b)| {
                let masks = atlas_mesh::Masks::of_buffer(b);
                let surface = flying_edges::mesh_chunk_masked(b, &masks);
                CullData::of_masks(*k, &masks, &surface, ALL_PIECES).1.len()
            })
            .sum::<usize>()
    });
    metric("node build: masks once", once);
    println!("  masks once, mesh and cull data: {once:.2?} ({:.1?} a node)", once / nodes.len() as u32);
    // As a build does it now: only the pieces at the surface meshed, caves
    // under it left for when they are seen (`docs/visibility.md`).
    let surface_only = |(k, b): &(NodeKey, VoxelBuffer)| {
        let masks = atlas_mesh::Masks::of_buffer(b);
        let wanted = surface_pieces(&masks);
        let options = mesh_options(b.size(), wanted);
        let surface = flying_edges::mesh_masked(b, &masks, &options);
        let triangles = surface.triangle_count();
        std::hint::black_box(CullData::of_masks(*k, &masks, &surface, wanted));
        triangles
    };
    let (surface, _, _) = time(3, || nodes.iter().map(surface_only).sum::<usize>());
    metric("node build: surface only", surface);
    let all: usize = surfaces.iter().map(|s| s.triangle_count()).sum();
    let kept: usize = nodes.iter().map(surface_only).sum();
    println!("  surface pieces only: {surface:.2?} ({:.1?} a node), {}k of {}k triangles", surface / nodes.len() as u32, kept / 1000, all / 1000);
}

fn main() {
    // `-- culling`: that section alone.
    if std::env::args().any(|a| a == "culling") {
        culling(&WorldGen::default(), Window::at_origin(WORLD_CHUNKS));
        write_json();
        return;
    }
    if std::env::args().any(|a| a == "bands") {
        bands();
        write_json();
        return;
    }
    if std::env::args().any(|a| a == "foliage") {
        foliage(&WorldGen::default());
        write_json();
        return;
    }
    if std::env::args().any(|a| a == "build") {
        node_build(&WorldGen::default());
        write_json();
        return;
    }
    println!("-- mesher --");
    let whole = MeshOptions::default();
    mesh_row("sphere, grass", &test_maps::sphere(64, 28.0, Material::Grass), &whole);
    mesh_row("sphere, stone", &test_maps::sphere(64, 28.0, Material::Stone), &whole);
    mesh_row("hills, grass", &test_maps::hills(64, Material::Grass), &whole);
    mesh_row("noise (worst case)", &test_maps::pseudo_random(64, 1), &whole);

    let generator = WorldGen::default();
    let mut terrain = Terrain::new(WORLD_CHUNKS);
    let start = Instant::now();
    generator.generate(&mut terrain);
    let first = start.elapsed();
    // Again, warm.
    let start = Instant::now();
    generator.generate(&mut terrain);
    metric("generate window", start.elapsed());
    println!("generate world {:?} samples: {:.2?} (first: {first:.2?})", terrain.dims(), start.elapsed());
    for c in [UVec3::new(0, 0, 0), UVec3::new(1, 0, 2)] {
        let buffer = terrain.chunk_buffer(c);
        mesh_row(&format!("world chunk {c}"), &buffer, &MeshOptions::chunk(CHUNK));
    }

    // The whole window: every core, as the demo does.
    let chunks: Vec<UVec3> = (0..WORLD_CHUNKS.z)
        .flat_map(|z| (0..WORLD_CHUNKS.y).flat_map(move |y| (0..WORLD_CHUNKS.x).map(move |x| UVec3::new(x, y, z))))
        .collect();
    let buffers: Vec<VoxelBuffer> = chunks.iter().map(|&c| terrain.chunk_buffer(c)).collect();
    let (mean, _, _) = time(5, || {
        std::thread::scope(|s| {
            let handles: Vec<_> = buffers.iter().map(|b| s.spawn(|| flying_edges::mesh_chunk(b))).collect();
            handles.into_iter().map(|h| h.join().unwrap().triangle_count()).sum::<usize>()
        })
    });
    metric("mesh window, all threads", mean);
    println!("whole world, {} chunks, CPU threads: {:.2?}", chunks.len(), mean);

    println!("-- LOD --");
    let window = Window::at_origin(WORLD_CHUNKS);
    for (name, key) in [
        ("level 0, hills", NodeKey { level: 0, index: IVec3::new(-8, 0, 10) }),
        ("level 2, mountains", NodeKey { level: 2, index: IVec3::new(4, 0, -3) }),
        ("level 4, coast", NodeKey { level: 4, index: IVec3::new(1, 0, -1) }),
        ("level 0, sky (empty)", NodeKey { level: 0, index: IVec3::new(-8, 4, 10) }),
        ("level 0, deep caves", NodeKey { level: 0, index: IVec3::new(24, -1, 20) }),
        ("level 2, deep caves", NodeKey { level: 2, index: IVec3::new(6, -1, 5) }),
    ] {
        let (mean, _, buffer) = time(5, || node_buffer(key, &generator, &Overlay::default(), &BoundsCache::default()));
        let tris = buffer.as_ref().and_then(|b| node_surface(b, 0b11_1111)).map_or(0, |s| s.triangle_count());
        let (mesh, _, _) = time(5, || buffer.as_ref().map(|b| node_surface(b, 0b11_1111)));
        metric(format!("node generate {name}"), mean);
        metric(format!("node mesh + skirts {name}"), mesh);
        println!("{name:<28} generate {mean:>8.2?}  mesh + skirts {mesh:>8.2?}  {tris:>7} tris");
    }
    let camera = Vec3::new(-400.0, 60.0, 500.0);
    let (mean, _, s) = time(20, || select(camera, window, &HashSet::default()));
    metric("lod select", mean);
    println!("select around the camera: {:.2?}, {} nodes", mean, s.leaves.len());
    // The whole view, built on every core as the demo's first frame does.
    // Bottom-up, as the demo orders them, so a stack's sky finds its bounds.
    let mut leaves: Vec<NodeKey> = s.leaves.iter().filter(|k| !window.owns(**k)).copied().collect();
    leaves.sort_by_key(|k| (k.index.y < 0, k.index.y));
    let (mean, _, tris) = time(2, || {
        let cache = BoundsCache::default();
        std::thread::scope(|scope| {
            let jobs: Vec<_> = leaves
                .iter()
                .map(|&k| {
                    let (generator, cache) = (&generator, &cache);
                    scope.spawn(move || node_buffer(k, generator, &Overlay::default(), cache).and_then(|b| node_surface(&b, 0b11_1111)).map_or(0, |s| s.triangle_count()))
                })
                .collect();
            jobs.into_iter().map(|h| h.join().unwrap()).sum::<usize>()
        })
    });
    metric("whole view, all threads", mean);
    println!("whole view, CPU threads: {mean:.2?}, {tris} tris");

    culling(&generator, window);
    node_build(&generator);

    // Moving the window: what `follow_camera_with_window` builds on the
    // async pool, two chunks over (generate, edits).
    let edits = EditStore::default();
    let mut at = IVec3::ZERO;
    let (mean, best, _) = time(4, || {
        at.x += 2;
        build_window(&generator, &edits, at, None).chunks()
    });
    metric("window move", mean);
    println!("window move (terrain): mean {mean:.2?}, best {best:.2?}");
    write_json();
}

static VERTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static PACKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static BYTES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Culling (`docs/culling.md`): the whole view's data, then the cave walk
/// and the horizon from eyes on the ground and high up.
fn culling(generator: &WorldGen, window: Window) {
    println!("-- culling --");
    // Culling (`docs/culling.md`): the whole view's data, then the cave walk
    // and the horizon from eyes on the ground, on a hill and high up.
    for (name, xz, above) in [("valley floor", Vec2::new(-400.0, 500.0), 2.0), ("on the ground", Vec2::new(150.0, 120.0), 2.0), ("high up", Vec2::new(150.0, 120.0), 300.0), ("far, caves", Vec2::new(1500.0, 1200.0), 2.0), ("spike flight", Vec2::new(-795.0, -194.0), 40.0)] {
        let ground = generator.shape(xz.x, xz.y).height;
        let eye = Vec3::new(xz.x, ground + above, xz.y);
        let s = select(eye, window, &HashSet::default());
        let cache = BoundsCache::default();
        let mut keys: Vec<NodeKey> = s.leaves.clone();
        keys.sort_by_key(|k| (k.index.y < 0, k.index.y));
        // Per node, its cull data, its triangles per open space, its ground
        // mesh's triangles and blocks (skirts left out), and per grain of
        // [`GRAINS`] its zone faces and zones with triangles.
        type Node = (NodeKey, CullData, Vec<(u16, usize)>, usize, Option<Blocks>, Vec<(ZoneFaces, ZoneSet)>);
        let built: Vec<Node> = std::thread::scope(|scope| {
            let jobs: Vec<_> = keys
                .iter()
                .map(|&k| {
                    let (generator, cache) = (generator, &cache);
                    scope.spawn(move || match node_buffer(k, generator, &Overlay::default(), cache) {
                        Some(b) => {
                            let surface = node_surface(&b, 0b11_1111).unwrap_or_default();
                            VERTS.fetch_add(surface.vertex_count(), std::sync::atomic::Ordering::Relaxed);
                            if !surface.is_empty() {
                                let mesh = atlas::render::terrain::material::terrain_mesh(surface.clone(), |_| 1.0);
                                PACKED.fetch_add(mesh.count_vertices(), std::sync::atomic::Ordering::Relaxed);
                                BYTES.fetch_add(mesh.count_vertices() * 20 + mesh.indices().map_or(0, |i| i.len() * if matches!(i, bevy::render::mesh::Indices::U16(_)) { 2 } else { 4 }), std::sync::atomic::Ordering::Relaxed);
                            }
                            let cull = CullData::of_node(k, &b, &surface);
                            let regions = Regions::of_buffer(&b);
                            let mut per: std::collections::BTreeMap<u16, usize> = Default::default();
                            for t in surface.triangles() {
                                *per.entry(regions.space_index_of_point((t[0] + t[1] + t[2]) / 3.0)).or_default() += 1;
                            }
                            let ground = flying_edges::mesh_chunk(&b);
                            let blocks = Blocks::touched(&ground.positions, &ground.indices);
                            let masks = atlas_mesh::Masks::of_buffer(&b);
                            let zones = GRAINS.iter().map(|&g| (ZoneFaces::of_masks(&masks, g), zones_of_cells(&masks, g, |_, _| u64::MAX))).collect();
                            (k, cull, per.into_iter().collect(), ground.triangle_count(), blocks, zones)
                        }
                        None => {
                            let solid = cache.known_uniform(k).unwrap_or(false);
                            (k, CullData::uniform(solid), Vec::new(), 0, None, GRAINS.iter().map(|&g| (ZoneFaces::uniform(g, solid), ZoneSet::default())).collect())
                        }
                    })
                })
                .collect();
            jobs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let data: bevy::platform::collections::HashMap<NodeKey, CullData> = built.iter().map(|(k, d, ..)| (*k, d.clone())).collect();
        let tris: bevy::platform::collections::HashMap<NodeKey, usize> = built.iter().map(|(k, _, t, ..)| (*k, t.iter().map(|p| p.1).sum())).collect();
        let parts: Vec<(NodeKey, u16, usize)> = built.iter().flat_map(|(k, _, t, ..)| t.iter().map(|&(s, n)| (*k, s, n))).collect();
        let tris_total: usize = built.iter().flat_map(|b| b.2.iter().map(|p| p.1)).sum();
        let (v, pv, bytes) = (VERTS.swap(0, std::sync::atomic::Ordering::Relaxed), PACKED.swap(0, std::sync::atomic::Ordering::Relaxed), BYTES.swap(0, std::sync::atomic::Ordering::Relaxed));
        println!("  meshes: {} k vertices ({} MB at 40 B, 32-bit indices {} MB) -> packed {} k vertices, {} MB with indices", v / 1000, (v * 40) >> 20, (tris_total * 12) >> 20, pv / 1000, bytes >> 20);
        let spaces: usize = data.values().map(|d| d.occlusion.spaces.len()).sum();
        let most = data.values().map(|d| d.occlusion.spaces.len()).max().unwrap_or(0);
        println!("  {spaces} open spaces ({} MB of face masks), at most {most} in a node", (spaces * std::mem::size_of::<atlas_visibility::occlusion::Space>()) >> 20);
        let leaves: HashSet<NodeKey> = s.leaves.iter().copied().collect();
        let tree = Tree { split: &s.split, leaves: &leaves };
        // The walk starts in the eye's open space (from its node's buffer).
        let home = tree.leaf_at(eye.floor().as_ivec3());
        let (space_t, _, space) = time(5, || {
            home.and_then(|k| node_buffer(k, generator, &Overlay::default(), &cache).and_then(|b| Regions::of_buffer(&b).space_at((eye.floor().as_ivec3() - k.min()).as_uvec3())))
        });
        let (walk_t, _, reached) = time(5, || cave_walk(eye, &tree, &data, space));
        let (horizon_t, _, hidden) = time(5, || horizon_hidden(eye, &tree, &data, 0.0));
        metric(format!("cull {name}: eye space"), space_t);
        metric(format!("cull {name}: cave walk"), walk_t);
        metric(format!("cull {name}: horizon"), horizon_t);
        let total: usize = tris.values().sum();
        let mut by_level = [(0usize, 0usize); 8];
        for (k, t) in &tris {
            by_level[k.level as usize].0 += 1;
            by_level[k.level as usize].1 += t;
        }
        let below: usize = tris.iter().filter(|(k, _)| k.index.y < 0).map(|(_, t)| t).sum();
        println!("  by level (nodes, k tris): {:?}; in the row below y 2: {} k", by_level.iter().map(|(n, t)| (*n, t / 1000)).collect::<Vec<_>>(), below / 1000);
        // Per triangle, as the demo hides them (it groups small spaces' triangles
        // with the rest of the node's, which this counts finer).
        let cave = |k: &NodeKey, s: u16| reached.as_ref().is_some_and(|r| !r.sees(*k, s));
        let caves: usize = parts.iter().filter(|(k, s, _)| cave(k, *s)).map(|p| p.2).sum();
        let behind: usize = tris.iter().filter(|(k, _)| hidden.contains(*k)).map(|(_, t)| t).sum();
        let either: usize = parts.iter().filter(|(k, s, _)| hidden.contains(k) || cave(k, *s)).map(|p| p.2).sum();
        println!(
            "{name:<14} eye {eye:.0}: {} k tris; eye space {space_t:.2?} (generate + fill), cave walk {walk_t:.2?} hides {} k, horizon {horizon_t:.2?} hides {} k ({} nodes); both {} k ({:.0}%)",
            total / 1000, caves / 1000, behind / 1000, hidden.len(), either / 1000, 100.0 * either as f64 / total.max(1) as f64
        );
        occlusion(eye, &tree, &data, &built, &reached, &hidden);
        if std::env::var("DRAWN").is_ok() {
            let mut drawn: Vec<_> = parts.iter().filter(|(k, s, _)| !hidden.contains(k) && !cave(k, *s)).collect();
            drawn.sort_by_key(|p| std::cmp::Reverse(p.2));
            let by_row = |y: i32| drawn.iter().filter(|p| p.0.index.y == y).map(|p| p.2).sum::<usize>() / 1000;
            println!("  drawn by row y -1/0/1: {} {} {} k", by_row(-1), by_row(0), by_row(1));
            for (k, s, t) in drawn.iter().take(8) {
                println!("  {k:?} space {s}: {} k, dist {:.0}", t / 1000, k.distance(eye));
            }
        }
    }

}

/// Zones a node side the bench compares: 30, 20, 15, 12 and 10 cells.
const GRAINS: [usize; 5] = [2, 3, 4, 5, 6];

/// The rock cube against the zone walk and face shadows
/// (`docs/octant-walk.md`) at each grain, as the game hides ground: a node's
/// one ground mesh whole. Still (the slack ball) and moving at 120 u/s
/// along x (the box a pass allows for). On top of the cave walk and
/// horizon, which run either way.
#[allow(clippy::type_complexity)]
fn occlusion(eye: Vec3, tree: &Tree, data: &bevy::platform::collections::HashMap<NodeKey, CullData>, built: &[(NodeKey, CullData, Vec<(u16, usize)>, usize, Option<Blocks>, Vec<(ZoneFaces, ZoneSet)>)], reached: &Option<atlas_visibility::occlusion::Reached>, behind: &HashSet<NodeKey>) {
    let ground: usize = built.iter().map(|n| n.3).sum();
    // Hidden by the cave walk: none of its spaces with triangles reached.
    let by_walk: HashSet<NodeKey> = built.iter().filter(|n| n.3 > 0 && reached.as_ref().is_some_and(|r| n.2.iter().all(|&(s, _)| !r.sees(n.0, s)))).map(|n| n.0).collect();
    let base: HashSet<NodeKey> = by_walk.union(behind).copied().collect();
    let tris = |set: &HashSet<NodeKey>| built.iter().filter(|n| set.contains(&n.0)).map(|n| n.3).sum::<usize>();
    let with = |set: &HashSet<NodeKey>| tris(&set.union(&base).copied().collect());
    let rocks = RockMap::new(data.iter().map(|(k, d)| (*k, d.rock.clone())));
    println!("  ground {} k tris; cave walk + horizon hide {} k", ground / 1000, tris(&base) / 1000);
    // Census: zone faces full, buried level-0 nodes (no triangles) and
    // level-0 nodes with ground, per grain.
    let census: Vec<String> = GRAINS
        .iter()
        .enumerate()
        .map(|(g, b)| {
            let share = |surface: bool| {
                let (f, t) = built.iter().filter(|n| n.0.level == 0 && (n.3 > 0) == surface).map(|n| n.5[g].0.full_count()).fold((0, 0), |a, c| (a.0 + c.0, a.1 + c.1));
                if t == 0 { String::from("-") } else { format!("{:.0}%", 100.0 * f as f32 / t as f32) }
            };
            format!("{b}: {}/{}", share(false), share(true))
        })
        .collect();
    println!("  level-0 zone faces full, buried/with ground, by zones a side: {}", census.join("  "));
    for (label, moves) in [("still", (Vec3::splat(-0.25), Vec3::splat(0.25))), ("120 u/s", (Vec3::new(-0.25, -2.0, -2.0), Vec3::new(14.0, 2.0, 2.0)))] {
        let (cube_t, _, by_cube) = time(3, || {
            let mut cube = DepthCube::new(eye, moves, &rocks);
            built.iter().filter(|n| !base.contains(&n.0) && n.4.as_ref().is_some_and(|b| cube.hides_part(n.0, b))).map(|n| n.0).collect::<HashSet<NodeKey>>()
        });
        metric(format!("occlusion {eye:.0} {label}: cube"), cube_t);
        println!("  {label:<8} cube {cube_t:>8.2?} hides {:>5} k (with walk+horizon {:>5} k)", tris(&by_cube) / 1000, with(&by_cube) / 1000);
        for (g, &b) in GRAINS.iter().enumerate() {
            let zones: bevy::platform::collections::HashMap<NodeKey, (ZoneFaces, ZoneSet)> = built.iter().map(|n| (n.0, n.5[g])).collect();
            let faces = |k: NodeKey| zones.get(&k).map(|z| z.0);
            let (walk_t, _, reach) = time(3, || zone_walk((eye + moves.0, eye + moves.1), tree, b, faces));
            let Some(reach) = reach else {
                println!("  {label}: the eye's box is outside the tree");
                break;
            };
            let (shadow_t, _, shadows) = time(3, || face_shadows(eye, moves, &reach, faces));
            let hidden_if = |shadowed: bool| -> HashSet<NodeKey> {
                built.iter().filter(|n| { let m = zones[&n.0].1; !m.is_empty() && m.iter().all(|z| !reach.has(n.0, z) || (shadowed && shadows.hides_zone(n.0, z))) }).map(|n| n.0).collect()
            };
            let (by_zwalk, by_zones) = (hidden_if(false), hidden_if(true));
            let all: usize = built.iter().map(|n| n.5[g].0.b as usize).map(|b| b * b * b).sum();
            metric(format!("occlusion {eye:.0} {label}: zone walk {b}"), walk_t);
            metric(format!("occlusion {eye:.0} {label}: face shadows {b}"), shadow_t);
            println!(
                "    {b} a side: walk {walk_t:>8.2?} reaches {:>5.1}% of zones, hides {:>5} k; + shadows {shadow_t:>8.2?} ({} faces, map {:.0}%) {:>5} k (with walk+horizon {:>5} k)",
                100.0 * reach.len() as f32 / all as f32,
                tris(&by_zwalk) / 1000,
                shadows.walls,
                100.0 * shadows.map.covered() as f32 / (6 * atlas_visibility::shadows::RES.pow(2)) as f32,
                tris(&by_zones) / 1000,
                with(&by_zones) / 1000,
            );
        }
    }
}

/// Tree and grass placement and meshing per node, by level.
fn foliage(gen: &WorldGen) {
    use atlas_world::foliage::{grass, place, Felled};
    use atlas::render::foliage::trees::foliage_mesh;
    println!("-- foliage --");
    for level in [0u8, 2, 4] {
        let keys: Vec<NodeKey> = (-2..2).flat_map(|z| (-2..2).map(move |x| NodeKey { level, index: IVec3::new(x, 0, z) })).collect();
        let buffers: Vec<(NodeKey, VoxelBuffer)> = keys.iter().filter_map(|&k| node_buffer(k, gen, &Overlay::default(), &BoundsCache::default()).map(|b| (k, b))).collect();
        let felled = Felled::default();
        let start = Instant::now();
        let trees: Vec<_> = buffers.iter().map(|(k, b)| place(gen, *k, b, &felled)).collect();
        let t_place = start.elapsed() / buffers.len().max(1) as u32;
        let start = Instant::now();
        let tufts: Vec<_> = buffers.iter().map(|(k, b)| if level == 0 { grass(gen, *k, b) } else { Vec::new() }).collect();
        let t_grass = start.elapsed() / buffers.len().max(1) as u32;
        let start = Instant::now();
        let mut tris = 0;
        for (i, (k, _)) in buffers.iter().enumerate() {
            tris += foliage_mesh(*k, &trees[i], &tufts[i]).map_or(0, |m| m.2);
        }
        let t_mesh = start.elapsed() / buffers.len().max(1) as u32;
        metric(format!("foliage level {level}: place"), t_place);
        metric(format!("foliage level {level}: grass"), t_grass);
        metric(format!("foliage level {level}: mesh"), t_mesh);
        let n_trees: usize = trees.iter().map(Vec::len).sum();
        let n_tufts: usize = tufts.iter().map(Vec::len).sum();
        println!(
            "level {level}: {} nodes, {:.0} trees and {:.0} tufts a node; place {t_place:.2?}, grass {t_grass:.2?}, mesh {t_mesh:.2?} a node; {} k triangles a node",
            buffers.len(),
            n_trees as f32 / buffers.len().max(1) as f32,
            n_tufts as f32 / buffers.len().max(1) as f32,
            tris / buffers.len().max(1) / 1000
        );
    }
}
