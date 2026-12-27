//! What meshing a chunk costs, step by step, on real chunks of every kind.
//!
//! ```bash
//! cargo run --release -p atlas-mesh --example mesh_speed            # the old way and the new: times, and that they agree
//! cargo run --release -p atlas-mesh --example mesh_speed -- steps   # each step's, by kind
//! cargo run --release -p atlas-mesh --example mesh_speed -- floor   # what only reading and writing would take
//! ```

mod before;
mod before_seams;
mod floor;
mod places;

use std::{hint::black_box, time::Instant};

use atlas_mesh::{chunk, sky::Sky, sun::Sun, transition::{packed_patch, Sheet}, Masks, Packed, Surface};
use places::{Chunk, KINDS};

/// The app's allocator, so the numbers match what the app pays.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const RUNS: usize = 9;

/// The best and the middle time of some runs, in microseconds.
fn time<T>(mut f: impl FnMut() -> T) -> [f64; 2] {
    black_box(f());
    let mut t: Vec<f64> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            black_box(f());
            start.elapsed().as_nanos() as f64 / 1000.0
        })
        .collect();
    t.sort_by(f64::total_cmp);
    [t[0], t[RUNS / 2]]
}

const STEPS: [&str; 11] = ["masks", "find cells", "edges, ids", "positions", "normals", "emit", "bounds", "sky light", "pack", "seams", "ALL"];

fn steps(c: &Chunk) -> [[f64; 2]; STEPS.len()] {
    let b = &c.buffer;
    let masks = before::Masks::of_buffer(b);
    let walk = [
        time(|| before::surface::<{ before::CELLS }>(b, &masks)),
        time(|| before::surface::<{ before::EDGES_FOUND }>(b, &masks)),
        time(|| before::surface::<{ before::POSITIONS }>(b, &masks)),
        time(|| before::surface::<{ before::NORMALS }>(b, &masks)),
        time(|| before::surface::<{ before::ALL }>(b, &masks)),
    ];
    let more = |i: usize| [0, 1].map(|k| walk[i][k] - walk[i - 1][k]);
    let surface = before::surface::<{ before::ALL }>(b, &masks);
    let light = before::sky_light(b, c.open_top);
    let copy = time(|| surface.clone());
    let pack = time(|| before::pack(surface.clone(), |p| before::light_at(&light, b, p)));
    let seams = time(|| old_seams(c, &light));
    let mut out = [time(|| before::Masks::of_buffer(b)), walk[0], more(1), more(2), more(3), more(4), time(|| before::bounds(&surface)), time(|| before::sky_light(b, c.open_top)), [0, 1].map(|k| pack[k] - copy[k]), seams, [0.0; 2]];
    out[STEPS.len() - 1] = [0, 1].map(|k| out.iter().map(|s| s[k]).sum());
    out
}

/// The old way: the whole of what a build does with the samples but for the seams, and the light.
fn old(c: &Chunk) -> (Option<Packed>, Vec<u8>) {
    let masks = before::Masks::of_buffer(&c.buffer);
    let surface = before::surface::<{ before::ALL }>(&c.buffer, &masks);
    let light = before::sky_light(&c.buffer, c.open_top);
    let bounds = before::bounds(&surface);
    (bounds.map(|bounds| Packed { bounds, ..before::pack(surface, |p| before::light_at(&light, &c.buffer, p)) }), light)
}

/// The patches on all six faces.
fn old_seams(c: &Chunk, light: &[u8]) -> Vec<Option<Packed>> {
    let patch = |(face, sheet): (usize, &Sheet)| {
        let mut s = Surface::default();
        before_seams::add_patch(&mut s, &c.buffer, face, sheet);
        let bounds = before::bounds(&s)?;
        Some(Packed { bounds, ..before::pack(s, |p| before::light_at(light, &c.buffer, p)) })
    };
    c.coarse.iter().enumerate().map(patch).collect()
}

