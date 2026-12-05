//! Timing harness for the mesher and the water simulation.
//!
//! ```bash
//! cargo run --release --example isosurface_bench
//! ```
//!
//! Release only: the dev profile builds this crate at `opt-level = 1`.

use std::time::{Duration, Instant};

/// The app's allocator, so the numbers match what the app pays.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use bevy::{
    math::{IVec2, IVec3, UVec3, Vec2, Vec3},
    platform::collections::HashSet,
};
use bevy_verse::voxel_terrain::{
    demo::{build_window, WORLD_CHUNKS},
    isosurface::{dual, gpu::GpuMesher, test_maps, Material, MeshOptions, VoxelBuffer},
    water::{
        cells::WaterCells,
        gpu::GpuWaterSim,
        far::{self, FarWater},
        parked::{window_levels, world_ground, ParkedWater},
        render::WaterField,
        volume::{region_dims, WaterBricks},
        sim::{Source, WaterSim, FULL},
    },
    world::{
        edits::{EditStore, Overlay},
        generator::{WorldGen, SEA_LEVEL},
        lod::{node_buffer, node_surface, select, BoundsCache, NodeKey, Window},
        occlusion::{cave_walk, eye_space, horizon_hidden, CullData, Tree},
        terrain::{Terrain, CHUNK},
    },
};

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

fn mesh_row(name: &str, buffer: &VoxelBuffer, options: &MeshOptions, gpu: Option<&GpuMesher>) {
    let (mean, best, s) = time(20, || dual::mesh(buffer, options));
    println!(
        "{name:<28} {:>4}³  mean {:>8.2?}  best {:>8.2?}  {:>7} tris  {:>7} verts",
        buffer.size(),
        mean,
        best,
        s.triangle_count(),
        s.vertex_count()
    );
    if let Some(gpu) = gpu.filter(|g| g.size() == buffer.size()) {
        let (mean, best, s) = time(20, || gpu.mesh(buffer, options));
        match s {
            Some(s) => println!(
                "{:<28}        mean {:>8.2?}  best {:>8.2?}  {:>7} tris  {:>7} verts",
                "  on the GPU",
                mean,
                best,
                s.triangle_count(),
                s.vertex_count()
            ),
            None => println!("{:<28}        overflows: falls back to the CPU", "  on the GPU"),
        }
    }
}

