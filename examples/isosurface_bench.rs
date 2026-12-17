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
use atlas_visibility::{occlusion::{cave_walk, dense_spaces, CullData, DenseSpaces, Tree}, pieces::{mesh_options, surface_pieces, ALL_PIECES}, octants::{link_walk, Components, OctantLinks, Rule}, regions::{Regions, SampleSpaces}, zones::{zone_walk, zones_of_cells, ZoneFaces, ZoneSet}};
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
    if std::env::args().any(|a| a == "culling" || a == "packed") {
        culling(&WorldGen::default(), Window::at_origin(WORLD_CHUNKS));
        write_json();
        return;
    }
    // `-- sight`: the sight walk against the cave walk.
    if std::env::args().any(|a| a == "sight") {
        sight(&WorldGen::default(), Window::at_origin(WORLD_CHUNKS));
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
    sight(&generator, window);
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
/// from eyes on the ground and high up.
fn culling(generator: &WorldGen, window: Window) {
    println!("-- culling --");
    // Culling (`docs/culling.md`): the whole view's data, then the cave walk
    // from eyes on the ground, on a hill and high up.
    for (name, xz, above) in [("valley floor", Vec2::new(-400.0, 500.0), 2.0), ("on the ground", Vec2::new(150.0, 120.0), 2.0), ("high up", Vec2::new(150.0, 120.0), 300.0), ("far, caves", Vec2::new(1500.0, 1200.0), 2.0), ("spike flight", Vec2::new(-795.0, -194.0), 40.0)] {
        let ground = generator.shape(xz.x, xz.y).height;
        let eye = Vec3::new(xz.x, ground + above, xz.y);
        let s = select(eye, window, &HashSet::default());
        let cache = BoundsCache::default();
        let mut keys: Vec<NodeKey> = s.leaves.clone();
        keys.sort_by_key(|k| (k.index.y < 0, k.index.y));
        // Per node, its cull data, its triangles per open space, its ground
        // mesh's triangles and blocks (skirts left out), its full octant
        // faces and octants with triangles, and its links by rule.
        let built: Vec<Node> = std::thread::scope(|scope| {
            let jobs: Vec<_> = keys
                .iter()
                .map(|&k| {
                    let (generator, cache) = (generator, &cache);
                    scope.spawn(move || {
                        let buried = buried(generator, k);
                        match node_buffer(k, generator, &Overlay::default(), cache) {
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
                                let masks = atlas_mesh::Masks::of_buffer(&b);
                                let faces = (ZoneFaces::of_masks(&masks, 2), zones_of_cells(&masks, 2, |_, _| u64::MAX));
                                let mut link_us = [0.0; 3];
                                let links = RULES.map(|r| {
                                    let t = Instant::now();
                                    let l = OctantLinks::of_masks(&masks, r);
                                    link_us[r as usize] = t.elapsed().as_secs_f64() * 1e6;
                                    l
                                });
                                // Today's spaces against the 6-connected
                                // components of empty samples touching a face.
                                let comps = Components::of_box(&masks, UVec3::splat(atlas_voxel::APRON as u32), 60);
                                let mut per_space = vec![0usize; regions.spaces.len()];
                                let mut sample_spaces = 0;
                                let mut first = vec![None; comps.len()];
                                for z in 0..=60u32 {
                                    for y in 0..=60u32 {
                                        for x in 0..=60u32 {
                                            let p = UVec3::new(x, y, z);
                                            if let Some(c) = comps.at(p) {
                                                first[c as usize].get_or_insert(p);
                                            }
                                        }
                                    }
                                }
                                for (c, at) in first.iter().enumerate() {
                                    if comps.faces[c] == 0 {
                                        continue;
                                    }
                                    sample_spaces += 1;
                                    // Its cell region: a cell with this sample as a corner.
                                    let p = at.expect("a sample");
                                    if let Some(s) = regions.space_index_at(p.min(UVec3::splat(59))).filter(|&s| s != atlas_visibility::occlusion::NO_SPACE) {
                                        per_space[s as usize] += 1;
                                    }
                                }
                                let split = per_space.iter().filter(|&&n| n > 1).count();
                                let t = Instant::now();
                                let cells_regions = Regions::of_masks(&masks);
                                let cells_us = t.elapsed().as_secs_f64() * 1e6;
                                drop(cells_regions);
                                let t = Instant::now();
                                let by_samples = SampleSpaces::of_masks(&masks);
                                let samples_us = t.elapsed().as_secs_f64() * 1e6;
                                let through = comps.faces.iter().filter(|f| f.count_ones() >= 2).count();
                                let meshed = (regions.meshed(&masks, ALL_PIECES), by_samples.meshed(&masks, ALL_PIECES));
                                Node { key: k, cull, per: per.into_iter().collect(), ground: ground.triangle_count(), faces, links, link_us, spaces: (regions.spaces.len(), sample_spaces, split), through, regions_us: (cells_us, samples_us), sample_spaces: Some(by_samples.spaces.clone()), cell_spaces: Some(regions.spaces.clone()), meshed, buried }
                            }
                            None => {
                                let solid = cache.known_uniform(k).unwrap_or(false);
                                Node { key: k, cull: CullData::uniform(solid), per: Vec::new(), ground: 0, faces: (ZoneFaces::uniform(2, solid), ZoneSet::default()), links: [OctantLinks::uniform(solid); 3], link_us: [0.0; 3], spaces: (0, 0, 0), through: 0, regions_us: (0.0, 0.0), sample_spaces: None, cell_spaces: None, meshed: (Box::new([]), Box::new([])), buried }
                            }
                        }
                    })
                })
                .collect();
            jobs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let data: bevy::platform::collections::HashMap<NodeKey, CullData> = built.iter().map(|n| (n.key, n.cull.clone())).collect();
        let tris: bevy::platform::collections::HashMap<NodeKey, usize> = built.iter().map(|n| (n.key, n.per.iter().map(|p| p.1).sum())).collect();
        let parts: Vec<(NodeKey, u16, usize)> = built.iter().flat_map(|n| n.per.iter().map(|&(s, t)| (n.key, s, t))).collect();
        let tris_total: usize = built.iter().flat_map(|n| n.per.iter().map(|p| p.1)).sum();
        let (v, pv, bytes) = (VERTS.swap(0, std::sync::atomic::Ordering::Relaxed), PACKED.swap(0, std::sync::atomic::Ordering::Relaxed), BYTES.swap(0, std::sync::atomic::Ordering::Relaxed));
        println!("  meshes: {} k vertices ({} MB at 40 B, 32-bit indices {} MB) -> packed {} k vertices, {} MB with indices", v / 1000, (v * 40) >> 20, (tris_total * 12) >> 20, pv / 1000, bytes >> 20);
        let spaces: usize = data.values().map(|d| d.occlusion.spaces.len()).sum();
        let most = data.values().map(|d| d.occlusion.spaces.len()).max().unwrap_or(0);
        let kept: usize = data.values().map(|d| d.occlusion.spaces.bytes()).sum();
        println!("  {spaces} open spaces by samples ({} KB kept sparsely), at most {most} in a node", kept >> 10);
        // Today's spaces by cells and the spaces by samples the nodes keep,
        // dense, for the reference walk.
        let cells_dense: DenseSpaces = built.iter().map(|n| (n.key, n.cell_spaces.clone().unwrap_or_else(|| n.cull.occlusion.spaces.dense()))).collect();
        let samples_dense = dense_spaces(&data);
        let leaves: HashSet<NodeKey> = s.leaves.iter().copied().collect();
        let tree = Tree { split: &s.split, leaves: &leaves };
        // The walk starts in the eye's open space (from its node's buffer).
        let home = tree.leaf_at(eye.floor().as_ivec3());
        let (space_t, _, space) = time(5, || {
            home.and_then(|k| node_buffer(k, generator, &Overlay::default(), &cache).and_then(|b| Regions::of_buffer(&b).space_at((eye.floor().as_ivec3() - k.min()).as_uvec3())))
        });
        let (walk_t, _, reached) = time(5, || cave_walk(eye, &tree, &cells_dense, space));
        metric(format!("cull {name}: eye space"), space_t);
        metric(format!("cull {name}: cave walk"), walk_t);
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
        println!(
            "{name:<14} eye {eye:.0}: {} k tris; eye space {space_t:.2?} (generate + fill), cave walk {walk_t:.2?} hides {} k ({:.0}%)",
            total / 1000, caves / 1000, 100.0 * caves as f64 / total.max(1) as f64
        );
        // What a chunk holds for the culling, bytes, averaged over nodes with
        // a buffer (uniform nodes share one static set).
        {
            use std::mem::size_of;
            use atlas_visibility::occlusion::Space;
            let with: Vec<&Node> = built.iter().filter(|n| n.sample_spaces.is_some()).collect();
            let n = with.len().max(1) as f64;
            let sum = |f: &dyn Fn(&Node) -> usize| with.iter().map(|x| f(x)).sum::<usize>() as f64 / n / 1024.0;
            let cells = sum(&|x| x.cell_spaces.as_ref().map_or(0, |s| s.len() * size_of::<Space>()));
            let samples = sum(&|x| x.sample_spaces.as_ref().map_or(0, |s| s.len() * size_of::<Space>()));
            let rest = size_of::<CullData>() as f64 / 1024.0;
            let spaces_n = sum(&|x| x.cell_spaces.as_ref().map_or(0, |s| s.len()) * 1024);
            let kept = sum(&|x| x.cull.occlusion.spaces.bytes());
            let samples_n = sum(&|x| x.sample_spaces.as_ref().map_or(0, |s| s.len()) * 1024);
            println!(
                "  per node with a buffer ({} of {}): spaces by cells {cells:.1} KB ({spaces_n:.1} a node), by samples {samples:.1} KB ({samples_n:.1}), kept sparsely {kept:.1} KB, CullData itself {rest:.2} KB; Space {} B",
                with.len(), built.len(), size_of::<Space>()
            );
        }
        // Labelling by cells and by samples, one thread, nodes with ground.
        let sample_nodes: Vec<atlas_mesh::Masks> = built.iter().filter(|n| n.ground > 0).take(60).filter_map(|n| node_buffer(n.key, generator, &Overlay::default(), &cache)).map(|b| atlas_mesh::Masks::of_buffer(&b)).collect();
        let (by_cells_t, _, _) = time(5, || sample_nodes.iter().map(|m| Regions::of_masks(m).spaces.len()).sum::<usize>());
        let (by_samples_t, _, _) = time(5, || sample_nodes.iter().map(|m| SampleSpaces::of_masks(m).spaces.len()).sum::<usize>());
        let (links_t, _, _) = time(5, || sample_nodes.iter().map(|m| OctantLinks::of_masks(m, Rule::Tight).count().0).sum::<usize>());
        let per = |t: Duration| t / sample_nodes.len().max(1) as u32;
        println!("  one thread, per node with ground: regions by cells {:.2?}, by samples {:.2?}, tight links {:.2?}", per(by_cells_t), per(by_samples_t), per(links_t));
        // The cave walk over spaces of samples instead of cells, against
        // today's, both counting a node's ground hidden when none of the
        // spaces its mesh lies in is reached.
        let sample_start = home.and_then(|k| node_buffer(k, generator, &Overlay::default(), &cache).and_then(|b| SampleSpaces::of_masks(&atlas_mesh::Masks::of_buffer(&b)).space_at((eye.floor().as_ivec3() - k.min()).as_uvec3())));
        let (sample_t, _, by_samples) = time(5, || cave_walk(eye, &tree, &samples_dense, sample_start));
        metric(format!("cull {name}: cave walk by samples"), sample_t);
        let hidden_by = |r: &Option<atlas_visibility::occlusion::Reached>, samples: bool| -> HashSet<NodeKey> {
            built.iter().filter(|n| n.ground > 0 && r.as_ref().is_some_and(|r| !r.sees_any(n.key, if samples { &n.meshed.1 } else { &n.meshed.0 }))).map(|n| n.key).collect()
        };
        let ground_of = |set: &HashSet<NodeKey>| built.iter().filter(|n| set.contains(&n.key)).map(|n| n.ground).sum::<usize>() / 1000;
        let (cells_hide, samples_hide) = (hidden_by(&reached, false), hidden_by(&by_samples, true));
        println!(
            "  cave walk, ground hidden whole: by cells {} k ({} nodes), by samples {sample_t:.2?} {} k ({} nodes)",
            ground_of(&cells_hide), cells_hide.len(), ground_of(&samples_hide), samples_hide.len()
        );
        packed_spaces(eye, &tree, &data, &samples_dense, sample_start, &built, window);
        // `-- packed`: the walk's data alone, not the octants.
        if !std::env::args().any(|a| a == "packed") {
            occlusion(eye, &tree, &built, &reached);
        }
        if std::env::var("DRAWN").is_ok() {
            let mut drawn: Vec<_> = parts.iter().filter(|(k, s, _)| !cave(k, *s)).collect();
            drawn.sort_by_key(|p| std::cmp::Reverse(p.2));
            let by_row = |y: i32| drawn.iter().filter(|p| p.0.index.y == y).map(|p| p.2).sum::<usize>() / 1000;
            println!("  drawn by row y -1/0/1: {} {} {} k", by_row(-1), by_row(0), by_row(1));
            for (k, s, t) in drawn.iter().take(8) {
                println!("  {k:?} space {s}: {} k, dist {:.0}", t / 1000, k.distance(eye));
            }
        }
    }

}

/// Packed spaces (`docs/occluder/packed-spaces.md`), on spaces by samples:
/// spaces per node by level; what rounding faces up to tiles loses in
/// today's walk (masks expanded back); the flat walk on 16 and 32 bytes a
/// space against it (it must reach exactly the same), and with every
/// arrival walked; the sky walk. Ground hidden whole.
#[allow(clippy::too_many_arguments)]
fn packed_spaces(eye: Vec3, tree: &Tree, data: &bevy::platform::collections::HashMap<NodeKey, CullData>, dense: &DenseSpaces, start: Option<atlas_visibility::occlusion::Space>, built: &[Node], window: Window) {
    use atlas_visibility::{occlusion::sky_spaces, packed::{coarsened, FlatSpaces, PackedSpace, PackedSpace16, PackedSpace32}};
    // Spaces per node with a buffer, by level: by cells and by samples.
    let mut by_level = [(0usize, 0usize, 0usize); 8];
    for n in built.iter().filter(|n| n.sample_spaces.is_some()) {
        let l = &mut by_level[n.key.level as usize];
        *l = (l.0 + 1, l.1 + n.cell_spaces.as_ref().map_or(0, |s| s.len()), l.2 + n.sample_spaces.as_ref().map_or(0, |s| s.len()));
    }
    let per = by_level.iter().enumerate().filter(|(_, l)| l.0 > 0).map(|(i, l)| format!("L{i} {:.1}/{:.1}", l.1 as f64 / l.0 as f64, l.2 as f64 / l.0 as f64)).collect::<Vec<_>>().join(", ");
    let all: usize = data.values().map(|d| d.occlusion.spaces.len()).sum();
    println!("  packed: spaces a node with a buffer, by cells / samples: {per}; by samples {all} in all over {} leaves", data.len());
    let ground = |hide: &dyn Fn(&Node) -> bool| built.iter().filter(|n| n.ground > 0 && hide(n)).map(|n| n.ground).sum::<usize>() / 1000;
    let exact_t = time(5, || cave_walk(eye, tree, dense, start)).1;
    let sky_exact_t = time(3, || sky_spaces(tree, data, dense)).1;
    println!("    today's sky walk on exact masks {sky_exact_t:.2?}");
    // Tiles: today's walk on masks rounded up to them.
    let mut coarse = Vec::new();
    for t in [60usize, 6, 4, 2, 1] {
        let d: bevy::platform::collections::HashMap<NodeKey, CullData> = if t == 60 {
            data.clone()
        } else {
            data.iter().map(|(k, d)| {
                let mut d = d.clone();
                let spaces: Vec<atlas_visibility::occlusion::Space> = dense[k].iter().map(|s| coarsened(s, t)).collect();
                d.occlusion.spaces = std::sync::Arc::new(atlas_visibility::graph::Spaces::pack(&spaces));
                (*k, d)
            }).collect()
        };
        let s = start.map(|s| if t == 60 { s } else { coarsened(&s, t) });
        let d_dense = dense_spaces(&d);
        let (_, best, r) = time(3, || cave_walk(eye, tree, &d_dense, s));
        let hidden = ground(&|n: &Node| r.as_ref().is_some_and(|r| !r.sees_any(n.key, &n.meshed.1)));
        println!("    tiles {t:>2}×{t:<2} walk {best:>8.2?}: ground hidden {hidden:>5} k");
        coarse.push((t, d, r));
    }
    // The flat walk: build, walk, every arrival, sky; against today's walk
    // on the same tiles.
    fn flat<P: PackedSpace>(eye: Vec3, tree: &Tree, data: &bevy::platform::collections::HashMap<NodeKey, CullData>, start: Option<atlas_visibility::occlusion::Space>, want: &Option<atlas_visibility::occlusion::Reached>, coarse: &bevy::platform::collections::HashMap<NodeKey, CullData>, exact_t: Duration, ground: &dyn Fn(&dyn Fn(&Node) -> bool) -> usize) {
        let (_, build_t, f) = time(3, || FlatSpaces::<P>::new(tree, data));
        let (_, walk_t, r) = time(10, || f.cave_walk(eye, start, false));
        let (_, every_t, every) = time(10, || f.cave_walk(eye, start, true));
        let (_, sky_t, sky) = time(5, || f.sky_walk());
        let coarse_dense = dense_spaces(coarse);
        let (_, sky_old_t, sky_old) = time(3, || sky_spaces(tree, coarse, &coarse_dense));
        let same = match (&r, want) {
            (Some(r), Some(w)) => { let r = f.to_reached(r); r.nodes == w.nodes && r.spaces == w.spaces }
            (None, None) => true,
            _ => false,
        };
        assert!(same, "the flat walk ({} B) differs from the walk on the same tiles", std::mem::size_of::<P>());
        assert_eq!(f.to_reached(&sky).spaces, sky_old, "the flat sky walk differs");
        let hide = |r: &Option<atlas_visibility::packed::FlatReach>| ground(&|n: &Node| r.as_ref().is_some_and(|r| !f.sees_any(r, n.key, &n.meshed.1)));
        println!(
            "    flat {:>2} B: {} spaces, {} KB; build {build_t:.2?}; walk {walk_t:.2?} (today's on exact masks {exact_t:.2?}), hides {} k, the same as on its tiles; every arrival {every_t:.2?} hides {} k; sky walk {sky_t:.2?} (today's {sky_old_t:.2?})",
            std::mem::size_of::<P>(), f.space_count(), f.bytes() / 1024, hide(&r), hide(&every)
        );
    }
    for (t, d, r) in &coarse {
        match t {
            4 => flat::<PackedSpace16>(eye, tree, data, start, r, d, exact_t, &ground),
            6 => flat::<PackedSpace32>(eye, tree, data, start, r, d, exact_t, &ground),
            _ => {}
        }
    }
    // The graph: exact links worked out once, the walk on them; it must
    // reach exactly what today's walk reaches on the exact masks.
    use atlas_visibility::graph::SpaceGraph;
    let (_, build_t, g) = time(3, || SpaceGraph::new(tree, data));
    let (_, walk_t, r) = time(20, || g.cave_walk(eye, start));
    let (_, sky_t, sky) = time(10, || g.sky_walk());
    let want = cave_walk(eye, tree, dense, start);
    let same = match (&r, &want) {
        (Some(r), Some(w)) => { let r = g.to_reached(r); r.nodes == w.nodes && r.spaces == w.spaces }
        (None, None) => true,
        _ => false,
    };
    assert!(same, "the graph walk differs from today's");
    assert_eq!(g.to_reached(&sky).spaces, sky_spaces(tree, data, dense), "the graph's sky walk differs from today's");
    let hidden = ground(&|n: &Node| r.as_ref().is_some_and(|r| !g.sees_any(r, n.key, &n.meshed.1)));
    let (hot, cold) = g.bytes();
    // Updates: leaves rebuilt (a new `Arc`, the same spaces), there and
    // back, each checked against today's walk.
    let check = |g: &SpaceGraph, tree: &Tree, data: &bevy::platform::collections::HashMap<NodeKey, CullData>| {
        let (want, got) = (cave_walk(eye, tree, &dense_spaces(data), start), g.cave_walk(eye, start));
        let same = match (&got, &want) {
            (Some(r), Some(w)) => { let r = g.to_reached(r); r.nodes == w.nodes && r.spaces == w.spaces }
            (None, None) => true,
            _ => false,
        };
        assert!(same, "the graph walk differs from today's after an update");
    };
    let with_buffers: Vec<NodeKey> = built.iter().filter(|n| n.sample_spaces.is_some()).map(|n| n.key).collect();
    let mut updates = Vec::new();
    for count in [1usize, 8, 64] {
        let mut rebuilt = data.clone();
        for k in with_buffers.iter().step_by((with_buffers.len() / count).max(1)).take(count) {
            let d = rebuilt.get_mut(k).expect("built");
            d.occlusion.spaces = std::sync::Arc::new((*d.occlusion.spaces).clone());
        }
        let mut g = SpaceGraph::new(tree, data);
        let (mut total, mut relinked) = (Duration::ZERO, 0);
        for i in 0..10 {
            let to = if i % 2 == 0 { &rebuilt } else { data };
            let t = Instant::now();
            relinked = g.update(tree, to).relinked;
            total += t.elapsed();
        }
        check(&g, tree, data);
        updates.push(format!("{count} rebuilt {:.2?} ({relinked} relinked)", total / 10));
    }
    // A change of LOD: the tree selected 60 units on; its new leaves have
    // no data yet (being built).
    let moved = select(eye + Vec3::new(60.0, 0.0, 0.0), window, &tree.leaves.clone());
    let moved_leaves: HashSet<NodeKey> = moved.leaves.iter().copied().collect();
    let moved_tree = Tree { split: &moved.split, leaves: &moved_leaves };
    let moved_data: bevy::platform::collections::HashMap<NodeKey, CullData> = data.iter().filter(|(k, _)| moved_leaves.contains(*k)).map(|(k, d)| (*k, d.clone())).collect();
    let mut g2 = SpaceGraph::new(tree, data);
    let t = Instant::now();
    let st = g2.update(&moved_tree, &moved_data);
    let moved_t = t.elapsed();
    if moved_tree.leaf_at(eye.floor().as_ivec3()).is_some() {
        check(&g2, &moved_tree, &moved_data);
    }
    updates.push(format!("LOD moved 60 u {moved_t:.2?} ({} new, {} gone, {} relinked)", st.packed, st.removed, st.relinked));
    println!("    graph updates: {}", updates.join("; "));
    metric("graph walk", walk_t);
    println!(
        "    graph: {} spaces, {} links; walk reads {} KB, building {} KB; build {build_t:.2?} (linking on threads); walk {walk_t:.2?} (today's {exact_t:.2?}), hides {hidden} k, the same leaves and spaces as today's; sky walk {sky_t:.2?} (today's {sky_exact_t:.2?}), the same",
        g.space_count(), g.link_count(), hot / 1024, cold / 1024
    );
}

/// Edits digging the spheres given, as `ATLAS_DIG` does (one window
/// round them all, which must hold them).
fn dug(generator: &WorldGen, spheres: &[(Vec3, f32)]) -> EditStore {
    use atlas_world::terrain::brush;
    let mut edits = EditStore::default();
    if spheres.is_empty() {
        return edits;
    }
    let (lo, hi) = spheres.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(a, b), (c, r)| (a.min(*c - *r), b.max(*c + *r)));
    let size = (WORLD_CHUNKS * atlas_world::terrain::STRIDE as u32).as_vec3();
    assert!((hi - lo).cmplt(size - 8.0).all(), "the digs don't fit one window");
    let origin = (((lo + hi) * 0.5 - size * 0.5) / atlas_world::terrain::STRIDE as f32).floor().as_ivec3();
    let mut terrain = Terrain::new_at(WORLD_CHUNKS, origin);
    generator.generate(&mut terrain);
    for &(c, r) in spheres {
        let local = c - terrain.origin().as_vec3();
        let (a, b) = brush(&mut terrain, local, r, true, Material::Stone, atlas_voxel::S_MAX as f32);
        edits.record(&terrain, a, b);
    }
    edits
}

/// What the sight bench keeps of a node: as a build makes it (surface
/// pieces and the padding meshed, skirts in its bounds).
struct SightNode {
    key: NodeKey,
    cull: CullData,
    /// The spaces its mesh lies in, and its ground triangles (no skirts).
    meshed: Box<[u16]>,
    ground: usize,
    /// Its buffer and ground triangles' middles (world), for the check.
    buffer: Option<VoxelBuffer>,
    middles: Vec<Vec3>,
}

/// The highest density along the line from `e` to `t`, stopping `skip`
/// short of `t`, read from each leaf's own buffer (trilinear, every fifth
/// of its step): over `ISO` the line passes through ground. Leaves without
/// a buffer are uniform (their culling data says which).
fn densest_on_line(e: Vec3, t: Vec3, skip: f32, tree: &Tree, nodes: &bevy::platform::collections::HashMap<NodeKey, &SightNode>) -> f32 {
    let (d, len) = ((t - e).normalize(), e.distance(t) - skip);
    let (mut at, mut most) = (0.0f32, 0.0f32);
    let mut leaf: Option<NodeKey> = None;
    while at < len {
        let p = e + d * at;
        let c = p.floor().as_ivec3();
        if !leaf.is_some_and(|k| c.cmpge(k.min()).all() && c.cmplt(k.max()).all()) {
            leaf = tree.leaf_at(c);
        }
        let Some(k) = leaf else { break };
        let Some(n) = nodes.get(&k) else { break };
        let density = match &n.buffer {
            None => if n.cull.occlusion.spaces.is_empty() { 255.0 } else { 0.0 },
            Some(b) => {
                let l = (p - k.sample_origin().as_vec3()) / k.step() as f32;
                let (i, f) = (l.floor().as_uvec3(), l.fract());
                let mut v = 0.0;
                for corner in 0..8u32 {
                    let o = UVec3::new(corner & 1, corner >> 1 & 1, corner >> 2);
                    let w = Vec3::select(o.cmpeq(UVec3::ONE), f, Vec3::ONE - f);
                    let q = (i + o).min(UVec3::splat(b.size() as u32 - 1));
                    v += w.x * w.y * w.z * b.get(q.x as usize, q.y as usize, q.z as usize).density() as f32;
                }
                v
            }
        };
        most = most.max(density);
        at += 0.2 * k.step() as f32;
    }
    most
}

/// The sight walk (`docs/occluder/sight-walk.md`) against the graph walk,
/// per view: ground hidden (a node's whole mesh, as the
/// game hides it), unbuilt cave pieces counted seen, times, and how the
/// links' portals lie. Views: the culling bench's five, and a sealed cave
/// and a cave with a shaft to the sky dug under "on the ground".
fn sight(generator: &WorldGen, window: Window) {
    use atlas_visibility::{graph::SpaceGraph, occlusion::EYE_SLACK, pieces::{pieces_meeting, unseen}, sight::{unseen_in_sight, EyeBox}};
    println!("-- sight walk --");
    let h = generator.shape(150.0, 120.0).height;
    let cave = Vec3::new(150.0, (h - 40.0).floor() + 0.5, 120.0);
    let mut shaft = vec![(cave, 7.0)];
    let mut y = cave.y;
    while y < h + 4.0 {
        y += 2.0;
        shaft.push((Vec3::new(cave.x, y, cave.z), 3.0));
    }
    let surface_view = |x: f32, z: f32, above: f32| (Vec3::new(x, generator.shape(x, z).height + above, z), Vec::new());
    // Per view: its eye, and the spheres dug first.
    type View = (Vec3, Vec<(Vec3, f32)>);
    let views: Vec<(&str, View)> = vec![
        ("valley floor", surface_view(-400.0, 500.0, 2.0)),
        ("on the ground", surface_view(150.0, 120.0, 2.0)),
        ("high up", surface_view(150.0, 120.0, 300.0)),
        ("far, caves", surface_view(1500.0, 1200.0, 2.0)),
        ("spike flight", surface_view(-795.0, -194.0, 40.0)),
        ("sealed cave", (cave, vec![(cave, 7.0)])),
        ("cave, shaft", (cave, shaft)),
    ];
    for (name, (eye, digs)) in views {
        let edits = dug(generator, &digs);
        let s = select(eye, window, &HashSet::default());
        let cache = BoundsCache::default();
        let mut keys: Vec<NodeKey> = s.leaves.clone();
        keys.sort_by_key(|k| (k.index.y < 0, k.index.y));
        // The padding (the eye's level-0 chunk and the 26 round it, and a
        // chunk round each edit), as the stream meshes it.
        let reach = IVec3::splat(atlas_world::terrain::STRIDE as i32);
        let around = NodeKey::holding(eye.floor().as_ivec3(), 0);
        let padding = |k: NodeKey| {
            let mut set = pieces_meeting(k, (around.min() - reach).as_vec3(), (around.max() + reach).as_vec3());
            for (a, b) in edits.edited_boxes(k.min() - reach, k.max() + reach) {
                set |= pieces_meeting(k, (a - reach).as_vec3(), (b + reach).as_vec3());
            }
            set
        };
        let built: Vec<SightNode> = std::thread::scope(|scope| {
            let jobs: Vec<_> = keys
                .iter()
                .map(|&k| {
                    let (generator, cache, edits, padding) = (generator, &cache, &edits, &padding);
                    scope.spawn(move || {
                        let o = k.sample_origin();
                        let overlay = edits.overlay(o, o + CHUNK as i32 * k.step());
                        match node_buffer(k, generator, &overlay, cache) {
                            Some(b) => {
                                let masks = atlas_mesh::Masks::of_buffer(&b);
                                let wanted = surface_pieces(&masks) | padding(k);
                                let mut surface = flying_edges::mesh_masked(&b, &masks, &mesh_options(b.size(), wanted));
                                let ground = surface.triangle_count();
                                atlas_mesh::skirt::add_skirts(&mut surface, &b, atlas_mesh::skirt::ALL_FACES);
                                let (cull, meshed) = CullData::of_masks(k, &masks, &surface, wanted);
                                let middles = surface.triangles().take(ground).map(|t| k.to_world((t[0] + t[1] + t[2]) / 3.0)).collect();
                                SightNode { key: k, cull, meshed, ground, buffer: Some(b), middles }
                            }
                            None => SightNode { key: k, cull: CullData::uniform(cache.known_uniform(k).unwrap_or(false)), meshed: Box::new([]), ground: 0, buffer: None, middles: Vec::new() },
                        }
                    })
                })
                .collect();
            jobs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let data: bevy::platform::collections::HashMap<NodeKey, CullData> = built.iter().map(|n| (n.key, n.cull.clone())).collect();
        let leaves: HashSet<NodeKey> = s.leaves.iter().copied().collect();
        let tree = Tree { split: &s.split, leaves: &leaves };
        // The eye's space, from its node's buffer; the eye must be in open
        // space (every corner of its cell empty).
        let home = tree.leaf_at(eye.floor().as_ivec3()).expect("the eye in the tree");
        let o = home.sample_origin();
        let home_buffer = node_buffer(home, generator, &edits.overlay(o, o + CHUNK as i32 * home.step()), &cache);
        let cell = ((eye.floor().as_ivec3() - home.min()) / home.step()).as_uvec3();
        let start = home_buffer.as_ref().and_then(|b| SampleSpaces::of_masks(&atlas_mesh::Masks::of_buffer(b)).space_at(cell));
        let open = home_buffer.as_ref().is_none_or(|b| (0..8u32).all(|c| !b.get((cell.x + (c & 1)) as usize + atlas_voxel::APRON, (cell.y + (c >> 1 & 1)) as usize + atlas_voxel::APRON, (cell.z + (c >> 2)) as usize + atlas_voxel::APRON).is_solid()));
        let (_, build_t, g) = time(3, || SpaceGraph::new(&tree, &data));
        let eyes = EyeBox::new(eye, EYE_SLACK);
        let (walk_t, walk_best, walk) = time(20, || g.cave_walk(eye, start));
        let (sight_t, sight_best, sight) = time(20, || g.sight_walk(eye, eyes, start));
        let (walk, sight) = (walk.expect("in the tree"), sight.expect("in the tree"));
        let (answers_t, _, sight_hidden) = time(20, || built.iter().filter(|n| n.ground > 0 && !sight.sees(&g, n.key, &n.meshed, n.cull.bounds)).map(|n| n.key).collect::<HashSet<NodeKey>>());
        let walk_hidden: HashSet<NodeKey> = built.iter().filter(|n| n.ground > 0 && !g.sees_any(&walk, n.key, &n.meshed)).map(|n| n.key).collect();
        let ground = |set: &dyn Fn(NodeKey) -> bool| built.iter().filter(|n| set(n.key)).map(|n| n.ground).sum::<usize>();
        let total = ground(&|_| true);
        let k = |t: usize| t / 1000;
        let (w, sg) = (ground(&|n| walk_hidden.contains(&n)), ground(&|n| sight_hidden.contains(&n)));
        // Unbuilt cave pieces counted seen: by the walk, by sight.
        let pieces = |v: Vec<(NodeKey, atlas_visibility::pieces::PieceSet)>| v.iter().map(|(_, s)| s.count_ones() as usize).sum::<usize>();
        let p_walk = pieces(unseen(leaves.iter().copied(), &data, &g, Some(&walk)));
        let p_sight = pieces(unseen_in_sight(leaves.iter().copied(), &data, &g, Some(&sight)));
        // Brute force on this terrain: lines from the eye box's corners and
        // middle to triangles of nodes only the sight walk hides (and, as a
        // control, of nodes it draws), through every leaf's own buffer. A line with no density over ISO would see the
        // triangle (trilinear is not the mesh: lines grazing the ground
        // can go either way, so the densest point is kept).
        let by_key: bevy::platform::collections::HashMap<NodeKey, &SightNode> = built.iter().map(|n| (n.key, n)).collect();
        let check = |hidden: &dyn Fn(NodeKey) -> bool| {
            let (mut lines, mut clear, mut graze) = (0usize, 0usize, 0usize);
            let corners: Vec<Vec3> = (0..9).map(|c| if c == 8 { eye } else { eye + Vec3::new([-1.0, 1.0][c & 1], [-1.0, 1.0][c >> 1 & 1], [-1.0, 1.0][c >> 2]) * EYE_SLACK }).collect();
            for n in built.iter().filter(|n| hidden(n.key)) {
                let stride = (n.middles.len() / 40).max(1);
                for &t in n.middles.iter().step_by(stride) {
                    for &e in &corners {
                        lines += 1;
                        let most = densest_on_line(e, t, 1.5 * n.key.step() as f32, &tree, &by_key);
                        if most <= atlas_voxel::ISO as f32 - 30.0 {
                            clear += 1;
                        } else if most <= atlas_voxel::ISO as f32 {
                            graze += 1;
                        }
                    }
                }
            }
            (lines, clear, graze)
        };
        let only_sight = check(&|n| sight_hidden.contains(&n) && !walk_hidden.contains(&n));
        let drawn = check(&|n| !sight_hidden.contains(&n));
        // Moving: 120 u/s, the pass and four frames of 12 ms ahead (the
        // game's slack), so every eye within 6 units.
        let slack = EYE_SLACK + 120.0 * 0.05;
        let sight_moving = g.sight_walk(eye, EyeBox::new(eye, slack), start).expect("in the tree");
        let moving_hidden: HashSet<NodeKey> = built.iter().filter(|n| n.ground > 0 && !sight_moving.sees(&g, n.key, &n.meshed, n.cull.bounds)).map(|n| n.key).collect();
        let sm = ground(&|n| moving_hidden.contains(&n));
        let census = g.portal_census();
        let st = sight.stats;
        let walk_entered = g.to_reached(&walk).spaces.len();
        metric(format!("sight {name}: graph walk"), walk_t);
        metric(format!("sight {name}: sight walk"), sight_t);
        metric(format!("sight {name}: sight answers"), answers_t);
        println!("{name:<14} eye {eye:.0}{}: {} leaves, ground {} k tris, {} spaces, {} links", if open { "" } else { " (NOT in open space)" }, leaves.len(), k(total), g.space_count(), g.link_count());
        println!("  ground hidden: walk {} k, sight {} k (nodes: walk {}, sight {}); moving (slack {slack}): sight {} k", k(w), k(sg), walk_hidden.len(), sight_hidden.len(), k(sm));
        println!(
            "  time (mean / best): graph walk {walk_t:.2?} / {walk_best:.2?}, sight walk {sight_t:.2?} / {sight_best:.2?} + answers {answers_t:.2?}; graph build {build_t:.2?}"
        );
        println!("  sight walk: links followed {} (passed {}), spaces entered {} (walk {walk_entered}), popped {}, walked again {}", st.followed, st.passed, sight.entered_count(), st.popped, st.requeued);
        println!("  unbuilt cave pieces seen: walk {p_walk}, sight {p_sight}");
        println!(
            "  check, lines through the buffers: hidden only by sight {} lines, {} clear, {} grazing; drawn (control) {} lines, {} clear",
            only_sight.0, only_sight.1, only_sight.2, drawn.0, drawn.1
        );
        let pct = |a: u64, b: u64| a as f64 / b.max(1) as f64;
        println!(
            "  portals: {} B a link, {} KB; {:.1}% of links' ANDs in several patches; rectangle / AND squares {:.2} (several: {:.2}, rectangles of their patches / AND {:.2})",
            std::mem::size_of::<atlas_visibility::graph::Portal>(), g.portal_bytes() / 1024,
            100.0 * census.several as f64 / census.links.max(1) as f64, pct(census.rect_area, census.and_area),
            pct(census.several_rect_area, census.several_and_area), pct(census.several_patch_rect_area, census.several_and_area)
        );
    }
}

/// The link rules the census compares (`docs/octant-connectivity.md`), in
/// `Rule as usize` order.
const RULES: [Rule; 3] = [Rule::Open, Rule::Touch, Rule::Tight];

/// What the culling bench keeps of a node.
struct Node {
    key: NodeKey,
    cull: CullData,
    /// Triangles per open space.
    per: Vec<(u16, usize)>,
    /// Ground triangles (skirts left out).
    ground: usize,
    /// Full octant faces, and the octants with triangles.
    faces: (ZoneFaces, ZoneSet),
    /// Links by rule ([`RULES`]), and µs to work each out.
    links: [OctantLinks; 3],
    link_us: [f64; 3],
    /// Today's spaces, components of empty samples touching a face, and
    /// spaces holding more than one of them.
    spaces: (usize, usize, usize),
    /// Spaces by samples touching two faces or more (the walk can pass
    /// through them), and µs to label regions by cells and by samples.
    through: usize,
    regions_us: (f64, f64),
    /// Its open spaces by samples (`SampleSpaces`), and the spaces its
    /// mesh lies in, by cells and by samples.
    sample_spaces: Option<std::sync::Arc<[atlas_visibility::occlusion::Space]>>,
    /// Its open spaces by cells (today's before spaces by samples), dense.
    cell_spaces: Option<std::sync::Arc<[atlas_visibility::occlusion::Space]>>,
    meshed: (Box<[u16]>, Box<[u16]>),
    /// Under the surface over its whole footprint.
    buried: bool,
}

/// Whether a node's top lies under the generated surface over its whole
/// footprint (a 5 × 5 grid of columns), less a few steps.
fn buried(generator: &WorldGen, k: NodeKey) -> bool {
    let (lo, hi) = (k.min().as_vec3(), k.max().as_vec3());
    let lowest = (0..25).map(|i| generator.shape(lo.x + (hi.x - lo.x) * (i % 5) as f32 / 4.0, lo.z + (hi.z - lo.z) * (i / 5) as f32 / 4.0).height).fold(f32::INFINITY, f32::min);
    hi.y < lowest - 4.0 * k.step() as f32
}

/// The octant walks (`docs/occluder/octant-walk.md`,
/// `docs/occluder/octant-connectivity.md`), as the game hides ground: a
/// node's one ground mesh whole. Still (the slack ball) and moving at
/// 120 u/s along x. On top of the cave walk (by cells), which
/// run either way.
fn occlusion(eye: Vec3, tree: &Tree, built: &[Node], reached: &Option<atlas_visibility::occlusion::Reached>) {
    let ground: usize = built.iter().map(|n| n.ground).sum();
    // Hidden by the cave walk: none of its spaces with triangles reached.
    let by_walk: HashSet<NodeKey> = built.iter().filter(|n| n.ground > 0 && reached.as_ref().is_some_and(|r| n.per.iter().all(|&(s, _)| !r.sees(n.key, s)))).map(|n| n.key).collect();
    let base: HashSet<NodeKey> = by_walk.clone();
    let tris = |set: &HashSet<NodeKey>| built.iter().filter(|n| set.contains(&n.key)).map(|n| n.ground).sum::<usize>();
    let with = |set: &HashSet<NodeKey>| tris(&set.union(&base).copied().collect());
    println!("  ground {} k tris; cave walk hides {} k", ground / 1000, tris(&base) / 1000);
    // Census: per level, buried nodes and the rest, the share of link bits
    // 0 in octants with surface in them (uniform octants are all 0 or all
    // 1, counted apart), by rule; full faces for comparison.
    let mut levels: Vec<u8> = built.iter().map(|n| n.key.level).collect();
    levels.sort();
    levels.dedup();
    for buried in [true, false] {
        let mut rows = Vec::new();
        for &l in &levels {
            let nodes: Vec<&Node> = built.iter().filter(|n| n.key.level == l && n.buried == buried).collect();
            let (mut mixed, mut solid, mut empty) = (0usize, 0usize, 0usize);
            let mut zero = [0usize; 3];
            let mut full = (0, 0);
            for n in &nodes {
                for o in 0..8 {
                    let (s, e) = (n.faces.0.solid.has(o), n.faces.0.empty.has(o));
                    if s {
                        solid += 1;
                    } else if e {
                        empty += 1;
                    } else {
                        mixed += 1;
                        for r in 0..3 {
                            zero[r] += 36 - n.links[r].count_of(o);
                        }
                    }
                }
                let (f, t) = n.faces.0.full_count();
                full = (full.0 + f, full.1 + t);
            }
            if nodes.is_empty() {
                continue;
            }
            let pct = |z: usize| if mixed == 0 { String::from("-") } else { format!("{:.0}%", 100.0 * z as f64 / (36 * mixed) as f64) };
            rows.push(format!(
                "L{l}: {} nodes, octants {mixed} mixed / {solid} rock / {empty} air; links 0: open {} touch {} tight {}; faces full {:.0}%",
                nodes.len(), pct(zero[0]), pct(zero[1]), pct(zero[2]), 100.0 * full.0 as f64 / full.1.max(1) as f64
            ));
        }
        println!("  {}:", if buried { "buried nodes" } else { "nodes at the surface" });
        for r in rows {
            println!("    {r}");
        }
    }
    let us = |r: usize| { let v: Vec<f64> = built.iter().filter(|n| n.ground > 0).map(|n| n.link_us[r]).collect(); v.iter().sum::<f64>() / v.len().max(1) as f64 };
    let (sp, ss, split) = built.iter().fold((0, 0, 0), |a, n| (a.0 + n.spaces.0, a.1 + n.spaces.1, a.2 + n.spaces.2));
    println!("  links per node with triangles: open {:.0} µs, touch {:.0} µs, tight {:.0} µs; spaces {sp} -> {ss} of samples ({split} split)", us(0), us(1), us(2));
    let with_tris: Vec<&Node> = built.iter().filter(|n| n.ground > 0).collect();
    let mean = |f: &dyn Fn(&Node) -> f64| with_tris.iter().map(|n| f(n)).sum::<f64>() / with_tris.len().max(1) as f64;
    println!(
        "  spaces by samples touching 2+ faces: {} of {ss}; per node with triangles: regions by cells {:.0} µs, by samples {:.0} µs",
        built.iter().map(|n| n.through).sum::<usize>(), mean(&|n| n.regions_us.0), mean(&|n| n.regions_us.1)
    );
    for (label, moves) in [("still", (Vec3::splat(-0.25), Vec3::splat(0.25))), ("120 u/s", (Vec3::new(-0.25, -2.0, -2.0), Vec3::new(14.0, 2.0, 2.0)))] {
        println!("  {label}:");
        let octants = |n: &Node| n.faces.1;
        let all = built.len() * 8;
        let report = |name: &str, t: Duration, reach: &atlas_visibility::zones::ZoneReach| {
            let hidden: HashSet<NodeKey> = built.iter().filter(|n| { let m = octants(n); !m.is_empty() && m.iter().all(|o| !reach.has(n.key, o)) }).map(|n| n.key).collect();
            metric(format!("occlusion {eye:.0} {label}: {name}"), t);
            println!("    {name:<12} {t:>8.2?} reaches {:>5.1}% of octants, hides {:>5} k (with the walk {:>5} k)", 100.0 * reach.len() as f32 / all as f32, tris(&hidden) / 1000, with(&hidden) / 1000);
        };
        let faces: bevy::platform::collections::HashMap<NodeKey, ZoneFaces> = built.iter().map(|n| (n.key, n.faces.0)).collect();
        let (t, _, reach) = time(3, || zone_walk((eye + moves.0, eye + moves.1), tree, 2, |k| faces.get(&k).copied()));
        let Some(reach) = reach else {
            println!("  {label}: the eye's box is outside the tree");
            continue;
        };
        report("full faces", t, &reach);
        for (r, rule) in RULES.iter().enumerate() {
            let links: bevy::platform::collections::HashMap<NodeKey, OctantLinks> = built.iter().map(|n| (n.key, n.links[r])).collect();
            let (t, _, reach) = time(3, || link_walk((eye + moves.0, eye + moves.1), tree, |k| links.get(&k).copied()));
            report(&format!("links {rule:?}"), t, &reach.expect("in the tree"));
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
