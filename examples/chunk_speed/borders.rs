//! Whether chunks beside one another give the vertices of their shared face the same sun
//! (trial 3 of `docs/plans/graphics/lighting.md`). The land's shadow is of world position, so
//! what differs is the chunks' own rock: to a build a ray that leaves the buffer is lit. Then the same
//! with the shade from other chunks (`atlas_world::land::beyond`), as the graphics card writes it.

use std::{collections::HashMap, sync::atomic::{AtomicUsize, Ordering}, time::Instant};

use atlas::terrain::{stream::measure::{build, rim, suns, suns_shaded}, window::{build_window, WORLD_CHUNKS}};
use atlas_mesh::sun::FULL;
use atlas_voxel::{Material, APRON, S_MAX};
use atlas_world::{edits::EditStore, generator::WorldGen, land::{beyond::Rims, edited::light_box}, lod::{BoundsCache, NodeKey}, terrain::{brush, CHUNK, STRIDE}};
use bevy::math::{IVec2, IVec3, Vec3};

use super::places::Place;

/// Chunks each way round a place.
const ROUND: i32 = 2;

/// Vertices on shared faces, and those that differ.
#[derive(Default)]
struct Found {
    shared: usize,
    /// With sun in one of the two chunks: elsewhere nothing can differ.
    sunny: usize,
    /// By more than a quarter.
    off: Vec<Vec3>,
    worst: u8,
    /// Of `off`: the chunk away from the sun has more, as when rock in its neighbour is not seen.
    blind: usize,
}

type Suns = HashMap<NodeKey, Vec<(Vec3, u8)>>;

pub fn report(gen: &WorldGen, places: &[Place]) {
    let mut worlds: Vec<(String, IVec2, EditStore)> = places.iter().map(|p| (p.name.to_string(), p.at, EditStore::default())).collect();
    for at in [places[0].at, places.iter().find(|p| p.name == "hills").expect("hills").at] {
        worlds.push((format!("arches built at {at}"), at, edited(gen, at, arches)));
        worlds.push((format!("caves dug at {at}"), at, edited(gen, at, caves)));
    }
    for level in 0..2 {
        println!("level {level}: vertices on shared faces, in the sun of either chunk, off by over a quarter (of all, of the sunny), worst of {FULL}, with more sun on the side away from the sun; groups within 2 samples: largest, where");
        let mut all = [(0, 0, 0); 2];
        let mut asked = (0, 0);
        for (name, at, edits) in &worlds {
            let round = build_round(gen, *at, level, edits);
            for (i, built) in [&round.built, &round.shaded].into_iter().enumerate() {
                let f = compare(built, level);
                all[i] = (all[i].0 + f.shared, all[i].1 + f.sunny, all[i].2 + f.off.len());
                let name = if i == 0 { name } else { "  shaded by the others" };
                println!("{name:<28}{:>8}{:>8}{:>6} {:>6.2} % {:>6.2} %{:>4}{:>6}  {}", f.shared, f.sunny, f.off.len(), share(f.off.len(), f.shared), share(f.off.len(), f.sunny), f.worst, f.blind, groups(&f.off, 2.0 * (1 << level) as f32));
            }
            asked = (asked.0 + round.asked, asked.1 + round.chunks);
            println!("  {} of {} chunks have shade from others, {} other light; rays a chunk: middle {}, most {}; {} us to ask", round.asked, round.chunks, round.changed, round.rays[round.rays.len() / 2], round.rays.last().unwrap(), round.asking_us);
        }
        for (name, (shared, sunny, off)) in ["all", "  shaded by the others"].into_iter().zip(all) {
            println!("{name:<28}{shared:>8}{sunny:>8}{off:>6} {:>6.2} % {:>6.2} %", share(off, shared), share(off, sunny));
        }
        println!("{} of {} chunks have shade from others", asked.0, asked.1);
    }
    println!("level 0 beside level 1: vertices of level 1 on the face, against the nearest of level 0 within a unit");
    for (name, at, edits) in &worlds {
        let (n, sunny, off) = across_levels(&build_round(gen, *at, 0, edits).shaded, &build_round(gen, *at, 1, edits).shaded);
        println!("{name:<28}{n:>8}{sunny:>8}{off:>6} {:>6.2} % {:>6.2} %", share(off, n), share(off, sunny));
    }
}

fn share(part: usize, of: usize) -> f64 {
    100.0 * part as f64 / of.max(1) as f64
}

/// The chunks round a place.
struct Round {
    built: Suns,
    /// With what the others shade.
    shaded: Suns,
    /// Chunks with a surface, and those of them others shade.
    chunks: usize,
    asked: usize,
    /// Chunks with a vertex of other light for it.
    changed: usize,
    /// How many each stops that go on into others, from the least on.
    rays: Vec<usize>,
    /// To find what shades a chunk, on average.
    asking_us: f64,
}

