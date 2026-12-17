//! How much of the terrain round an eye is really in sight: level-0 nodes
//! from the generator, each triangle's middle ray-cast from the eye through
//! the cells (a cell with eight solid corners blocks). Per drawn part (node,
//! open space), whether any of its triangles is in sight: the most any
//! culling by parts can hide. `cargo run --release --example tri_census -- x y z`
use atlas_mesh::flying_edges;
use atlas_voxel::{VoxelBuffer, ISO};
use atlas_world::{edits::Overlay, generator::WorldGen, lod::{node_buffer, BoundsCache, NodeKey}, terrain::STRIDE};
use bevy::math::{IVec3, Vec3};
use bevy::platform::collections::HashMap;

static DEGEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static SMALL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn main() {
    let a: Vec<f32> = std::env::args().skip(1).filter_map(|s| s.parse().ok()).collect();
    let eye = if a.len() >= 3 { Vec3::new(a[0], a[1], a[2]) } else { Vec3::new(-795.0, 131.0, -194.0) };
    let gen = WorldGen::default();
    let cache = BoundsCache::default();
    let node_of = |c: IVec3| NodeKey::holding(c, 0);
    let at = node_of(eye.floor().as_ivec3()).index;
    let mut nodes: HashMap<NodeKey, (Option<VoxelBuffer>, bool)> = HashMap::default();
    for y in at.y - 2..=at.y + 2 {
        let keys: Vec<NodeKey> = (at.z - 2..=at.z + 2).flat_map(|z| (at.x - 2..=at.x + 2).map(move |x| NodeKey { level: 0, index: IVec3::new(x, y, z) })).collect();
        let built: Vec<_> = std::thread::scope(|s| {
            let jobs: Vec<_> = keys.iter().map(|&k| { let (gen, cache) = (&gen, &cache); s.spawn(move || (k, node_buffer(k, gen, &Overlay::default(), cache))) }).collect();
            jobs.into_iter().map(|j| j.join().unwrap()).collect()
        });
        for (k, b) in built {
            let solid = b.is_none() && cache.known_uniform(k).unwrap_or(false);
            nodes.insert(k, (b, solid));
        }
    }
    let rock = |c: IVec3| match nodes.get(&node_of(c)) {
        Some((Some(b), _)) => {
            let l = (c - node_of(c).sample_origin()).as_uvec3();
            (0..8).all(|i| b.get(l.x as usize + (i & 1), l.y as usize + (i >> 1 & 1), l.z as usize + (i >> 2)).density() > ISO)
        }
        Some((None, s)) => *s,
        None => false,
    };
    // Amanatides–Woo through the cells from the eye to half a unit short of the target.
    let clear = |target: Vec3| {
        let d = target - eye;
        let len = d.length();
        let end = len - 0.5;
        if end <= 0.0 { return true; }
        let dir = d / len;
        let mut c = eye.floor().as_ivec3();
        let step = dir.signum().as_ivec3();
        let next = |i: usize| if dir[i] > 0.0 { (c[i] as f32 + 1.0 - eye[i]) / dir[i] } else if dir[i] < 0.0 { (c[i] as f32 - eye[i]) / dir[i] } else { f32::INFINITY };
        let mut t_max = Vec3::new(next(0), next(1), next(2));
        let t_delta = Vec3::new(1.0 / dir.x.abs(), 1.0 / dir.y.abs(), 1.0 / dir.z.abs());
        loop {
            if rock(c) { return false; }
            let i = if t_max.x < t_max.y && t_max.x < t_max.z { 0 } else if t_max.y < t_max.z { 1 } else { 2 };
            if t_max[i] > end { return true; }
            c[i] += step[i];
            t_max[i] += t_delta[i];
        }
    };
    let (mut total, mut in_sight, mut part_total, mut part_seen) = (0usize, 0usize, 0usize, 0usize);
    let mut by_row: std::collections::BTreeMap<i32, (usize, usize, usize)> = Default::default();
    let meshes: Vec<_> = nodes.iter().filter_map(|(k, (b, _))| b.as_ref().map(|b| (*k, b))).collect();
    let results: Vec<_> = std::thread::scope(|s| {
        let jobs: Vec<_> = meshes.iter().map(|&(k, b)| { let clear = &clear; s.spawn(move || {
            let surface = flying_edges::mesh_chunk(b);
            let regions = atlas_visibility::regions::Regions::of_buffer(b);
            let labels: Vec<u16> = surface.triangles().map(|t| regions.space_index_of_point((t[0] + t[1] + t[2]) / 3.0)).collect();
            let mut parts: HashMap<u16, (usize, bool)> = HashMap::default();
            // Finer parts: the node's space split by sub-blocks of 30, 20, 15 cells.
            let mut finer: [HashMap<(u16, u32), (usize, bool)>; 3] = Default::default();
            let mut seen = 0;
            let degenerate = surface.indices.chunks(3).filter(|t| {
                let [a, b, c] = [0, 1, 2].map(|i| surface.positions[t[i] as usize]);
                (b - a).cross(c - a).length_squared() < 1e-12
            }).count();
            let small = surface.indices.chunks(3).filter(|t| {
                let [a, b, c] = [0, 1, 2].map(|i| surface.positions[t[i] as usize]);
                (b - a).cross(c - a).length() * 0.5 < 0.05
            }).count();
            DEGEN.fetch_add(degenerate, std::sync::atomic::Ordering::Relaxed);
            SMALL.fetch_add(small, std::sync::atomic::Ordering::Relaxed);
            for (t, tri) in surface.indices.chunks(3).enumerate() {
                let m = k.to_world(tri.iter().map(|&i| surface.positions[i as usize]).sum::<Vec3>() / 3.0);
                let c = clear(m);
                seen += c as usize;
                let p = parts.entry(labels[t]).or_default();
                p.0 += 1;
                p.1 |= c;
                let local = (m - k.min().as_vec3()).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(STRIDE as i32 - 1));
                for (f, b) in finer.iter_mut().zip([30, 20, 15]) {
                    let sb = local / b;
                    let p = f.entry((labels[t], (sb.x + 8 * (sb.y + 8 * sb.z)) as u32)).or_default();
                    p.0 += 1;
                    p.1 |= c;
                }
            }
            (k, surface.triangle_count(), seen, parts, finer.map(|f| f.values().filter(|p| p.1).map(|p| p.0).sum::<usize>()))
        }) }).collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect()
    });
    let mut fine_seen = [0usize; 3];
    for (k, n, seen, parts, fs) in results {
        for i in 0..3 { fine_seen[i] += fs[i]; }
        total += n;
        in_sight += seen;
        let pt: usize = parts.values().map(|p| p.0).sum();
        let ps: usize = parts.values().filter(|p| p.1).map(|p| p.0).sum();
        part_total += pt;
        part_seen += ps;
        let r = by_row.entry(k.index.y).or_default();
        r.0 += n; r.1 += seen; r.2 += ps;
    }
    let k = |v: usize| v / 1000;
    println!("eye {eye}: 5x5x5 level-0 nodes, {} k triangles", k(total));
    println!("middles in sight: {} k ({:.1}%); in parts with any in sight: {} k ({:.1}%)", k(in_sight), 100.0 * in_sight as f64 / total as f64, k(part_seen), 100.0 * part_seen as f64 / part_total as f64);
    println!("zero-area triangles {} k, area < 0.05 cell² {} k", k(DEGEN.load(std::sync::atomic::Ordering::Relaxed)), k(SMALL.load(std::sync::atomic::Ordering::Relaxed)));
    for (i, b) in [30, 20, 15].iter().enumerate() {
        println!("  parts split by {b}-cell sub-blocks: in seen parts {} k ({:.1}%)", k(fine_seen[i]), 100.0 * fine_seen[i] as f64 / part_total as f64);
    }
    for (y, (n, s, p)) in by_row { println!("  row y {y}: {} k, in sight {} k, in seen parts {} k", k(n), k(s), k(p)); }
}
