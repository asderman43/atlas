//! Golden digests of the generator's output, for optimisations that must
//! not change a sample. Run in release:
//! `cargo test --release -p atlas-world golden -- --ignored --nocapture`.

use bevy_math::prelude::*;

use crate::{
    edits::Overlay,
    generator::{WorldGen, WINDOW_CHUNKS},
    lod::{node_buffer, BoundsCache, NodeKey},
    terrain::{Terrain, CHUNK},
};
use atlas_voxel::Sample;

fn fnv(samples: &[Sample]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for s in samples {
        for b in s.0.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

/// The keys checked: the bench's, a spread of footprints round the start
/// out to 2400 at levels 0–5 with rows from under the surface to the sky,
/// and level-0 nodes over cave entrances and ravines.
pub fn keys(gen: &WorldGen) -> Vec<NodeKey> {
    let mut keys = vec![
        NodeKey { level: 0, index: IVec3::new(-8, 0, 10) },
        NodeKey { level: 2, index: IVec3::new(4, 0, -3) },
        NodeKey { level: 4, index: IVec3::new(1, 0, -1) },
        NodeKey { level: 0, index: IVec3::new(-8, 4, 10) },
        NodeKey { level: 0, index: IVec3::new(24, -1, 20) },
        NodeKey { level: 2, index: IVec3::new(6, -1, 5) },
    ];
    let centre = gen.window_centre();
    let mut footprints: Vec<(u8, IVec2)> = Vec::new();
    for level in 0..=5u8 {
        let size = (60 << level) as f32;
        for a in 0..12 {
            let dir = Vec2::from_angle(a as f32 * std::f32::consts::TAU / 12.0 + 0.2);
            for r in [0.0, 300.0, 700.0, 1200.0, 1800.0, 2400.0] {
                let p = centre + dir * r;
                footprints.push((level, (p / size).floor().as_ivec2()));
            }
        }
    }
    // Entrances and ravines.
    let (mut entrances, mut ravines) = (0, 0);
    'scan: for z in (-3000..3000).step_by(41) {
        for x in (-3000..3000).step_by(41) {
            let s = gen.shape(x as f32, z as f32);
            if s.deep < 1.0 {
                continue;
            }
            let ravine = s.ravine.y > 3.0 && s.ravine.x < 1.0;
            if ravine && ravines < 4 {
                ravines += 1;
            } else if s.entrance > 0.9 && entrances < 4 {
                entrances += 1;
            } else {
                continue;
            }
            footprints.push((0, IVec2::new(x, z).div_euclid(IVec2::splat(60))));
            if entrances == 4 && ravines == 4 {
                break 'scan;
            }
        }
    }
    footprints.sort_by_key(|f| (f.0, f.1.x, f.1.y));
    footprints.dedup();
    for (level, xz) in footprints {
        let size = 60 << level;
        let mid = (xz.as_vec2() + 0.5) * size as f32;
        let h = gen.shape(mid.x, mid.y).height;
        let sy = (h / size as f32).floor() as i32;
        let mut ys = vec![-2, -1, 0, sy - 1, sy, sy + 1];
        ys.sort();
        ys.dedup();
        for y in ys {
            if level > 0 && y < -1 {
                continue;
            }
            keys.push(NodeKey { level, index: IVec3::new(xz.x, y, xz.y) });
        }
    }
    keys
}

fn on_threads<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = 16;
    let f = &f;
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads).map(|t| s.spawn(move || (t..n).step_by(threads).map(|i| (i, f(i))).collect::<Vec<_>>())).collect();
        let mut all: Vec<(usize, T)> = handles.into_iter().flat_map(|h| h.join().unwrap()).collect();
        all.sort_by_key(|a| a.0);
        all.into_iter().map(|a| a.1).collect()
    })
}

#[test]
#[ignore]
fn golden() {
    let gen = WorldGen::default();
    let keys = keys(&gen);
    let mut digest = 0xcbf2_9ce4_8422_2325u64;
    let mut mix = |h: u64| digest = (digest ^ h).wrapping_mul(0x0100_0000_01b3);
    // Every key's fill, uniform or not.
    let fills = on_threads(keys.len(), |i| {
        let k = keys[i];
        let o = k.sample_origin();
        let columns = gen.columns(o.xz(), k.step(), [CHUNK, CHUNK]);
        let b = columns.bounds();
        (fnv(&gen.fill(&columns, o.y, CHUNK)), b.min.to_bits() as u64 ^ (b.max.to_bits() as u64) << 32)
    });
    for (k, (h, b)) in keys.iter().zip(&fills) {
        println!("fill {} {:?} {h:016x} {b:016x}", k.level, k.index);
        mix(*h);
        mix(*b);
    }
    // The nodes as streaming builds them, one cache for all.
    let cache = BoundsCache::default();
    let nodes = on_threads(keys.len(), |i| node_buffer(keys[i], &gen, &Overlay::default(), &cache).map_or(0, |b| fnv(b.samples())));
    for (k, h) in keys.iter().zip(&nodes) {
        println!("node {} {:?} {h:016x}", k.level, k.index);
        mix(*h);
    }
    // Odd blocks: sizes, origins and ends.
    for (origin, step, n, y0, ny) in [
        (IVec2::new(1437, 1203), 1, [37, 23], -100, 77),
        (IVec2::new(-2611, 395), 1, [19, 41], -60, 101),
        (IVec2::new(1437, 1203), 2, [33, 9], -117, 40),
        (IVec2::new(-60, -60), 1, [64, 64], -3, 50),
        (IVec2::new(800, -3100), 1, [11, 70], -118, 130),
    ] {
        let h = fnv(&gen.fill(&gen.columns(origin, step, n), y0, ny));
        println!("block {origin} {step} {n:?} {y0} {ny} {h:016x}");
        mix(h);
    }
    // Windows.
    for origin in [IVec3::ZERO, IVec3::new(0, -1, 0), IVec3::new(23, -1, 19), IVec3::new(-9, 0, 9)] {
        let mut t = Terrain::new_at(WINDOW_CHUNKS, origin);
        gen.generate(&mut t);
        let h = fnv(t.samples());
        println!("window {origin} {h:016x}");
        mix(h);
    }
    println!("{} keys, digest {digest:016x}", keys.len());
}

/// Generation times of the bench's nodes (columns, fill), for quick
/// before/after checks without the engine.
#[test]
#[ignore]
fn timings() {
    let gen = WorldGen::default();
    for key in keys(&gen).into_iter().take(6) {
        let o = key.sample_origin();
        let runs = 5;
        let (mut columns_time, mut fill_time, mut node_time) = (0.0, 0.0, 0.0);
        for _ in 0..runs {
            let t = std::time::Instant::now();
            let columns = gen.columns(o.xz(), key.step(), [CHUNK, CHUNK]);
            columns_time += t.elapsed().as_secs_f64();
            let t = std::time::Instant::now();
            std::hint::black_box(gen.fill(&columns, o.y, CHUNK));
            fill_time += t.elapsed().as_secs_f64();
            let t = std::time::Instant::now();
            std::hint::black_box(node_buffer(key, &gen, &Overlay::default(), &BoundsCache::default()));
            node_time += t.elapsed().as_secs_f64();
        }
        let ms = |s: f64| s * 1000.0 / runs as f64;
        println!("{} {:?}: columns {:.2} ms, fill {:.2} ms, node_buffer {:.2} ms", key.level, key.index, ms(columns_time), ms(fill_time), ms(node_time));
    }
}