/// The new way.
fn new(c: &Chunk) -> (Option<Packed>, Masks, Sky) {
    let masks = Masks::of_buffer(&c.buffer);
    let sky = Sky::of(&masks, c.open_top);
    let land = |p| c.land.sun(c.key.to_world(p));
    (chunk::mesh(&c.buffer, &masks, &sky, &Sun::of(&masks, &land)), masks, sky)
}

fn new_seams(c: &Chunk, masks: &Masks, sky: &Sky) -> Vec<Option<Packed>> {
    let patch = |(face, sheet)| {
        let mut p = packed_patch(&c.buffer, face, sheet)?;
        p.light(masks, sky);
        Some(p)
    };
    c.coarse.iter().enumerate().map(patch).collect()
}

/// Everything about every corner of every triangle, in order, and the number of vertices. But for
/// the slope kept beside a flat corner's face since then (`Surface::gradients`), and the sun in the
/// place of the last weight (`Packed::sun`).
fn digest(meshes: &[Option<Packed>]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |v: u32| h = (h ^ v as u64).wrapping_mul(0x100_0000_01b3).rotate_left(23);
    for m in meshes.iter().flatten() {
        for i in m.indexes.iter() {
            let mut v = m.vertex(i);
            v[5] &= 0x00ff_ffff;
            if m.normals[i][3] < 0 {
                v[3] &= 0xff00_0000;
            }
            v.into_iter().for_each(&mut add);
        }
        add(m.positions.len() as u32);
        [m.bounds.0, m.bounds.1].iter().for_each(|p| p.to_array().into_iter().for_each(|v| add(v.to_bits())));
    }
    h
}

/// Both ways, one after the other, on every chunk: the times, and that the meshes are the same.
fn compare(chunks: &[Chunk]) {
    let mut all = [0u64; 2];
    println!("us, best / middle{:>12}{:>18}{:>18}{:>10}", "chunks", "old", "new", "times");
    for kind in KINDS {
        let of: Vec<&Chunk> = chunks.iter().filter(|c| c.kind == kind).collect();
        // Of the chunk, then of its seams: old and new.
        let mut sums = [[[0.0; 2]; 2]; 2];
        for c in &of {
            let ((a, light), (b, masks, sky)) = (old(c), new(c));
            let (mut a, mut b) = (vec![a], vec![b]);
            a.extend(old_seams(c, &light));
            b.extend(new_seams(c, &masks, &sky));
            let d = [digest(&a), digest(&b)];
            assert_eq!(d[0], d[1], "{kind} {:?}: another mesh", c.key);
            (0..2).for_each(|i| all[i] = all[i].rotate_left(7) ^ d[i]);
            let times = [[time(|| old(c)), time(|| new(c))], [time(|| old_seams(c, &light)), time(|| new_seams(c, &masks, &sky))]];
            for (sum, t) in sums.iter_mut().flatten().flatten().zip(times.as_flattened().as_flattened()) {
                *sum += t / of.len() as f64;
            }
        }
        let show = |t: [f64; 2]| format!("{:.0} / {:.0}", t[0], t[1]);
        for (what, [old, new]) in ["", " seams"].iter().zip(sums) {
            println!("{:<22}{:>7}{:>18}{:>18}{:>10}", format!("{kind}{what}"), of.len(), show(old), show(new), format!("{:.0} / {:.0}", old[0] / new[0], old[1] / new[1]));
        }
    }
    println!("digest of all meshes: old {:016x}, new {:016x}", all[0], all[1]);
}

/// What each step of the new way costs.
fn new_steps(c: &Chunk) -> [[f64; 2]; 5] {
    let masks = Masks::of_buffer(&c.buffer);
    let sky = Sky::of(&masks, c.open_top);
    let land = |p| c.land.sun(c.key.to_world(p));
    let sun = Sun::of(&masks, &land);
    [time(|| Masks::of_buffer(&c.buffer)), time(|| Sky::of(&masks, c.open_top)), time(|| Sun::of(&masks, &land)), time(|| chunk::mesh(&c.buffer, &masks, &sky, &sun)), time(|| new_seams(c, &masks, &sky))]
}