fn main() {
    // `-- culling`: that section alone.
    if std::env::args().any(|a| a == "culling") {
        culling(&WorldGen::default(), Window::at_origin(WORLD_CHUNKS));
        return;
    }
    if std::env::args().any(|a| a == "foliage") {
        foliage(&WorldGen::default());
        return;
    }
    println!("-- mesher --");
    let gpu = GpuMesher::headless(CHUNK);
    if gpu.is_none() {
        println!("(no GPU adapter: CPU only)");
    }
    let gpu = gpu.as_ref();
    let snap = MeshOptions::default();
    mesh_row("sphere, grass", &test_maps::sphere(64, 28.0, Material::Grass), &snap, gpu);
    mesh_row("sphere, stone", &test_maps::sphere(64, 28.0, Material::Stone), &snap, gpu);
    mesh_row("hills, grass", &test_maps::hills(64, Material::Grass), &snap, gpu);
    mesh_row("noise (worst case)", &test_maps::pseudo_random(64, 1), &snap, gpu);

    let generator = WorldGen::default();
    let mut terrain = Terrain::new(WORLD_CHUNKS);
    let start = Instant::now();
    generator.generate(&mut terrain);
    let first = start.elapsed();
    // Again, with the river index and lake caches built.
    let start = Instant::now();
    generator.generate(&mut terrain);
    println!("generate world {:?} samples: {:.2?} (first, with the river index: {first:.2?})", terrain.dims(), start.elapsed());
    for c in [UVec3::new(0, 0, 0), UVec3::new(1, 0, 2)] {
        let buffer = terrain.chunk_buffer(c);
        mesh_row(&format!("world chunk {c}"), &buffer, &MeshOptions::chunk(CHUNK, dual::SNAP), gpu);
    }

    // The whole world: CPU on every core, as the demo does, against the GPU
    // one chunk after another.
    let chunks: Vec<UVec3> = (0..WORLD_CHUNKS.z)
        .flat_map(|z| (0..WORLD_CHUNKS.y).flat_map(move |y| (0..WORLD_CHUNKS.x).map(move |x| UVec3::new(x, y, z))))
        .collect();
    let buffers: Vec<VoxelBuffer> = chunks.iter().map(|&c| terrain.chunk_buffer(c)).collect();
    let options = MeshOptions::chunk(CHUNK, dual::SNAP);
    let (mean, _, _) = time(5, || {
        std::thread::scope(|s| {
            let handles: Vec<_> = buffers.iter().map(|b| s.spawn(|| dual::mesh(b, &options))).collect();
            handles.into_iter().map(|h| h.join().unwrap().triangle_count()).sum::<usize>()
        })
    });
    println!("whole world, {} chunks, CPU threads: {:.2?}", chunks.len(), mean);
    if let Some(gpu) = gpu {
        let (mean, _, _) = time(5, || buffers.iter().map(|b| gpu.mesh_or_cpu(b, &options).triangle_count()).sum::<usize>());
        println!("whole world, {} chunks, GPU:         {:.2?}", chunks.len(), mean);
    }
    // An edit touching 4 chunks, as the demo remeshed it before: the GPU
    // mesher on the main thread, chunk after chunk, each two round trips.
    // Now it is copied out (all the frame pays) and meshed on the pool.
    let edit = &buffers[..4];
    if let Some(gpu) = gpu {
        let (mean, best, _) = time(10, || edit.iter().map(|b| gpu.mesh_or_cpu(b, &options).triangle_count()).sum::<usize>());
        println!("edit, 4 chunks, GPU on the main thread (before): mean {mean:.2?}, best {best:.2?}");
    }
    let (mean, _, _) = time(10, || edit.iter().map(|_| terrain.chunk_buffer(chunks[0]).size()).sum::<usize>());
    println!("edit, 4 chunks, copied out for the pool (now, on the main thread): {mean:.2?}");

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
        let tris = buffer.as_ref().and_then(|b| node_surface(b, 0b11_1111, dual::SNAP)).map_or(0, |s| s.triangle_count());
        let (mesh, _, _) = time(5, || buffer.as_ref().map(|b| node_surface(b, 0b11_1111, dual::SNAP)));
        println!("{name:<28} generate {mean:>8.2?}  mesh + skirts {mesh:>8.2?}  {tris:>7} tris");
    }
    let camera = Vec3::new(-400.0, 60.0, 500.0);
    let (mean, _, s) = time(20, || select(camera, window, &HashSet::default()));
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
                    scope.spawn(move || node_buffer(k, generator, &Overlay::default(), cache).and_then(|b| node_surface(&b, 0b11_1111, dual::SNAP)).map_or(0, |s| s.triangle_count()))
                })
                .collect();
            jobs.into_iter().map(|h| h.join().unwrap()).sum::<usize>()
        })
    });
    println!("whole view, CPU threads: {mean:.2?}, {tris} tris");

    culling(&generator, window);

    // Moving the window: everything `follow_camera_with_window` does on the
    // CPU, two chunks over (park, generate, edits, rooms, unpark/flood,
    // cells, field, bricks).
    let edits = EditStore::default();
    let mut parked = ParkedWater::default();
    let (t0, g0) = build_window(&generator, &edits, &mut parked, IVec3::ZERO);
    let mut at = IVec3::ZERO;
    let (mean, best, _) = time(4, || {
        parked.park(&g0, t0.origin(), &window_levels(&generator, &g0, t0.origin()));
        at.x += 2;
        let (t, g) = build_window(&generator, &edits, &mut parked, at);
        let field = WaterField::build(&WaterCells::from_sim(&g));
        let bricks = WaterBricks::build(&field);
        (t.chunks(), bricks)
    });
    println!("window move (terrain, water, field, bricks): mean {mean:.2?}, best {best:.2?}");

    println!("-- water --");
    let start = Instant::now();
    let mut grid = WaterSim::for_terrain(&terrain);
    println!("rooms for {} cells: {:.2?}", grid.dims(), start.elapsed());
    let max = grid.dims() - UVec3::ONE;
    grid.flood_below(SEA_LEVEL, UVec3::new(1, 0, 1), UVec3::new(max.x - 1, max.y, max.z - 1));
    grid.sources.push(Source { cell: generator.spring_cell(&terrain), rate: FULL / 3 });
    let mut worst = Duration::ZERO;
    let start = Instant::now();
    let ticks = 400;
    for _ in 0..ticks {
        let t = Instant::now();
        grid.step();
        worst = worst.max(t.elapsed());
    }
    println!(
        "{ticks} ticks: mean {:.2?}, worst {:.2?}, {} active at the end",
        start.elapsed() / ticks,
        worst,
        grid.active_count()
    );
    if let Some(mut gpu_water) = GpuWaterSim::headless() {
        let mut g = grid.clone();
        let mut worst = Duration::ZERO;
        let start = Instant::now();
        for _ in 0..ticks {
            let t = Instant::now();
            gpu_water.step(&mut g);
            worst = worst.max(t.elapsed());
        }
        println!("{ticks} ticks on the GPU (every room, with readback): mean {:.2?}, worst {:.2?}", start.elapsed() / ticks, worst);
    }
    let start = Instant::now();
    let cells = WaterCells::from_sim(&grid);
    let field = WaterField::build(&cells);
    println!("voxelise + field for the whole world: {:.2?}", start.elapsed());
    // The water is sphere-traced; what the CPU builds is which bricks hold
    // surface and their boxes per region.
    let (mean, best, bricks) = time(5, || WaterBricks::build(&field));
    println!("brick flags for the whole world: mean {mean:.2?}, best {best:.2?}");
    let rd = region_dims(field.dims());
    let regions: Vec<UVec3> = (0..rd.z).flat_map(|z| (0..rd.y).flat_map(move |y| (0..rd.x).map(move |x| UVec3::new(x, y, z)))).collect();
    let (mean, best, boxes) = time(20, || regions.iter().filter(|&&r| bricks.region_mesh(r).is_some()).count());
    println!("brick boxes for all {} regions ({boxes} with surface): mean {mean:.2?}, best {best:.2?}", regions.len());

    println!("-- far water --");
    // A hundred ponds poured over a square kilometre outside any window,
    // ticked as the app does (5 Hz), the ground cached across ticks.
    let gen = WorldGen::default();
    let edits = EditStore::default();
    let cache = std::cell::RefCell::new(bevy::platform::collections::HashMap::<IVec2, far::Ground>::default());
    let ground = |k: IVec2| *cache.borrow_mut().entry(k).or_insert_with(|| world_ground(&gen, &edits, k));
    let mut water = FarWater::default();
    for i in 0..100 {
        let at = IVec2::new(2000 + (i % 10) * 100, 2000 + (i / 10) * 100);
        water.add(far::coarse(at), 200 * far::CELL, &ground);
    }
    let border = Default::default();
    let mut worst = Duration::ZERO;
    let (mut total, mut stepped) = (Duration::ZERO, 0);
    for t in 0..300 {
        let start = Instant::now();
        let tick = water.tick(&ground, &|_| false, &border);
        let took = start.elapsed();
        // The first ticks fill the ground cache.
        if t >= 10 {
            total += took;
            worst = worst.max(took);
            stepped += tick.stepped;
        }
    }
    println!(
        "300 ticks, 100 ponds: mean {:.2?}, worst {:.2?}, {} columns stepped a tick, {} stored at the end, {:.0} cells absorbed",
        total / 290,
        worst,
        stepped / 290,
        water.len(),
        water.absorbed as f64 / far::CELL as f64 * 16.0
    );
    // Drained lakes (for their sheets) over 20 000 parked columns round
    // lakes near the start: run when the parked water changes.
    let mut parked = ParkedWater::default();
    let lakes: Vec<_> = (-4..4).flat_map(|z| (-4..4).map(move |x| IVec2::new(x, z))).filter_map(|c| gen.lake_at(c)).collect();
    for i in 0..20_000 {
        let lake = &lakes[i % lakes.len()];
        let c = lake.centre.floor().as_ivec2() + IVec2::new((i / lakes.len()) as i32 % 40 - 20, (i / lakes.len() / 40) as i32 - 20);
        parked.insert(IVec3::new(c.x, 0, c.y), vec![(0, FULL, [0.0; 4])]);
    }
    let (mean, best, n) = time(5, || parked.drained_lakes(&gen).len());
    println!("drained lakes over 20 000 parked columns: mean {mean:.2?}, best {best:.2?}, {n} coarse columns");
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
    for (name, xz, above) in [("valley floor", Vec2::new(-400.0, 500.0), 2.0), ("on the ground", Vec2::new(150.0, 120.0), 2.0), ("high up", Vec2::new(150.0, 120.0), 300.0), ("far, caves", Vec2::new(1500.0, 1200.0), 2.0)] {
        let ground = generator.shape(xz.x, xz.y).height;
        let eye = Vec3::new(xz.x, ground + above, xz.y);
        let s = select(eye, window, &HashSet::default());
        let cache = BoundsCache::default();
        let mut keys: Vec<NodeKey> = s.leaves.clone();
        keys.sort_by_key(|k| (k.index.y < 0, k.index.y));
        // Per node, its cull data and its triangles per open space.
        type Node = (NodeKey, CullData, Vec<(u16, usize)>);
        let built: Vec<Node> = std::thread::scope(|scope| {
            let jobs: Vec<_> = keys
                .iter()
                .map(|&k| {
                    let (generator, cache) = (generator, &cache);
                    scope.spawn(move || match node_buffer(k, generator, &Overlay::default(), cache) {
                        Some(b) => {
                            let surface = node_surface(&b, 0b11_1111, dual::SNAP).unwrap_or_default();
                            VERTS.fetch_add(surface.vertex_count(), std::sync::atomic::Ordering::Relaxed);
                            if !surface.is_empty() {
                                let mesh = bevy_verse::voxel_terrain::render::terrain_material::terrain_mesh(surface.clone(), |_| 1.0);
                                PACKED.fetch_add(mesh.count_vertices(), std::sync::atomic::Ordering::Relaxed);
                                BYTES.fetch_add(mesh.count_vertices() * 20 + mesh.indices().map_or(0, |i| i.len() * if matches!(i, bevy::render::mesh::Indices::U16(_)) { 2 } else { 4 }), std::sync::atomic::Ordering::Relaxed);
                            }
                            let (cull, spaces) = CullData::labelled(k, &b, &surface);
                            let mut per: std::collections::BTreeMap<u16, usize> = Default::default();
                            for s in spaces {
                                *per.entry(s).or_default() += 1;
                            }
                            (k, cull, per.into_iter().collect())
                        }
                        None => (k, CullData::uniform(cache.known_uniform(k).unwrap_or(false)), Vec::new()),
                    })
                })
                .collect();
            jobs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let data: bevy::platform::collections::HashMap<NodeKey, CullData> = built.iter().map(|(k, d, _)| (*k, d.clone())).collect();
        let tris: bevy::platform::collections::HashMap<NodeKey, usize> = built.iter().map(|(k, _, t)| (*k, t.iter().map(|p| p.1).sum())).collect();
        let parts: Vec<(NodeKey, u16, usize)> = built.iter().flat_map(|(k, _, t)| t.iter().map(|&(s, n)| (*k, s, n))).collect();
        let tris_total: usize = built.iter().flat_map(|b| b.2.iter().map(|p| p.1)).sum();
        let (v, pv, bytes) = (VERTS.swap(0, std::sync::atomic::Ordering::Relaxed), PACKED.swap(0, std::sync::atomic::Ordering::Relaxed), BYTES.swap(0, std::sync::atomic::Ordering::Relaxed));
        println!("  meshes: {} k vertices ({} MB at 40 B, 32-bit indices {} MB) -> packed {} k vertices, {} MB with indices", v / 1000, (v * 40) >> 20, (tris_total * 12) >> 20, pv / 1000, bytes >> 20);
        let spaces: usize = data.values().map(|d| d.occlusion.spaces.len()).sum();
        let most = data.values().map(|d| d.occlusion.spaces.len()).max().unwrap_or(0);
        println!("  {spaces} open spaces ({} MB of face masks), at most {most} in a node", (spaces * std::mem::size_of::<bevy_verse::voxel_terrain::world::occlusion::Space>()) >> 20);
        let leaves: HashSet<NodeKey> = s.leaves.iter().copied().collect();
        let tree = Tree { split: &s.split, leaves: &leaves };
        // The walk starts in the eye's open space (from its node's buffer).
        let home = tree.leaf_at(eye.floor().as_ivec3());
        let (space_t, _, space) = time(5, || {
            home.and_then(|k| node_buffer(k, generator, &Overlay::default(), &cache).and_then(|b| eye_space(&b, (eye.floor().as_ivec3() - k.min()).as_uvec3())))
        });
        let (walk_t, _, reached) = time(5, || cave_walk(eye, &tree, &data, space));
        let (horizon_t, _, hidden) = time(5, || horizon_hidden(eye, &tree, &data));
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

/// Tree and grass placement and meshing per node, by level.
fn foliage(gen: &WorldGen) {
    use bevy_verse::voxel_terrain::{
        render::trees::foliage_mesh,
        world::foliage::{grass, place, Felled},
    };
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
