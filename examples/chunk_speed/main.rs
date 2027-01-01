//! How fast a chunk is built, and that it stays the same chunk
//! (`docs/research/chunk-speed.md`).
//!
//! ```bash
//! cargo run --release --example chunk_speed              # the digest, then the times
//! cargo run --release --example chunk_speed -- digest    # samples, trees and meshes, edits too
//! cargo run --release --example chunk_speed -- time [level]  # ms a phase, by level, one thread
//! cargo run --release --example chunk_speed -- flight dir/frames.csv [speed] [over ground]  # a flight for ATLAS_REPLAY=dir
//! cargo run --release --example chunk_speed -- late log.txt [n]       # how late chunks came: a look every n frames of an ATLAS_CHUNK_LOG
//! ```
//!
//! The digest covers every level at places of each kind (the start, hills, mountains, biomes,
//! caves, ravines), a row under and over the surface too, plain and with edits.

mod flight;
mod late;
mod places;

use std::sync::atomic::{AtomicUsize, Ordering};

use atlas::terrain::stream::measure::{build, digest, phases, PHASES};
use atlas_voxel::{density_from_distance, Material, Sample};
use atlas_world::{edits::EditStore, generator::WorldGen, lod::{node_buffer, BoundsCache, NodeKey, LEVELS}, terrain::{CHUNK, VOXEL}};
use bevy::math::IVec3;

/// The app's allocator, so the numbers match what the app pays.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const PRIME: u64 = 0x0100_0000_01b3;

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    let gen = WorldGen::default();
    let path = |i| std::env::args().nth(i);
    let number = |i| path(i).and_then(|n| n.parse::<f32>().ok());
    match (arg.as_str(), path(2)) {
        ("flight", Some(to)) => return flight::write(&gen, &to, number(3).unwrap_or(40.0), number(4).unwrap_or(14.0)),
        ("late", Some(log)) => return late::report(&log, number(3).map_or(4, |n| n as usize)),
        _ => {}
    }
    let places = places::find(&gen);
    if arg != "time" {
        digests(&gen, &places);
    }
    if arg != "digest" {
        times(&gen, &places);
    }
}

/// A hole and a mound at each place, on its ground.
fn edits(gen: &WorldGen, places: &[places::Place]) -> EditStore {
    let mut store = EditStore::default();
    for p in places {
        let y = gen.shape(p.at.x as f32, p.at.y as f32).height as i32;
        for (centre, solid) in [(IVec3::new(p.at.x, y, p.at.y), false), (IVec3::new(p.at.x + 14, y + 2, p.at.y + 5), true)] {
            // On the samples' lattice.
            let centre = centre.div_euclid(IVec3::splat(VOXEL)) * VOXEL;
            for i in 0..19 * 19 * 19 {
                let d = IVec3::new(i % 19, i / 19 % 19, i / 361) - 9;
                let inside = 7.0 - d.as_vec3().length();
                if inside > -2.0 * VOXEL as f32 && d % VOXEL == IVec3::ZERO {
                    let inside = inside / VOXEL as f32;
                    store.set(centre + d, Sample::new(density_from_distance(if solid { inside } else { -inside }), Material::Dirt));
                }
            }
        }
    }
    store
}

fn digests(gen: &WorldGen, places: &[places::Place]) {
    let store = edits(gen, places);
    let mut jobs: Vec<(usize, NodeKey, bool)> = Vec::new();
    for (i, p) in places.iter().enumerate() {
        for level in 0..LEVELS {
            let ground = places::over(gen, p, level);
            for y in [-1, 0, 1, -2 - ground.index.y] {
                let key = NodeKey { level, index: ground.index + IVec3::Y * y };
                jobs.extend([false, true].map(|edited| (i, key, edited)));
            }
        }
    }
    let next = AtomicUsize::new(0);
    // One cache for all, as in the game.
    let cache = BoundsCache::default();
    let work = || {
        let mut out = Vec::new();
        while let Some(&(_, key, edited)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
            let i = out.len();
            let lo = key.sample_origin();
            let overlay = if edited { store.overlay(lo, lo + CHUNK as i32 * key.step()) } else { Default::default() };
            let samples = node_buffer(key, gen, &overlay, &cache).map_or(0, |b| b.samples().iter().fold(0xcbf2_9ce4_8422_2325u64, |h, s| (h ^ s.0 as u64).wrapping_mul(PRIME)));
            out.push((key, edited, samples, digest(&build(key, gen, &overlay, &cache))));
            debug_assert!(out.len() > i);
        }
        out
    };
    let mut done: Vec<_> = std::thread::scope(|s| (0..6).map(|_| s.spawn(work)).collect::<Vec<_>>().into_iter().flat_map(|h| h.join().unwrap()).collect());
    done.sort_by_key(|d| (d.0.level, d.0.index.to_array(), d.1));
    done.dedup();
    let mix = |h: u64, v: u64| (h ^ v).wrapping_mul(PRIME);
    for level in 0..LEVELS {
        let (mut samples, mut builds, mut n, mut cut) = (PRIME, PRIME, 0, 0);
        for d in done.iter().filter(|d| d.0.level == level) {
            (samples, builds, n, cut) = (mix(samples, d.2), mix(builds, d.3), n + 1, cut + (d.2 != 0) as usize);
            if std::env::args().any(|a| a == "each") {
                println!("{:?} {} {:016x} {:016x}", d.0, d.1, d.2, d.3);
            }
        }
        println!("level {level}: {n} chunks, {cut} with samples: samples {samples:016x} builds {builds:016x}");
    }
    let all = done.iter().fold(PRIME, |h, d| mix(mix(h, d.2), d.3));
    println!("digest {all:016x} ({} chunks)", done.len());
}

/// Each chunk three times, its quickest time a phase; then the mean over the chunks of a level.
fn times(gen: &WorldGen, places: &[places::Place]) {
    println!("{:<12}{}{:>10}", "ms", PHASES.map(|p| format!("{p:>13}")).concat(), "whole");
    let only = std::env::args().nth(2).and_then(|l| l.parse::<u8>().ok());
    for level in (0..LEVELS).filter(|l| only.is_none_or(|o| o == *l)) {
        let mut keys: Vec<NodeKey> = places.iter().flat_map(|p| [0, -1].map(|y| { let k = places::over(gen, p, level); NodeKey { index: k.index + IVec3::Y * y, ..k } })).collect();
        keys.sort_by_key(|k| k.index.to_array());
        keys.dedup();
        let (mut sum, mut whole, mut n) = ([0.0; PHASES.len()], 0.0, 0);
        for key in keys {
            let runs: Vec<_> = (0..3).filter_map(|_| phases(key, gen)).collect();
            if runs.is_empty() {
                continue;
            }
            n += 1;
            for (i, s) in sum.iter_mut().enumerate() {
                *s += runs.iter().map(|r| r.0[i]).fold(f64::INFINITY, f64::min);
            }
            whole += runs.iter().map(|r| r.1).fold(f64::INFINITY, f64::min);
        }
        println!("L{level} ({n:>2})    {}{:>10.3}", sum.map(|s| format!("{:>13.3}", s / n as f64)).concat(), whole / n as f64);
    }
}
