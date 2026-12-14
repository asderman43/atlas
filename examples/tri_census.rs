//! How much of the terrain round an eye is really in sight: level-0 nodes
//! from the generator, each triangle's middle ray-cast from the eye through
//! the cells (a cell with eight solid corners blocks). Per drawn part (node,
//! open space), whether any of its triangles is in sight: the most any
//! culling by parts can hide. `cargo run --release --example tri_census -- x y z`
use atlas_mesh::flying_edges;
use atlas_voxel::{VoxelBuffer, APRON, ISO};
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
    let node_of = |c: IVec3| NodeKey { level: 0, index: (c - APRON as i32).div_euclid(IVec3::splat(STRIDE as i32)) };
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
            // Per part (space), the 16-sample blocks of the buffer its triangles touch.
            let mut blocks: HashMap<u16, u64> = HashMap::default();
            // Finer parts: (space, 32-sample octant) and (space, 16-sample block) of the
            // triangle's middle, each with the blocks its triangles touch.
            let mut oct: HashMap<(u16, u32), (usize, u64)> = HashMap::default();
            let mut blk: HashMap<(u16, u32), (usize, u64)> = HashMap::default();
            let mut oct8: HashMap<(u16, u32), (usize, std::collections::BTreeSet<u32>)> = HashMap::default();
            let mut blk8: HashMap<(u16, u32), (usize, std::collections::BTreeSet<u32>)> = HashMap::default();
            for (t, tri) in surface.indices.chunks(3).enumerate() {
                let ps = [0, 1, 2].map(|i| surface.positions[tri[i] as usize]);
                let lo = ps[0].min(ps[1]).min(ps[2]);
                let hi = ps[0].max(ps[1]).max(ps[2]);
                let (a, b) = ((lo / 16.0).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(3)), (hi / 16.0).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(3)));
                let mut touched = 0u64;
                for z in a.z..=b.z { for y in a.y..=b.y { for x in a.x..=b.x { touched |= 1 << (x + 4 * (y + 4 * z)); } } }
                *blocks.entry(labels[t]).or_default() |= touched;
                let mid = ((ps[0] + ps[1] + ps[2]) / 3.0 / 16.0).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(3));
                let o = oct.entry((labels[t], ((mid.x / 2) + 2 * ((mid.y / 2) + 2 * (mid.z / 2))) as u32)).or_default();
                o.0 += 1; o.1 |= touched;
                let o = blk.entry((labels[t], (mid.x + 4 * (mid.y + 4 * mid.z)) as u32)).or_default();
                o.0 += 1; o.1 |= touched;
                let (a8, b8) = ((lo / 8.0).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(7)), (hi / 8.0).floor().as_ivec3().clamp(IVec3::ZERO, IVec3::splat(7)));
                let mut t8 = Vec::new();
                for z in a8.z..=b8.z { for y in a8.y..=b8.y { for x in a8.x..=b8.x { t8.push((x + 8 * (y + 8 * z)) as u32); } } }
                let o = oct8.entry((labels[t], ((mid.x / 2) + 2 * ((mid.y / 2) + 2 * (mid.z / 2))) as u32)).or_default();
                o.0 += 1; o.1.extend(t8.iter().copied());
                let o = blk8.entry((labels[t], (mid.x + 4 * (mid.y + 4 * mid.z)) as u32)).or_default();
                o.0 += 1; o.1.extend(t8.iter().copied());
            }
            let occ = atlas_visibility::occluder::Rock::of_buffer(b);
            (k, surface.triangle_count(), seen, parts, finer.map(|f| f.values().filter(|p| p.1).map(|p| p.0).sum::<usize>()), blocks, occ, oct, blk, oct8, blk8)
        }) }).collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect()
    });
    let mut fine_seen = [0usize; 3];
    let mut all_occ: Vec<(NodeKey, std::sync::Arc<atlas_visibility::occluder::Rock>)> = Vec::new();
    let mut all_parts: Vec<(NodeKey, u64, usize, bool)> = Vec::new();
    let mut fine_parts: [Vec<(NodeKey, u64, usize)>; 2] = Default::default();
    let mut fine8: [Vec<(NodeKey, Vec<u32>, usize)>; 2] = Default::default();
    for (k, n, seen, parts, fs, blocks, occ, oct, blk, oct8, blk8) in results {
        fine8[0].extend(oct8.into_values().map(|v| (k, v.1.into_iter().collect(), v.0)));
        fine8[1].extend(blk8.into_values().map(|v| (k, v.1.into_iter().collect(), v.0)));
        fine_parts[0].extend(oct.values().map(|v| (k, v.1, v.0)));
        fine_parts[1].extend(blk.values().map(|v| (k, v.1, v.0)));
        if let Some(r) = occ { all_occ.push((k, r)); }
        for (sp, m) in &blocks { let p = parts[sp]; all_parts.push((k, *m, p.0, p.1)); }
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
    for (k, (b, solid)) in &nodes { if b.is_none() && *solid { all_occ.push((*k, atlas_visibility::occluder::Rock::full())); } }
    let map = atlas_visibility::occluder::RockMap::new(all_occ.iter().cloned());
    let fly = Vec3::new(-95.0, 0.0, -31.0) * 0.07;
    let reach: Vec<(String, (Vec3, Vec3))> = match std::env::var("REACH") {
        Ok(list) => list.split(',').filter_map(|r| r.parse::<f32>().ok()).map(|r| (format!("±{r}"), (Vec3::splat(-r), Vec3::splat(r)))).collect(),
        Err(_) => vec![("still".into(), (Vec3::ZERO, Vec3::ZERO)), ("±1".into(), (Vec3::splat(-1.0), Vec3::splat(1.0))), ("flying 100 u/s, 70 ms".into(), (fly.min(Vec3::ZERO) - 0.25, fly.max(Vec3::ZERO) + 0.25))],
    };
    for (name, moves) in reach {
        let slack = &name;
        let t = std::time::Instant::now();
        let mut cube = atlas_visibility::occluder::DepthCube::new(eye, moves, &map);
        let (mut hid, mut wrong) = (0usize, 0usize);
        let (mut blocks, mut blocks_hidden) = (0usize, 0usize);
        for (k, m, n, seen) in &all_parts {
            let o = k.sample_origin().as_vec3();
            let mut all = true;
            for i in (0..64).filter(|i| m & (1u64 << i) != 0) {
                let c = Vec3::new((i % 4) as f32, (i / 4 % 4) as f32, (i / 16) as f32) * 16.0;
                let h = cube.hides(o + c, o + c + 16.0);
                blocks += 1;
                blocks_hidden += h as usize;
                all &= h;
            }
            if all { hid += n; wrong += *seen as usize; }
            let _ = 0;
        }
        for (fname, fp) in ["octants", "16-blocks"].iter().zip(&fine_parts) {
            let mut h = 0usize;
            for (k, m, n) in fp {
                let o = k.sample_origin().as_vec3();
                if (0..64).filter(|i| m & (1u64 << i) != 0).all(|i| { let c = Vec3::new((i % 4) as f32, (i / 4 % 4) as f32, (i / 16) as f32) * 16.0; cube.hides(o + c, o + c + 16.0) }) { h += n; }
            }
            println!("  parts by space and {fname} ({} parts): hidden {} k ({:.1}%)", fp.len(), k(h), 100.0 * h as f64 / part_total as f64);
        }
        for (fname, fp) in ["octants, 8-sample tests", "16-blocks, 8-sample tests"].iter().zip(&fine8) {
            let mut h = 0usize;
            for (k, bs, n) in fp {
                let o = k.sample_origin().as_vec3();
                if bs.iter().all(|&i| { let c = Vec3::new((i % 8) as f32, (i / 8 % 8) as f32, (i / 64) as f32) * 8.0; cube.hides(o + c, o + c + 8.0) }) { h += n; }
            }
            println!("  parts by space and {fname}: hidden {} k ({:.1}%)", k(h), 100.0 * h as f64 / part_total as f64);
        }
        println!("rock occlusion, slack {slack}: {:.2?}; blocks hidden {blocks_hidden} of {blocks}; parts hidden {} k triangles ({:.1}%), of them parts with a triangle in sight: {wrong}", t.elapsed(), k(hid), 100.0 * hid as f64 / part_total as f64);
    }
    for (i, b) in [30, 20, 15].iter().enumerate() {
        println!("  parts split by {b}-cell sub-blocks: in seen parts {} k ({:.1}%)", k(fine_seen[i]), 100.0 * fine_seen[i] as f64 / part_total as f64);
    }
    for (y, (n, s, p)) in by_row { println!("  row y {y}: {} k, in sight {} k, in seen parts {} k", k(n), k(s), k(p)); }
}
