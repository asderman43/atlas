//! Experiment: what the shadow-height map costs and how far it is from a 1-unit march of the
//! ground's heights. Five places round high summits, 20,000 points each.
//! `cargo run --release --example shadow_bench [-- --threads 6]`

use std::time::Instant;

use atlas_mesh::{ao, chunk, sky::Sky, Masks};
use atlas_world::{
    edits::Overlay,
    generator::WorldGen,
    lod::{node_buffer, BoundsCache, NodeKey},
    shadow_map::{self, ShadowMap, NONE, TOP},
};
use bevy::math::{IVec3, Vec2, Vec3};

const SUN: Vec3 = Vec3::new(-0.55, 0.62, 0.55);
const POINTS: usize = 20_000;
/// World units a map covers a side.
const SPAN: f32 = 8192.0;

fn main() {
    let gen = WorldGen::default();
    let tan = SUN.y / Vec2::new(SUN.x, SUN.z).length();
    let threads = std::env::args().skip_while(|a| a != "--threads").nth(1).and_then(|v| v.parse().ok()).unwrap_or(6);
    let places = places(&gen, threads);
    println!("sun tan {tan:.3}, places (x, z, height): {places:?}");
    build_times(&gen, tan, threads);
    errors(&gen, tan, threads, &places);
    ao_times(&gen, &places);
}

/// The highest summits of a coarse grid, 1500 units apart at least.
fn places(gen: &WorldGen, threads: usize) -> Vec<(f32, f32, f32)> {
    let (side, spacing) = (320usize, 64.0);
    let at0 = gen.window_centre() - Vec2::splat(side as f32 * spacing / 2.0);
    let h = shadow_map::heights(gen, at0, spacing, side, side, threads);
    let mut order: Vec<usize> = (0..h.len()).collect();
    order.sort_by(|&a, &b| h[b].total_cmp(&h[a]));
    let mut out: Vec<(f32, f32, f32)> = Vec::new();
    for k in order {
        let p = at0 + Vec2::new((k % side) as f32, (k / side) as f32) * spacing;
        if out.iter().all(|q| p.distance(Vec2::new(q.0, q.1)) > 1500.0) {
            out.push((p.x, p.y, h[k]));
            if out.len() == 5 {
                break;
            }
        }
    }
    out
}

fn build_times(gen: &WorldGen, tan: f32, threads: usize) {
    println!("\n| units/texel | side | padded | threads | heights ms | sweep ms | GPU MB (RG32F) | CPU peak MB |");
    let origin = gen.window_centre() - Vec2::splat(SPAN / 2.0);
    for spacing in [4.0f32, 8.0, 16.0] {
        let side = (SPAN / spacing) as usize;
        let w = side + shadow_map::margin(spacing, tan);
        for t in [1, threads] {
            let started = Instant::now();
            let h = shadow_map::heights(gen, origin, spacing, w, w, t);
            let heights = started.elapsed().as_secs_f64() * 1e3;
            let started = Instant::now();
            let shadow = shadow_map::sweep(&h, w, w, shadow_map::drop(spacing, tan));
            let sweep = started.elapsed().as_secs_f64() * 1e3;
            std::hint::black_box(&shadow);
            let gpu = (side * side * 8) as f64 / 1e6;
            let peak = gpu + (w * w * 8) as f64 / 1e6;
            println!("| {spacing} | {side} | {w} | {t} | {heights:.0} | {sweep:.1} | {gpu:.1} | {peak:.1} |");
        }
    }
    // Moving: a strip of 512 units on one side of an 8-unit map.
    let started = Instant::now();
    let w = 1024 + shadow_map::margin(8.0, tan);
    std::hint::black_box(shadow_map::heights(gen, origin + Vec2::new(SPAN, 0.0), 8.0, 64, w, threads));
    println!("new heights for a 512-unit step at 8 units: {:.0} ms on {threads} threads", started.elapsed().as_secs_f64() * 1e3);
}

/// The height under which the sun is hidden at `p`, by 1-unit steps.
fn march(gen: &WorldGen, p: Vec2, y: f32, tan: f32) -> f32 {
    let s = Vec2::new(SUN.x, SUN.z).normalize();
    let (mut best, mut d) = (NONE, 1.0f32);
    let mut at = [Vec2::ZERO; 64];
    while d * tan < TOP - y {
        for (i, a) in at.iter_mut().enumerate() {
            *a = p + s * (d + i as f32);
        }
        for (i, shape) in gen.shapes_at(&at).into_iter().enumerate() {
            best = best.max(shape.height - (d + i as f32) * tan);
        }
        d += 64.0;
    }
    best
}

struct Point {
    p: Vec2,
    y: f32,
    truth: f32,
    facing: f32,
}