/// From two under the place's lowest ground to its highest.
fn build_round(gen: &WorldGen, at: IVec2, level: u8, edits: &EditStore) -> Round {
    let size = STRIDE as i32 * (1 << level);
    let middle = NodeKey::holding(IVec3::new(at.x, 0, at.y), level).index;
    let mut keys = Vec::new();
    for (x, z) in (-ROUND..=ROUND).flat_map(|x| (-ROUND..=ROUND).map(move |z| (x, z))) {
        let index = middle + IVec3::new(x, 0, z);
        let lo = NodeKey { level, index }.min();
        let heights = (0..=12 * 12).map(|i| gen.shape((lo.x + i % 13 * size / 12) as f32, (lo.z + i / 13 * size / 12) as f32).height as i32);
        let (low, high) = heights.fold((i32::MAX, i32::MIN), |(a, b), h| (a.min(h), b.max(h)));
        // 30 over the ground: what is built.
        let level_of = |y: i32| NodeKey::holding(IVec3::new(0, y, 0), level).index.y;
        keys.extend((level_of(low) - 2..=level_of(high + 30)).map(|y| NodeKey { level, index: index.with_y(y) }));
    }
    let (cache, next) = (BoundsCache::default(), AtomicUsize::new(0));
    let work = || {
        let mut out = Vec::new();
        while let Some(&key) = keys.get(next.fetch_add(1, Ordering::Relaxed)) {
            let (lo, hi) = light_box(key);
            let built = build(key, gen, &edits.overlay(lo, hi), &cache);
            out.push((key, suns(&built), rim(&built)));
        }
        out
    };
    let all: Vec<_> = std::thread::scope(|s| (0..4).map(|_| s.spawn(work)).collect::<Vec<_>>().into_iter().flat_map(|h| h.join().unwrap()).collect());
    let of: Vec<_> = all.iter().filter_map(|(key, _, rim)| Some((*key, rim.clone()?))).collect();
    let mut rims = Rims::default();
    of.iter().for_each(|(key, rim)| _ = rims.insert(*key, rim.clone()));
    let started = Instant::now();
    let beyond: Vec<_> = of.iter().filter_map(|(key, rim)| Some((*key, rims.beyond(*key, rim)?))).collect();
    let asking_us = (started.elapsed().as_secs_f64() * 1e7 / of.len() as f64).round() / 10.0;
    let mut rays: Vec<usize> = of.iter().map(|o| o.1.rays()).collect();
    rays.sort_unstable();
    let built: Suns = all.into_iter().map(|(key, suns, _)| (key, suns)).collect();
    let mut shaded = built.clone();
    for (key, beyond) in &beyond {
        let (lo, hi) = light_box(*key);
        shaded.insert(*key, suns_shaded(*key, gen, &edits.overlay(lo, hi), &cache, beyond));
    }
    let changed = beyond.iter().filter(|(key, _)| built[key].iter().zip(&shaded[key]).any(|(a, b)| a.1 != b.1)).count();
    Round { built, shaded, chunks: of.len(), asked: beyond.len(), changed, rays, asking_us }
}

/// The vertices of a face, by their place on it: `(axis, high side)`.
fn face(vertices: &[(Vec3, u8)], axis: usize, high: bool) -> HashMap<[u32; 2], (Vec3, u8)> {
    let plane = if high { CHUNK - APRON } else { APRON } as f32;
    let on = vertices.iter().filter(|(p, _)| p[axis] == plane);
    on.map(|&(p, s)| ([p[(axis + 1) % 3], p[(axis + 2) % 3]].map(f32::to_bits), (p, s))).collect()
}

fn compare(built: &Suns, level: u8) -> Found {
    let mut f = Found::default();
    for (key, vertices) in built {
        for axis in 0..3 {
            let mut index = key.index;
            index[axis] += 1;
            let Some(other) = built.get(&NodeKey { level, index }) else { continue };
            let theirs = face(other, axis, false);
            for (at, (p, s)) in face(vertices, axis, true) {
                let Some(&(_, t)) = theirs.get(&at) else { continue };
                let by = s.abs_diff(t);
                f.shared += 1;
                f.sunny += (s > 0 || t > 0) as usize;
                f.worst = f.worst.max(by);
                if by as f32 / FULL as f32 > 0.25 {
                    f.off.push(key.to_world(p));
                    // The sun is at -x, +y, +z.
                    f.blind += if axis == 0 { t > s } else { s > t } as usize;
                }
            }
        }
    }
    f
}