/// The least any way takes, beside a hundredth of the old one's time.
fn least(chunks: &[Chunk]) {
    println!("{:<12}{:>10}{:>10}{:>10}{:>14}{:>18}{:>10}", "us, best", "read", "write", "KB", "read + write", "a 100th of old", "new");
    for kind in KINDS {
        let of: Vec<&Chunk> = chunks.iter().filter(|c| c.kind == kind).collect();
        let mut sums = [0.0; 5];
        for c in &of {
            let mesh = new(c).0;
            let written = mesh.as_ref().map_or([0.0; 2], |m| time(|| floor::write(m)));
            let kb = mesh.as_ref().map_or(0, floor::bytes) as f64 / 1024.0;
            for (sum, t) in sums.iter_mut().zip([time(|| floor::read(&c.buffer))[0], written[0], kb, time(|| old(c))[0] / 100.0, time(|| new(c))[0]]) {
                *sum += t / of.len() as f64;
            }
        }
        let [read, write, kb, old, new] = sums;
        println!("{kind:<12}{read:>10.1}{write:>10.1}{kb:>10.0}{:>14.1}{old:>18.1}{new:>10.0}", read + write);
    }
}

fn main() {
    let chunks = places::chunks();
    if std::env::args().any(|a| a == "floor") {
        return least(&chunks);
    }
    if !std::env::args().any(|a| a == "steps") {
        return compare(&chunks);
    }
    for kind in KINDS {
        let of: Vec<&Chunk> = chunks.iter().filter(|c| c.kind == kind).collect();
        let mut levels = [0; 7];
        of.iter().for_each(|c| levels[c.key.level as usize] += 1);
        println!("{kind}: {} chunks, by level {levels:?}", of.len());
    }
    print!("{:<12}", "us a chunk");
    KINDS.iter().for_each(|k| print!("{k:>16}"));
    println!("   (best / middle)");
    let mut sums = vec![[[0.0; 2]; STEPS.len()]; KINDS.len()];
    let mut size = vec![[0usize; 2]; KINDS.len()];
    for c in &chunks {
        let k = KINDS.iter().position(|k| *k == c.kind).unwrap();
        let n = chunks.iter().filter(|o| o.kind == c.kind).count() as f64;
        for (sum, t) in sums[k].iter_mut().zip(steps(c)) {
            *sum = [sum[0] + t[0] / n, sum[1] + t[1] / n];
        }
        let s = before::surface::<{ before::ALL }>(&c.buffer, &before::Masks::of_buffer(&c.buffer));
        size[k][0] += s.triangle_count() / n as usize;
        size[k][1] += s.vertex_count() / n as usize;
    }
    for (i, step) in STEPS.iter().enumerate() {
        print!("{step:<12}");
        sums.iter().for_each(|s| print!("{:>16}", format!("{:.0} / {:.0}", s[i][0], s[i][1])));
        println!();
    }
    println!("the new way");
    let mut sums = vec![[[0.0; 2]; 5]; KINDS.len()];
    for c in &chunks {
        let k = KINDS.iter().position(|k| *k == c.kind).unwrap();
        let n = chunks.iter().filter(|o| o.kind == c.kind).count() as f64;
        for (sum, t) in sums[k].iter_mut().zip(new_steps(c)) {
            *sum = [sum[0] + t[0] / n, sum[1] + t[1] / n];
        }
    }
    for (i, step) in ["masks", "sky light", "sun sweep", "mesh", "seams"].iter().enumerate() {
        print!("{step:<12}");
        sums.iter().for_each(|s| print!("{:>16}", format!("{:.1} / {:.1}", s[i][0], s[i][1])));
        println!();
    }
    for (i, what) in ["triangles", "vertices"].iter().enumerate() {
        print!("{what:<12}");
        size.iter().for_each(|s| print!("{:>16}", s[i]));
        println!();
    }
}