fn errors(gen: &WorldGen, tan: f32, threads: usize, places: &[(f32, f32, f32)]) {
    let sun = SUN.normalize();
    let mut all: Vec<Vec<Point>> = Vec::new();
    let started = Instant::now();
    for (n, &(x, z, _)) in places.iter().enumerate() {
        // Down-sun of the summit, where its shadow lies.
        let lo = Vec2::new(x + 300.0, z - 300.0) - 512.0;
        let at: Vec<Vec2> = (0..POINTS)
            .map(|i| {
                let k = (i + n * POINTS) as f32;
                lo + Vec2::new((k * 0.754_877_7).fract(), (k * 0.569_840_3).fract()) * 1024.0
            })
            .collect();
        let mut points: Vec<Point> = at.iter().map(|&p| Point { p, y: 0.0, truth: 0.0, facing: 0.0 }).collect();
        std::thread::scope(|scope| {
            for part in points.chunks_mut(POINTS.div_ceil(threads)) {
                scope.spawn(move || {
                    for q in part {
                        let h = |dx: f32, dz: f32| gen.shape(q.p.x + dx, q.p.y + dz).height;
                        let normal = Vec3::new(h(-1.0, 0.0) - h(1.0, 0.0), 2.0, h(0.0, -1.0) - h(0.0, 1.0)).normalize();
                        q.y = h(0.0, 0.0);
                        q.facing = normal.dot(sun);
                        q.truth = march(gen, q.p, q.y, tan);
                    }
                });
            }
        });
        all.push(points);
    }
    println!("\ntruth: {} points marched in {:.1} s", POINTS * places.len(), started.elapsed().as_secs_f64());
    println!("\n| units/texel | place | shadowed (truth) % | agree % | agree, N.L>0 % | shadowed IoU | wrong by >2 units % | H error p50/p95 (shadowed) |");
    for spacing in [4.0f32, 8.0, 16.0] {
        let mut total = [0usize; 7];
        let mut errs = Vec::new();
        for (n, points) in all.iter().enumerate() {
            let (x, z, _) = places[n];
            // A map over the points, snapped to its own lattice as the game would.
            let lo = ((Vec2::new(x + 300.0, z - 300.0) - 528.0) / spacing).floor() * spacing;
            let map = ShadowMap::bake(gen, lo, spacing, (1056.0 / spacing) as usize + 2, tan, threads);
            let mut c = [0usize; 7];
            let mut here = Vec::new();
            for q in points {
                let [h, _] = map.sample(q.p);
                let (t, m) = (q.y < q.truth, q.y < h);
                c[0] += 1;
                c[1] += t as usize;
                c[2] += (t == m) as usize;
                if q.facing > 0.0 {
                    c[3] += 1;
                    c[4] += (t == m) as usize;
                }
                c[5] += (t && m) as usize;
                c[6] += (t || m) as usize;
                if t {
                    here.push((h - q.truth).abs());
                }
            }
            let far: usize = points.iter().filter(|q| {
                let [h, _] = map.sample(q.p);
                (q.y < q.truth) != (q.y < h) && (q.y - q.truth).abs() > 2.0
            }).count();
            row(spacing, &n.to_string(), c, far, &mut here);
            for k in 0..7 {
                total[k] += c[k];
            }
            errs.extend(here);
        }
        let far = all.iter().enumerate().map(|(n, points)| {
            let (x, z, _) = places[n];
            let lo = ((Vec2::new(x + 300.0, z - 300.0) - 528.0) / spacing).floor() * spacing;
            let map = ShadowMap::bake(gen, lo, spacing, (1056.0 / spacing) as usize + 2, tan, threads);
            points.iter().filter(|q| (q.y < q.truth) != (q.y < map.sample(q.p)[0]) && (q.y - q.truth).abs() > 2.0).count()
        }).sum();
        row(spacing, "all", total, far, &mut errs);
    }
}

fn row(spacing: f32, place: &str, c: [usize; 7], far: usize, errs: &mut [f32]) {
    errs.sort_by(f32::total_cmp);
    let at = |f: f32| errs.get((errs.len() as f32 * f) as usize).copied().unwrap_or(0.0);
    let pc = |a: usize, b: usize| 100.0 * a as f64 / b.max(1) as f64;
    println!(
        "| {spacing} | {place} | {:.1} | {:.2} | {:.2} | {:.3} | {:.2} | {:.2} / {:.2} |",
        pc(c[1], c[0]), pc(c[2], c[0]), pc(c[4], c[3]), c[5] as f64 / c[6].max(1) as f64, pc(far, c[0]), at(0.5), at(0.95)
    );
}

/// The AO bake against the mesh it is added to, on chunks of the ground round the places.
fn ao_times(gen: &WorldGen, places: &[(f32, f32, f32)]) {
    let cache = BoundsCache::default();
    println!("\n| level | chunks | vertices/chunk | mesh ms | AO ms |");
    for level in [0usize, 2, 4] {
        let (mut n, mut verts, mut mesh_ms, mut ao_ms) = (0, 0, 0.0, 0.0);
        for &(x, z, _) in places {
            let width = 60 << level;
            for k in 0..16 {
                let (i, j) = (k % 4, k / 4);
                let p = Vec2::new(x + 200.0, z - 200.0) + Vec2::new(i as f32, j as f32) * width as f32;
                let y = gen.shape(p.x, p.y).height;
                let key = NodeKey { level: level as _, index: IVec3::new((p.x as i32).div_euclid(width), (y as i32).div_euclid(width), (p.y as i32).div_euclid(width)) };
                let Some(buffer) = node_buffer(key, gen, &Overlay::default(), &cache) else { continue };
                let masks = Masks::of_buffer(&buffer);
                let sky = Sky::of(&masks, true);
                let started = Instant::now();
                let Some(mut packed) = chunk::mesh(&buffer, &masks, &sky) else { continue };
                mesh_ms += started.elapsed().as_secs_f64() * 1e3;
                let started = Instant::now();
                ao::bake(&mut packed, &masks);
                ao_ms += started.elapsed().as_secs_f64() * 1e3;
                n += 1;
                verts += packed.positions.len();
            }
        }
        println!("| {level} | {n} | {} | {:.3} | {:.3} |", verts / n.max(1), mesh_ms / n.max(1) as f64, ao_ms / n.max(1) as f64);
    }
}