/// Vertices compared, those with sun on either side, and those off by more than a quarter.
fn across_levels(fine: &Suns, coarse: &Suns) -> (usize, usize, usize) {
    let (mut n, mut sunny, mut off) = (0, 0, 0);
    for (key, vertices) in coarse {
        for (axis, high) in (0..6).map(|i| (i / 2, i % 2 == 1)) {
            // The four chunks of level 0 that would lie against the face from outside.
            let mut index = key.index * 2;
            index[axis] += if high { 2 } else { -1 };
            let beside = (0..4).map(|i| {
                let mut index = index;
                index[(axis + 1) % 3] += i & 1;
                index[(axis + 2) % 3] += i >> 1;
                NodeKey { level: 0, index }
            });
            let near: Vec<(Vec3, u8)> = beside.filter_map(|k| Some((k, fine.get(&k)?))).flat_map(|(k, v)| face(v, axis, !high).into_values().map(move |(p, s)| (k.to_world(p), s))).collect();
            for (p, s) in face(vertices, axis, high).into_values() {
                let p = key.to_world(p);
                let nearest = near.iter().map(|(q, t)| (q.distance_squared(p), *t)).min_by(|a, b| a.0.total_cmp(&b.0));
                let Some((_, t)) = nearest.filter(|q| q.0 <= 1.0) else { continue };
                n += 1;
                sunny += (s > 0 || t > 0) as usize;
                off += (s.abs_diff(t) as f32 / FULL as f32 > 0.25) as usize;
            }
        }
    }
    (n, sunny, off)
}

/// The three largest groups of points with no gap over `gap`: a long one can be seen.
fn groups(points: &[Vec3], gap: f32) -> String {
    let mut left = points.to_vec();
    let mut out: Vec<Vec<Vec3>> = Vec::new();
    while let Some(p) = left.pop() {
        let mut group = vec![p];
        let mut i = 0;
        while i < group.len() {
            let from = group[i];
            let (near, far): (Vec<Vec3>, Vec<Vec3>) = left.iter().partition(|q| q.distance(from) <= gap);
            group.extend(near);
            left = far;
            i += 1;
        }
        out.push(group);
    }
    out.sort_by_key(|g| std::cmp::Reverse(g.len()));
    out.iter().take(3).map(|g| format!("{} at {:.0}; ", g.len(), g[g.len() / 2])).collect()
}

/// What `tool` does to the window round a place, given a brush: where in the world, how large,
/// and whether it digs.
fn edited(gen: &WorldGen, at: IVec2, tool: fn(&WorldGen, IVec3, &mut dyn FnMut(Vec3, f32, bool))) -> EditStore {
    let mut edits = EditStore::default();
    let y = gen.shape(at.x as f32, at.y as f32).height as i32;
    let here = NodeKey::holding(IVec3::new(at.x, y, at.y), 0);
    let mut terrain = build_window(gen, &edits, here.index - IVec3::new(WORLD_CHUNKS.x as i32 / 2, 0, WORLD_CHUNKS.z as i32 / 2), None);
    let origin = terrain.origin();
    tool(gen, here.min(), &mut |p, radius, dig| {
        let (lo, hi) = brush(&mut terrain, p - origin.as_vec3(), radius, dig, Material::Stone, S_MAX as f32);
        edits.record(&terrain, lo, hi);
    });
    edits
}

/// An arch 24 wide and 16 high over the chunk's border on x, and one over that on z.
fn arches(gen: &WorldGen, corner: IVec3, brush: &mut dyn FnMut(Vec3, f32, bool)) {
    for along in [Vec3::X, Vec3::Z] {
        let middle = corner.as_vec3() + 30.0 * (Vec3::X + Vec3::Z - along);
        let foot = gen.shape(middle.x, middle.z).height;
        for i in 0..=40 {
            let (sin, cos) = (i as f32 / 40.0 * std::f32::consts::PI).sin_cos();
            brush(middle.with_y(foot - 1.0 + 17.0 * sin) + along * 12.0 * cos, 3.0, false);
        }
    }
}

/// A pit in each of two chunks by a border, and a tunnel through the border between them.
fn caves(gen: &WorldGen, corner: IVec3, brush: &mut dyn FnMut(Vec3, f32, bool)) {
    for along in [Vec3::X, Vec3::Z] {
        let middle = corner.as_vec3() + 30.0 * (Vec3::X + Vec3::Z - along);
        let foot = gen.shape(middle.x, middle.z).height;
        for i in -8..=8 {
            brush(middle.with_y(foot - 8.0) + along * 1.5 * i as f32, 4.0, true);
        }
        for (side, up) in [-1.0, 1.0].into_iter().flat_map(|s| (0..6).map(move |u| (s, u as f32))) {
            brush(middle.with_y(foot - 8.0 + 2.5 * up) + along * 12.0 * side, 5.0, true);
        }
    }
}
