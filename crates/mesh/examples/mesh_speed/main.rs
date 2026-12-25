//! What meshing a chunk costs, step by step, on real chunks of every kind.
//!
//! ```bash
//! cargo run --release -p atlas-mesh --example mesh_speed            # the old way and the new: times, and that they agree
//! cargo run --release -p atlas-mesh --example mesh_speed -- steps   # each step's, by kind
//! ```

mod before;
mod places;

use std::{hint::black_box, time::Instant};

use atlas_mesh::{chunk, sky::Sky, transition::add_patch, Masks, Packed, Surface};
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
    let seams = time(|| {
        for (face, sheet) in c.coarse.iter().enumerate() {
            let mut s = Surface::default();
            add_patch(&mut s, b, face, sheet);
            black_box(before::pack(s, |p| before::light_at(&light, b, p)));
        }
    });
    let mut out = [time(|| before::Masks::of_buffer(b)), walk[0], more(1), more(2), more(3), more(4), time(|| before::bounds(&surface)), time(|| before::sky_light(b, c.open_top)), [0, 1].map(|k| pack[k] - copy[k]), seams, [0.0; 2]];
    out[STEPS.len() - 1] = [0, 1].map(|k| out.iter().map(|s| s[k]).sum());
    out
}

/// The old way and the new, the whole of what a build does with the samples but for the seams.
fn old(c: &Chunk) -> Option<Packed> {
    let masks = before::Masks::of_buffer(&c.buffer);
    let surface = before::surface::<{ before::ALL }>(&c.buffer, &masks);
    let light = before::sky_light(&c.buffer, c.open_top);
    let bounds = before::bounds(&surface);
    bounds.map(|bounds| Packed { bounds, ..before::pack(surface, |p| before::light_at(&light, &c.buffer, p)) })
}

fn new(c: &Chunk) -> Option<Packed> {
    let masks = Masks::of_buffer(&c.buffer);
    chunk::mesh(&c.buffer, &masks, &Sky::of(&masks, c.open_top))
}

/// Everything about every corner of every triangle, in order, and the number of vertices.
fn digest(mesh: &Option<Packed>) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |v: u32| h = (h ^ v as u64).wrapping_mul(0x100_0000_01b3).rotate_left(23);
    if let Some(m) = mesh {
        m.indexes.iter().for_each(|i| m.vertex(i).into_iter().for_each(&mut add));
        add(m.positions.len() as u32);
        [m.bounds.0, m.bounds.1].iter().for_each(|p| p.to_array().into_iter().for_each(|v| add(v.to_bits())));
    }
    h
}

/// Both ways, one after the other, on every chunk: the times, and that the meshes are the same.
fn compare(chunks: &[Chunk]) {
    let mut all = [0u64; 2];
    println!("{:<12}{:>8}{:>18}{:>18}{:>10}", "us a chunk", "chunks", "old", "new", "times");
    for kind in KINDS {
        let of: Vec<&Chunk> = chunks.iter().filter(|c| c.kind == kind).collect();
        let mut sums = [[0.0; 2]; 2];
        for c in &of {
            let d = [digest(&old(c)), digest(&new(c))];
            assert_eq!(d[0], d[1], "{kind} {:?}: another mesh", c.key);
            (0..2).for_each(|i| all[i] = all[i].rotate_left(7) ^ d[i]);
            for (sum, t) in sums.iter_mut().zip([time(|| old(c)), time(|| new(c))]) {
                (0..2).for_each(|k| sum[k] += t[k] / of.len() as f64);
            }
        }
        let show = |t: [f64; 2]| format!("{:.0} / {:.0}", t[0], t[1]);
        println!("{kind:<12}{:>8}{:>18}{:>18}{:>10}", of.len(), show(sums[0]), show(sums[1]), format!("{:.0} / {:.0}", sums[0][0] / sums[1][0], sums[0][1] / sums[1][1]));
    }
    println!("digest of all meshes: old {:016x}, new {:016x}", all[0], all[1]);
}

/// What each step of the new way costs.
fn new_steps(c: &Chunk) -> [[f64; 2]; 3] {
    let masks = Masks::of_buffer(&c.buffer);
    let sky = Sky::of(&masks, c.open_top);
    [time(|| Masks::of_buffer(&c.buffer)), time(|| Sky::of(&masks, c.open_top)), time(|| chunk::mesh(&c.buffer, &masks, &sky))]
}

fn main() {
    let chunks = places::chunks();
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
    let mut sums = vec![[[0.0; 2]; 3]; KINDS.len()];
    for c in &chunks {
        let k = KINDS.iter().position(|k| *k == c.kind).unwrap();
        let n = chunks.iter().filter(|o| o.kind == c.kind).count() as f64;
        for (sum, t) in sums[k].iter_mut().zip(new_steps(c)) {
            *sum = [sum[0] + t[0] / n, sum[1] + t[1] / n];
        }
    }
    for (i, step) in ["masks", "sky light", "mesh"].iter().enumerate() {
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
