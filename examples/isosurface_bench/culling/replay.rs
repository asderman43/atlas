//! The fan on every scene with nothing left to chance: what is asked for is built by the next
//! frame, however long that takes. The same code gives the same digest, so a faster way that
//! keeps the digest misses exactly what the one before it did.
//!
//! `isosurface_bench -- replay [scene=hills]`. It scores nothing: `score.rs` does. A scene's
//! solid samples are kept in `target/culling-replay`: delete that when `scenes.rs` or the
//! generator changes.

use std::{path::PathBuf, time::Instant};

use atlas_visibility::fan::{Eyes, Fan, Known};
use atlas_mesh::Masks;
use atlas_voxel::{Material, Sample, VoxelBuffer};
use atlas_world::{lod::NodeKey, terrain::CHUNK};
use bevy::{math::{IVec3, Vec3}, platform::collections::HashMap};

use super::{asked, arg, scenes};

const LOAD: usize = 300;
const STILL: usize = 600;
const END: usize = 780;
const RATE: f32 = 60.0;

/// FNV over whole words.
struct Digest(u64);

impl Digest {
    fn add(&mut self, v: u32) {
        self.0 = (self.0 ^ v as u64).wrapping_mul(0x0100_0000_01b3);
    }
}

/// A scene as far as the fan is concerned.
struct Bare {
    eye: Vec3,
    to: Vec3,
    chunks: Vec<(NodeKey, Result<Masks, bool>)>,
}

/// A chunk's rows of samples.
fn rows(m: &Masks) -> impl Iterator<Item = u64> + '_ {
    (0..CHUNK * CHUNK).map(|i| m.row(i % CHUNK, i / CHUNK))
}

fn bare(name: &'static str) -> Bare {
    let path = PathBuf::from("target/culling-replay").join(name.replace(' ', "-"));
    if let Ok(bytes) = std::fs::read(&path) {
        let mut words = bytes.chunks_exact(8).map(|b| u64::from_le_bytes(b.try_into().unwrap()));
        let mut next = || words.next().expect("a whole file");
        let mut place = || Vec3::from_array(std::array::from_fn(|_| f32::from_bits(next() as u32)));
        let (eye, to) = (place(), place());
        let chunks = (0..next()).map(|_| {
            let index = IVec3::from_array(std::array::from_fn(|_| next() as i64 as i32));
            let key = NodeKey { level: next() as u8, index };
            let known = match next() {
                2 => {
                    let rows: Vec<u64> = (0..CHUNK * CHUNK).map(|_| next()).collect();
                    Ok(Masks::of_buffer(&VoxelBuffer::from_fn(CHUNK, |x, y, z| if rows[y + CHUNK * z] >> x & 1 != 0 { Sample::new(255, Material::Stone) } else { Sample::AIR })))
                }
                solid => Err(solid == 1),
            };
            (key, known)
        }).collect();
        return Bare { eye, to, chunks };
    }
    let mut scene = scenes::scene(name);
    let to = scene.to.map_or(scene.eye + Vec3::new(40.0, 60.0, 25.0), |t| t.0);
    let leaves = scene.world.leaves(scene.eye.midpoint(to));
    let mut out: Vec<u64> = scene.eye.to_array().into_iter().chain(to.to_array()).map(|v| v.to_bits() as u64).collect();
    out.push(leaves.len() as u64);
    for k in leaves {
        out.extend(k.index.to_array().map(|v| v as i64 as u64));
        out.push(k.level as u64);
        match &scene.world.nodes[&k] {
            Ok(n) => {
                out.push(2);
                out.extend(rows(&n.masks));
            }
            Err(solid) => out.push(*solid as u64),
        }
    }
    let bytes: Vec<u8> = out.into_iter().flat_map(u64::to_le_bytes).collect();
    std::fs::create_dir_all("target/culling-replay").and_then(|_| std::fs::write(&path, bytes)).expect("keeping the scene");
    bare(name)
}

fn middle(v: &mut [f32]) -> f32 {
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

pub fn run() {
    let only = arg("scene");
    let lines = arg("lines").map_or(512, |l| l.parse().expect("lines=count"));
    let (mut all, mut sums) = (Digest(0xcbf2_9ce4_8422_2325), [0.0f32; 2]);
    let mut count = 0;
    for name in scenes::NAMES.into_iter().filter(|n| asked(&only, n)) {
        let scene = bare(name);
        let to = scene.to;
        let nodes: HashMap<NodeKey, &Result<Masks, bool>> = scene.chunks.iter().map(|c| (c.0, &c.1)).collect();
        let mut fan = Fan::default();
        fan.set_chunks(scene.chunks.iter().map(|c| c.0), scene.eye);
        let mut digest = Digest(0xcbf2_9ce4_8422_2325);
        let mut took = [Vec::new(), Vec::new()];
        for frame in 0..END {
            let now = frame as f32 / RATE;
            let moving = frame >= STILL;
            let way = (to - scene.eye) / (END - STILL) as f32;
            let eye = scene.eye + way * frame.saturating_sub(STILL) as f32;
            let started = Instant::now();
            fan.look(Eyes { now: eye, velocity: if moving { way * RATE } else { Vec3::ZERO }, facing: None }, now, lines);
            if frame >= LOAD {
                took[moving as usize].push(started.elapsed().as_secs_f32() * 1e6);
            }
            let mut wanted: Vec<_> = fan.asked.keys().copied().collect();
            wanted.sort_unstable_by_key(|k| (k.level, k.index.to_array()));
            for k in wanted {
                digest.add(k.index.x as u32);
                fan.learned(k, Known::of(nodes[&k].as_ref().map_err(|s| *s)));
            }
            if frame % 20 == 0 || moving {
                let mut met: Vec<_> = fan.met.iter().collect();
                met.sort_unstable_by_key(|m| (m.0.level, m.0.index.to_array()));
                for (k, m) in met {
                    [k.level as u32, k.index.x as u32, k.index.y as u32, k.index.z as u32, m.at.to_bits(), m.near.to_bits(), m.close.to_bits(), m.point.x.to_bits(), m.point.y.to_bits(), m.point.z.to_bits()].into_iter().for_each(|v| digest.add(v));
                }
            }
        }
        let [still, moving] = took.each_mut().map(|t| middle(t));
        println!("{name:<18} still {still:>7.1} us  moving {moving:>7.1} us  {:016x}", digest.0);
        all.add(digest.0 as u32);
        sums = [sums[0] + still, sums[1] + moving];
        count += 1;
    }
    println!("{:<18} still {:>7.1} us  moving {:>7.1} us  {:016x}", "mean", sums[0] / count as f32, sums[1] / count as f32, all.0);
}
